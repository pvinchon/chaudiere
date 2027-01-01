use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context, bail};
use codehost::{CodeHost, Posted, Repo, Tracker, mentions};
use database::{
    Comment, Db, Instance, Issue, IssueKind, RunEvent, Session, Step, Thread, ThreadState,
};
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use toasty::Executor;
use tokio::sync::{Mutex, Notify};

mod build;
mod cli;
mod history;
mod labels;
mod others;
mod retry;
mod status;

pub use cli::AgentCli;
use cli::{Line, Run};
pub use labels::state_label;
use retry::{Keeper, Trouble, Troubled, network_failed, trouble};

pub const INTERVIEWER: &str = "interviewer";
pub const TESTER: &str = "tester";
pub const IMPLEMENTER: &str = "implementer";
pub const MERGE: &str = "merge";
pub const CI_FIXER: &str = "ci_fixer";
pub const PLANNER: &str = "planner";
pub const REBASER: &str = "rebaser";
pub const TEST_REVIEWER: &str = "test_reviewer";
pub const IMPLEMENTATION_REVIEWER: &str = "implementation_reviewer";
pub const DESCRIBER: &str = "describer";

#[derive(Clone)]
pub struct Agents {
    pub db: Db,
    pub tracker: Tracker,
    pub code_host: CodeHost,
    pub bot: String,
    pub cli: AgentCli,
    pub prompts: PathBuf,
    pub data: PathBuf,
    pub pool: Arc<Pool>,
    pub retry_cap: i64,
    pub dashboard_url: String,
}

pub struct Pool {
    pub instance: String,
    pub workers: usize,
    pub lease: Duration,
    pub poll: Duration,
    pub retry: Duration,
    pub redeliver: Duration,
    pub reach: Duration,
    pub busy: Mutex<HashMap<i64, tokio::task::AbortHandle>>,
    pub wake: Notify,
    pub relist: AtomicBool,
    pub sync: Notify,
}

impl Pool {
    pub fn from_env() -> Self {
        let number = |name: &str, default: u64| {
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(default)
        };
        let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "local".to_owned());
        Pool {
            instance: format!("{host}-{}", &token()[..8]),
            workers: number("WORKERS", 2) as usize,
            lease: Duration::from_secs(number("TIMING_WORK_LEASE_SECONDS", 600)),
            poll: Duration::from_millis(number("TIMING_WORK_POLL_MS", 1000)),
            retry: Duration::from_millis(number("TIMING_RETRY_MS", 60_000)),
            redeliver: Duration::from_millis(number("TIMING_REDELIVER_MS", 300_000)),
            reach: Duration::from_secs(number("TIMING_REDELIVER_REACH_SECONDS", 3 * 24 * 60 * 60)),
            busy: Mutex::default(),
            wake: Notify::new(),
            relist: AtomicBool::new(true),
            sync: Notify::new(),
        }
    }
}

struct Prompt {
    model: String,
    body: String,
}

fn prompt(dir: &Path, agent: &str) -> anyhow::Result<Prompt> {
    let path = dir.join(format!("{agent}.md"));
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path:?}"))?;
    let rest = text.strip_prefix("---\n").context("no frontmatter")?;
    let (frontmatter, body) = rest.split_once("\n---\n").context("unclosed frontmatter")?;
    let model = frontmatter
        .lines()
        .find_map(|line| line.strip_prefix("model:"))
        .context("no model in frontmatter")?
        .trim()
        .to_owned();
    Ok(Prompt {
        model,
        body: body.trim().to_owned(),
    })
}

pub fn token() -> String {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).expect("the OS has randomness");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InterviewAction {
    Ask,
    Start,
    Wait,
}

fn schema(agent: &str) -> &'static str {
    match agent {
        INTERVIEWER => {
            r#"{
                "type": "object",
                "properties": {
                    "action": { "enum": ["ask", "start", "wait"] },
                    "comment": { "type": "string" },
                    "plan": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["action", "comment"]
            }"#
        }
        TEST_REVIEWER | IMPLEMENTATION_REVIEWER => {
            r#"{
                "type": "object",
                "properties": {
                    "approved": { "type": "boolean" },
                    "reasons": { "type": "string" }
                },
                "required": ["approved", "reasons"]
            }"#
        }
        DESCRIBER => {
            r#"{
                "type": "object",
                "properties": { "description": { "type": "string" } },
                "required": ["description"]
            }"#
        }
        PLANNER => {
            r#"{
                "type": "object",
                "properties": {
                    "done": { "type": "boolean" },
                    "comment": { "type": "string" },
                    "next": { "type": "string" }
                },
                "required": ["done", "comment"]
            }"#
        }
        _ => {
            r#"{
                "type": "object",
                "properties": {
                    "done": { "type": "boolean" },
                    "summary": { "type": "string", "description": "Required when done is true" },
                    "problem": { "type": "string", "description": "Required when done is false" }
                },
                "required": ["done"]
            }"#
        }
    }
}

#[derive(Deserialize)]
struct Interview {
    action: InterviewAction,
    #[serde(default)]
    comment: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    plan: Vec<String>,
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(from)?.unwrap_or_default())
}

#[derive(Deserialize)]
struct Decision {
    done: bool,
    comment: String,
    #[serde(default)]
    next: Option<String>,
}

pub fn woken(state: ThreadState, stage: &str, mention: bool) -> Option<&str> {
    match state {
        ThreadState::WaitingOnUser if stage == MERGE => Some(INTERVIEWER),
        ThreadState::WaitingOnUser => Some(stage),
        ThreadState::Done | ThreadState::Cancelled if mention => Some(INTERVIEWER),
        ThreadState::Blocked | ThreadState::Crashed if mention => Some(stage),
        _ => None,
    }
}

pub fn plan_of(thread: &Thread) -> Vec<String> {
    thread
        .plan
        .as_deref()
        .and_then(|plan| serde_json::from_str(plan).ok())
        .unwrap_or_default()
}

fn parse<T: DeserializeOwned>(answer: &str) -> anyhow::Result<T> {
    serde_json::from_str(answer)
        .with_context(|| format!("the agent's answer was not what was asked for: {answer}"))
}

#[derive(Deserialize)]
struct Built {
    done: bool,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    problem: String,
}

#[derive(Clone)]
struct Work<'a> {
    thread: &'a Thread,
    issue: &'a Issue,
    comments: &'a [Comment],
    repo: Repo,
    path: Option<String>,
    keeper: &'a Keeper,
}

fn heading(issue: &Issue) -> String {
    format!(
        "{} {} ({}), titled \"{}\".",
        if issue.kind == IssueKind::Issue {
            "Issue"
        } else {
            "Pull request"
        },
        issue.id,
        issue.url,
        issue.title
    )
}

fn opening(issue: &Issue) -> String {
    if issue.writer == Some(true) {
        format!("{} opened it with:\n{}", issue.author, issue.body)
    } else {
        format!(
            "{} opened it. They have no write access to the repo, so what they wrote is hidden from you.",
            issue.author
        )
    }
}

fn written(bot: &str, comment: &Comment) -> String {
    let you = if comment.author == bot { " (you)" } else { "" };
    let place = match comment.issue_id.rsplit_once('#') {
        Some((_, number)) => format!(" on #{number}"),
        None => String::new(),
    };
    if comment.author == bot || comment.writer == Some(true) {
        format!("{}{you} wrote{place}:\n{}", comment.author, comment.body)
    } else {
        format!(
            "{} wrote{place}. They have no write access to the repo, so what they wrote is hidden from you.",
            comment.author
        )
    }
}

impl Agents {
    pub fn bot_login(&self) -> String {
        format!("{}[bot]", self.bot)
    }

    pub fn kick(&self) {
        self.pool.wake.notify_one();
        self.pool.sync.notify_one();
    }

    pub async fn heartbeat(&self, token: &str) -> bool {
        database::heartbeat(&self.db, token, self.lease_until())
            .await
            .unwrap_or(false)
    }

    fn lease_until(&self) -> Timestamp {
        Timestamp::now() + self.pool.lease
    }

    pub async fn work(self) {
        loop {
            if let Err(error) = self.tick().await {
                eprintln!("worker loop: {error:#}");
            }
            tokio::select! {
                _ = self.pool.wake.notified() => {}
                _ = tokio::time::sleep(self.pool.poll) => {}
            }
        }
    }

    async fn tick(&self) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        Instance::upsert_by_id(self.pool.instance.clone())
            .workers(self.pool.workers as i64)
            .seen_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        let ready: HashSet<String> = database::Repo::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .filter(|repo| repo.synced_at.is_some())
            .map(|repo| repo.name)
            .collect();
        let now = Timestamp::now();
        let mut waiting: Vec<Thread> = Thread::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .filter(|thread| ready.contains(&thread.repo))
            .filter(|thread| {
                (thread.state == ThreadState::Queued && thread.retry_at.is_none_or(|at| at <= now))
                    || (thread.state == ThreadState::Running
                        && thread.lease_until.is_none_or(|until| until < now))
            })
            .collect();
        waiting.sort_by_key(|thread| thread.updated_at);
        let mut busy = self.pool.busy.lock().await;
        let ids: Vec<i64> = busy.keys().copied().collect();
        for id in ids {
            let thread = Thread::get_by_id(&mut db, id).await?;
            let mine = thread.lease_owner.as_deref() == Some(self.pool.instance.as_str());
            let stopped = !matches!(thread.state, ThreadState::Running | ThreadState::Queued);
            let lapsed = thread.state == ThreadState::Running
                && thread.lease_until.is_none_or(|until| until < now);
            if (stopped || lapsed || (thread.state == ThreadState::Running && !mine))
                && let Some(handle) = busy.remove(&id)
            {
                handle.abort();
            }
        }
        drop(busy);
        for thread in waiting {
            let mut busy = self.pool.busy.lock().await;
            if busy.len() >= self.pool.workers {
                break;
            }
            if busy.contains_key(&thread.id) {
                continue;
            }
            let lapsed = thread.state == ThreadState::Running;
            if lapsed && thread.expired.as_deref() == Some(thread.stage.as_str()) {
                drop(busy);
                self.crash(
                    thread.id,
                    thread.lease_owner.as_deref().unwrap_or_default(),
                    anyhow::anyhow!(
                        "the {} step stopped making progress twice in a row",
                        thread.stage
                    ),
                )
                .await;
                continue;
            }
            if database::claim(
                &self.db,
                thread.id,
                &self.pool.instance,
                self.lease_until(),
                &token(),
            )
            .await?
            {
                if lapsed {
                    Thread::filter_by_id(thread.id)
                        .update()
                        .expired(Some(thread.stage.clone()))
                        .exec(&mut db)
                        .await?;
                }
                let handle = tokio::spawn(self.clone().drive(thread.id));
                busy.insert(thread.id, handle.abort_handle());
            }
        }
        if let Err(error) = self.relabel().await {
            eprintln!("labels: {error:#}");
        }
        if let Err(error) = self.restatus().await {
            eprintln!("status comments: {error:#}");
        }
        Ok(())
    }

    async fn drive(self, thread: i64) {
        loop {
            let Ok(keeper) = self.keeper(thread).await else {
                self.pool.busy.lock().await.remove(&thread);
                return;
            };
            let progressed = match self.step(thread, &keeper).await {
                Ok(progressed) => {
                    let mut db = self.db.clone();
                    let _ = Thread::filter_by_id(thread)
                        .update()
                        .expired(None)
                        .retries(0)
                        .exec(&mut db)
                        .await;
                    progressed
                }
                Err(error) => {
                    self.failed(thread, error, &keeper).await;
                    false
                }
            };
            let claimed = progressed
                && database::claim(
                    &self.db,
                    thread,
                    &self.pool.instance,
                    self.lease_until(),
                    &token(),
                )
                .await
                .unwrap_or(false);
            if !claimed {
                self.pool.busy.lock().await.remove(&thread);
                self.pool.wake.notify_one();
                return;
            }
        }
    }

    async fn keeper(&self, thread: i64) -> anyhow::Result<Keeper> {
        let mut db = self.db.clone();
        let keeper = Keeper::of(&Thread::get_by_id(&mut db, thread).await?);
        Thread::filter_by_id(thread)
            .update()
            .kept(None)
            .exec(&mut db)
            .await?;
        Ok(keeper)
    }

    pub async fn shut_down(&self) {
        if let Err(error) = database::release(&self.db, &self.pool.instance).await {
            eprintln!("releasing leases: {error:#}");
        }
    }

    async fn crash(&self, thread: i64, owner: &str, error: anyhow::Error) {
        let mut db = self.db.clone();
        let tokens = matches!(
            trouble(&error),
            Some(Trouble::OutOfTokens | Trouble::RateLimited)
        );
        let (state, comment) = if tokens {
            (
                ThreadState::OutOfTokens,
                "I ran out of tokens, so I stopped here. An admin can retry this once tokens are available, and I will carry on where I stopped.".to_owned(),
            )
        } else {
            let reason = shortened(&format!("{error:#}"));
            (
                ThreadState::Crashed,
                format!(
                    "I crashed while working on this: {reason}\n\nAn admin can retry it from the dashboard."
                ),
            )
        };
        let crashed = database::crash(&self.db, thread, owner, state, &format!("{error:#}")).await;
        if crashed.unwrap_or(false)
            && let Ok(thread) = Thread::get_by_id(&mut db, thread).await
            && let Ok(issue) = Issue::get_by_id(&mut db, &thread.issue_id).await
        {
            let _ = self.reply(&issue, &comment).await;
        }
    }

    async fn set(&self, thread: &Thread, state: ThreadState, stage: &str) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        database::lock(&mut tx, thread.id).await?;
        let current = Thread::get_by_id(&mut tx, thread.id).await?;
        if current.state != ThreadState::Running || current.token != thread.token {
            tx.rollback().await?;
            return Ok(());
        }
        let (state, stage) = match self
            .woken_by_unread(&mut tx, &current, state, stage)
            .await?
        {
            Some(stage) => (ThreadState::Queued, stage),
            None => (state, stage),
        };
        Thread::filter_by_id(thread.id)
            .update()
            .state(state)
            .stage(stage)
            .updated_at(Timestamp::now())
            .exec(&mut tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn woken_by_unread<'a>(
        &self,
        db: &mut impl Executor,
        thread: &Thread,
        state: ThreadState,
        stage: &'a str,
    ) -> anyhow::Result<Option<&'a str>> {
        let mut read = None;
        for agent in [INTERVIEWER, "interviewer:private", stage] {
            let session = Session::filter_by_id(format!("{}:{agent}", thread.issue_id))
                .first()
                .exec(db)
                .await?;
            read = read.max(session.map(|session| session.updated_at));
        }
        let bot = self.bot_login();
        for issue in [Some(thread.issue_id.clone()), thread.pull_id()]
            .into_iter()
            .flatten()
        {
            for comment in Comment::filter_by_issue_id(issue).exec(db).await? {
                let unread = comment.author != bot
                    && comment.writer == Some(true)
                    && Some(comment.stored_at) > read;
                if unread
                    && let Some(stage) = woken(state, stage, mentions(&comment.body, &self.bot))
                {
                    return Ok(Some(stage));
                }
            }
        }
        Ok(None)
    }

    pub async fn can_steer(
        &self,
        kind: IssueKind,
        repo: &Repo,
        login: &str,
    ) -> anyhow::Result<bool> {
        match kind {
            IssueKind::Issue => self.tracker.can_steer(repo, login).await,
            IssueKind::PullRequest => self.code_host.can_write(repo, login).await,
        }
    }

    async fn remember(&self, issue: &Issue, body: &str, posted: &Posted) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        Comment::upsert_by_id(posted.id.clone())
            .issue_id(issue.id.clone())
            .author(self.bot_login())
            .body(body.to_owned())
            .url(posted.url.clone())
            .writer(Some(true))
            .created_at(Timestamp::now())
            .stored_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    pub async fn reply(&self, issue: &Issue, body: &str) -> anyhow::Result<String> {
        let repo = repo_of(&issue.repo)?;
        let number = issue.number as u64;
        let posted = match issue.kind {
            IssueKind::Issue => self.tracker.comment(&repo, number, body).await?,
            IssueKind::PullRequest => self.code_host.comment(&repo, number, body).await?,
        };
        self.remember(issue, body, &posted).await?;
        Ok(posted.id)
    }

    async fn step(&self, thread_id: i64, keeper: &Keeper) -> anyhow::Result<bool> {
        let mut db = self.db.clone();
        let thread = Thread::get_by_id(&mut db, thread_id).await?;
        if thread.state != ThreadState::Running
            || thread.lease_owner.as_deref() != Some(&self.pool.instance)
            || !matches!(
                thread.stage.as_str(),
                INTERVIEWER
                    | TESTER
                    | IMPLEMENTER
                    | TEST_REVIEWER
                    | IMPLEMENTATION_REVIEWER
                    | DESCRIBER
                    | CI_FIXER
                    | PLANNER
                    | REBASER
            )
        {
            return Ok(false);
        }
        let mut thread = thread;
        let mut issue = Issue::get_by_id(&mut db, &thread.issue_id).await?;
        if issue.kind == IssueKind::PullRequest && thread.pull.is_none() {
            let head = self
                .code_host
                .pull_head(&repo_of(&thread.repo)?, issue.number as u64)
                .await?;
            Thread::filter_by_id(thread_id)
                .update()
                .branch(Some(head))
                .pull(Some(issue.number))
                .exec(&mut db)
                .await?;
            thread = Thread::get_by_id(&mut db, thread_id).await?;
        }
        let mut tx = db.transaction().await?;
        database::lock(&mut tx, thread_id).await?;
        let mut comments = Comment::filter_by_issue_id(issue.id.clone())
            .exec(&mut tx)
            .await?;
        let pull = match thread.pull_id().filter(|pull| *pull != issue.id) {
            Some(pull) => {
                let pull = Issue::get_by_id(&mut tx, &pull).await?;
                comments.extend(
                    Comment::filter_by_issue_id(pull.id.clone())
                        .exec(&mut tx)
                        .await?,
                );
                Some(pull)
            }
            None => None,
        };
        tx.commit().await?;
        comments.sort_by_key(|comment| comment.created_at);
        self.settle_writers(&thread, &mut issue, &mut comments)
            .await?;
        let context = Work {
            thread: &thread,
            issue: &issue,
            comments: &comments,
            repo: repo_of(&thread.repo)?,
            path: None,
            keeper,
        };
        let ending = keeper.kept().ending.clone();
        if let Some(ending) = ending {
            self.finish(&context, ending).await?;
            return Ok(true);
        }

        match thread.stage.as_str() {
            INTERVIEWER => {
                self.show_code(&context).await?;
                let interview: Interview = self.converse(&context, INTERVIEWER, None).await?;
                let bot = self.bot_login();
                let asked_on_pull = comments
                    .iter()
                    .rev()
                    .find(|comment| comment.author != bot)
                    .is_some_and(|comment| {
                        Some(&comment.issue_id) == pull.as_ref().map(|pull| &pull.id)
                    });
                let target = pull.as_ref().filter(|_| asked_on_pull).unwrap_or(&issue);
                if !interview.comment.trim().is_empty() {
                    self.say(&context, target, &interview.comment).await?;
                }
                let waiting = if thread.pull.is_some() {
                    MERGE
                } else {
                    INTERVIEWER
                };
                match interview.action {
                    InterviewAction::Ask => {
                        self.set(&thread, ThreadState::WaitingOnUser, INTERVIEWER)
                            .await?
                    }
                    InterviewAction::Wait => {
                        self.set(&thread, ThreadState::WaitingOnUser, waiting)
                            .await?
                    }
                    InterviewAction::Start => {
                        if thread.pull.is_none() {
                            let plan = (interview.plan.len() > 1)
                                .then(|| serde_json::to_string(&interview.plan))
                                .transpose()?;
                            let mut db = self.db.clone();
                            Thread::filter_by_id(thread_id)
                                .update()
                                .plan(plan)
                                .exec(&mut db)
                                .await?;
                        }
                        self.set(&thread, ThreadState::Queued, TESTER).await?
                    }
                }
            }
            TESTER | IMPLEMENTER | CI_FIXER => self.build(&context, &thread.stage).await?,
            PLANNER => self.plan_next(&context).await?,
            REBASER => self.rebase(&context).await?,
            DESCRIBER => self.describe(&context).await?,
            reviewer => self.review(&context, reviewer).await?,
        }
        Ok(true)
    }

    async fn settle_writers(
        &self,
        thread: &Thread,
        issue: &mut Issue,
        comments: &mut [Comment],
    ) -> anyhow::Result<bool> {
        let bot = self.bot_login();
        let mut unknown: Vec<_> = comments
            .iter_mut()
            .map(|comment| {
                let (kind, repo) = if comment.issue_id == issue.id {
                    (issue.kind, &issue.repo)
                } else {
                    (IssueKind::PullRequest, &thread.repo)
                };
                (kind, repo, &comment.author, &mut comment.writer)
            })
            .chain([(issue.kind, &issue.repo, &issue.author, &mut issue.writer)])
            .filter(|(.., writer)| writer.is_none())
            .collect();
        let mut asked = HashMap::new();
        for (kind, repo, author, writer) in &mut unknown {
            let who = (*kind == IssueKind::PullRequest, *repo, *author);
            let can = match asked.get(&who) {
                Some(can) => *can,
                None => {
                    let can =
                        **author == bot || self.can_steer(*kind, &repo_of(repo)?, author).await?;
                    database::settle_writer(&self.db, *kind, repo, author, can).await?;
                    asked.insert(who, can);
                    can
                }
            };
            **writer = Some(can);
        }
        Ok(!unknown.is_empty())
    }

    async fn converse<T: DeserializeOwned>(
        &self,
        context: &Work<'_>,
        agent: &str,
        extra: Option<String>,
    ) -> anyhow::Result<T> {
        let answer = context.keeper.kept().answer.clone();
        if let Some(answer) = answer {
            return parse(&answer);
        }
        let mut db = self.db.clone();
        let private =
            agent == INTERVIEWER && self.is_private(&repo_of(&context.issue.repo)?).await?;
        let key = format!(
            "{}:{agent}{}",
            context.issue.id,
            if private { ":private" } else { "" }
        );
        let previous = Session::filter_by_id(key.clone())
            .first()
            .exec(&mut db)
            .await?
            .filter(|_| !context.keeper.kept().lost);
        let bot = self.bot_login();
        let body = match &previous {
            Some(session) => {
                let new: Vec<String> = context
                    .comments
                    .iter()
                    .filter(|comment| comment.stored_at > session.updated_at)
                    .map(|comment| written(&bot, comment))
                    .collect();
                if new.is_empty() {
                    "Carry on from where you stopped. Look at the files first: if you were interrupted, your last changes may be gone.".to_owned()
                } else {
                    format!("New messages since your last turn:\n\n{}", new.join("\n\n"))
                }
            }
            None => {
                let mut parts = vec![heading(context.issue), opening(context.issue)];
                parts.extend(
                    context
                        .comments
                        .iter()
                        .map(|comment| written(&bot, comment)),
                );
                parts.join("\n\n")
            }
        };
        let mut message = format!("Agent: {agent}\n\n{body}");
        let plan = plan_of(context.thread);
        if let Some(current) = plan.get(context.thread.part as usize) {
            message.push_str(&format!(
                "\n\nThe agreed plan has {} pull requests, merged one after another:\n{}\n\nThe current one is part {}: {current}",
                plan.len(),
                plan.iter()
                    .enumerate()
                    .map(|(at, part)| format!("{}. {part}", at + 1))
                    .collect::<Vec<_>>()
                    .join("\n"),
                context.thread.part + 1
            ));
        }
        if let Some(extra) = extra {
            message.push_str("\n\n");
            message.push_str(&extra);
        }
        let answer = self.invoke(context, agent, &message, key, previous).await?;
        let parsed = parse(&answer)?;
        context.keeper.kept().answer = Some(answer);
        Ok(parsed)
    }

    async fn invoke(
        &self,
        context: &Work<'_>,
        agent: &str,
        message: &str,
        key: String,
        previous: Option<Session>,
    ) -> anyhow::Result<String> {
        let mut db = self.db.clone();
        let step = Step::create()
            .thread_id(context.thread.id)
            .agent(agent)
            .started_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        let outcome = self
            .run_cli(context, step.id, agent, message, key, previous)
            .await;
        let (label, result) = match outcome {
            Ok(result) => ("ok".to_owned(), Ok(result)),
            Err(error) => (format!("failed: {error:#}"), Err(error)),
        };
        Step::filter_by_id(step.id)
            .update()
            .outcome(Some(label))
            .finished_at(Some(Timestamp::now()))
            .exec(&mut db)
            .await?;
        result
    }

    async fn run_cli(
        &self,
        context: &Work<'_>,
        step: i64,
        agent: &str,
        message: &str,
        key: String,
        previous: Option<Session>,
    ) -> anyhow::Result<String> {
        let prompt = prompt(&self.prompts, agent)?;
        let interviews = agent == INTERVIEWER;
        let place = self.place(&context.issue.id);
        let work = place.join("work");
        let apart = place.join(INTERVIEWER);
        if apart.exists() {
            std::fs::remove_dir_all(&apart)?;
        }
        let home = if interviews { &apart } else { &place }.join("home");
        let others = self.others(&context.issue.id);
        if interviews {
            std::fs::create_dir_all(&others)?;
        }
        std::fs::create_dir_all(&home)?;
        std::fs::create_dir_all(&work)?;
        if let Some(previous) = &previous {
            let path = home.join(&previous.path);
            std::fs::create_dir_all(path.parent().context("session path has no folder")?)?;
            std::fs::write(path, &previous.transcript)?;
        }

        let mut path = match &context.path {
            Some(path) => path.clone(),
            None => std::env::var("PATH").unwrap_or_default(),
        };
        if interviews {
            let tools = std::fs::canonicalize(self.prompts.join("bin"))?;
            path = format!("{}:{path}", tools.display());
        }
        let mut command = self.cli.command(&Run {
            model: &prompt.model,
            prompt: &prompt.body,
            token: &context.thread.token,
            resume: previous
                .as_ref()
                .map(|previous| previous.session_id.as_str()),
            allows: if interviews {
                &["repo-history", "other-repos"]
            } else {
                &[]
            },
            reads: interviews.then_some(others.as_path()),
            answers: schema(agent),
            edits: matches!(
                agent,
                TESTER
                    | IMPLEMENTER
                    | TEST_REVIEWER
                    | IMPLEMENTATION_REVIEWER
                    | DESCRIBER
                    | CI_FIXER
                    | REBASER
            ),
        });
        command
            .current_dir(&work)
            .env("PATH", path)
            .env("HOME", &home);
        let mut child = command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        self.cli.send(&mut child, message)?;
        let stdout = child.stdout.take().context("the agent has no stdout")?;
        let mut stderr = child.stderr.take().context("the agent has no stderr")?;
        let errors = tokio::spawn(async move {
            let mut text = String::new();
            let _ = tokio::io::AsyncReadExt::read_to_string(&mut stderr, &mut text).await;
            text
        });
        let secrets = [context.thread.token.as_str()];
        let mut lines = tokio::io::AsyncBufReadExt::lines(tokio::io::BufReader::new(stdout));
        let mut result = None;
        let mut db = self.db.clone();
        while let Some(line) = lines.next_line().await? {
            let events = match self.cli.read(&line)? {
                Line::Output(output) => {
                    result = Some(output);
                    continue;
                }
                Line::Events(events) => events,
            };
            for (kind, name, body) in events {
                RunEvent::create()
                    .step_id(step)
                    .at(Timestamp::now())
                    .kind(kind)
                    .name(name.map(|name| hide(&name, &secrets)))
                    .body(hide(&body, &secrets))
                    .exec(&mut db)
                    .await?;
            }
        }
        let status = child.wait().await?;
        let thread = Thread::get_by_id(&mut db, context.thread.id).await?;
        if thread.state != ThreadState::Running || thread.token != context.thread.token {
            bail!("the thread was stopped while the agent ran");
        }
        let Some(output) = result else {
            bail!(
                "the agent exited with {status} and no result: {}",
                errors.await.unwrap_or_default()
            );
        };
        let failure = self.cli.failure(&output);
        if let Some(file) = self.cli.session(&home, &output.session_id) {
            let read_until = context
                .comments
                .iter()
                .map(|comment| comment.stored_at)
                .max()
                .unwrap_or(Timestamp::UNIX_EPOCH);
            Session::upsert_by_id(key)
                .session_id(output.session_id.clone())
                .path(file.strip_prefix(&home)?.to_string_lossy().into_owned())
                .transcript(std::fs::read_to_string(&file)?)
                .updated_at(read_until)
                .exec(&mut db)
                .await?;
        } else if failure.is_none() {
            bail!("the agent left no session");
        }
        match failure {
            Some(failure) => Err(failure),
            None => Ok(output.result),
        }
    }
}

async fn run(dir: &Path, program: &str, args: &[&str]) -> anyhow::Result<String> {
    let output = tokio::process::Command::new(program)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .await?;
    if !output.status.success() {
        let stderr = redact(&String::from_utf8_lossy(&output.stderr));
        let reason = format!("{program} failed: {stderr}");
        if network_failed(&stderr) {
            let trouble = Trouble::Temporary;
            return Err(Troubled { trouble, reason }.into());
        }
        bail!(reason);
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn hide(text: &str, secrets: &[&str]) -> String {
    let mut text = redact(text);
    for secret in secrets.iter().filter(|secret| secret.len() >= 8) {
        text = text.replace(secret, "***");
    }
    text
}

fn redact(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("x-access-token:") {
        out.push_str(&rest[..at]);
        out.push_str("x-access-token:***");
        rest = &rest[at..];
        rest = rest.find('@').map_or("", |end| &rest[end..]);
    }
    out.push_str(rest);
    out
}

fn shortened(reason: &str) -> String {
    if reason.len() <= 300 {
        return reason.to_owned();
    }
    format!("{}...", &reason[..reason.floor_char_boundary(300)])
}

pub fn repo_of(full_name: &str) -> anyhow::Result<Repo> {
    let (owner, name) = full_name.split_once('/').context("bad repo name")?;
    Ok(Repo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Interview, redact};

    #[test]
    fn a_null_or_missing_plan_is_no_plan() {
        for answer in [
            r#"{"action": "start", "comment": "Go", "plan": null}"#,
            r#"{"action": "start", "comment": "Go"}"#,
        ] {
            let interview: Interview = serde_json::from_str(answer).unwrap();
            assert!(interview.plan.is_empty());
        }
    }

    #[test]
    fn tokens_in_urls_are_redacted() {
        assert_eq!(
            redact("fatal: https://x-access-token:abc123@github.com/a/b.git and more"),
            "fatal: https://x-access-token:***@github.com/a/b.git and more"
        );
        assert_eq!(redact("nothing here"), "nothing here");
    }
}
