use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context, bail};
use codehost::{CodeHost, Repo, Tracker};
use database::{
    Comment, Db, Instance, Issue, IssueKind, RunEvent, Session, Step, Thread, ThreadState,
};
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::{Mutex, Notify};

mod build;
mod labels;
mod status;

pub use labels::state_label;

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
    pub command: String,
    pub proxy_url: String,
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
            lease: Duration::from_secs(number("LEASE_SECONDS", 600)),
            poll: Duration::from_millis(number("POLL_MS", 1000)),
            busy: Mutex::default(),
            wake: Notify::new(),
            relist: AtomicBool::new(true),
            sync: Notify::new(),
        }
    }
}

fn out_of_tokens(result: &str) -> bool {
    let result = result.to_lowercase();
    [
        "usage limit",
        "credit balance",
        "rate limit",
        "rate_limit",
        "quota",
    ]
    .iter()
    .any(|sign| result.contains(sign))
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
struct Output {
    result: String,
    session_id: String,
    #[serde(default)]
    is_error: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InterviewAction {
    Ask,
    Start,
    Wait,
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

pub fn plan_of(thread: &Thread) -> Vec<String> {
    thread
        .plan
        .as_deref()
        .and_then(|plan| serde_json::from_str(plan).ok())
        .unwrap_or_default()
}

fn parse<T: DeserializeOwned>(result: &str) -> anyhow::Result<T> {
    let start = result.find('{').context("the agent gave no JSON")?;
    let end = result.rfind('}').context("the agent gave no JSON")?;
    serde_json::from_str(&result[start..=end])
        .with_context(|| format!("the agent's answer was not what was asked for: {result}"))
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|file| file == name) {
            return Some(path);
        }
    }
    None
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
}

impl Work<'_> {
    fn heading(&self) -> String {
        format!(
            "{} {} ({}), titled \"{}\".",
            if self.issue.kind == IssueKind::Issue {
                "Issue"
            } else {
                "Pull request"
            },
            self.issue.id,
            self.issue.url,
            self.issue.title
        )
    }

    fn opening(&self) -> String {
        if self.issue.writer == Some(true) {
            format!("{} opened it with:\n{}", self.issue.author, self.issue.body)
        } else {
            format!(
                "{} opened it. They have no write access to the repo, so what they wrote is hidden from you.",
                self.issue.author
            )
        }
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
            .filter(|repo| repo.synced_from.is_some())
            .map(|repo| repo.name)
            .collect();
        let now = Timestamp::now();
        let mut waiting: Vec<Thread> = Thread::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .filter(|thread| ready.contains(&thread.repo))
            .filter(|thread| {
                thread.state == ThreadState::Queued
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
            let progressed = match self.step(thread).await {
                Ok(progressed) => {
                    let mut db = self.db.clone();
                    let _ = Thread::filter_by_id(thread)
                        .update()
                        .expired(None)
                        .exec(&mut db)
                        .await;
                    progressed
                }
                Err(error) => {
                    self.crash(thread, error).await;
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

    pub async fn shut_down(&self) {
        if let Err(error) = database::release(&self.db, &self.pool.instance).await {
            eprintln!("releasing leases: {error:#}");
        }
    }

    async fn crash(&self, thread: i64, error: anyhow::Error) {
        let mut db = self.db.clone();
        let tokens = out_of_tokens(&format!("{error:#}"));
        let (state, comment) = if tokens {
            (
                ThreadState::OutOfTokens,
                "I ran out of tokens, so I stopped here. An admin can retry this once tokens are available, and I will carry on where I stopped.".to_owned(),
            )
        } else {
            let mut reason = format!("{error:#}");
            if reason.len() > 300 {
                let mut end = 300;
                while !reason.is_char_boundary(end) {
                    end -= 1;
                }
                reason.truncate(end);
                reason.push_str("...");
            }
            (
                ThreadState::Crashed,
                format!(
                    "I crashed while working on this: {reason}\n\nAn admin can retry it from the dashboard."
                ),
            )
        };
        let _ = Thread::filter_by_id(thread)
            .update()
            .state(state)
            .expired(None)
            .error(Some(format!("{error:#}")))
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await;
        if let Ok(thread) = Thread::get_by_id(&mut db, thread).await
            && let Ok(issue) = Issue::get_by_id(&mut db, &thread.issue_id).await
        {
            let _ = self.reply(&issue, &comment).await;
        }
    }

    async fn set(
        &self,
        thread: i64,
        state: ThreadState,
        stage: Option<&str>,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let mut update = Thread::filter_by_id(thread)
            .update()
            .state(state)
            .updated_at(Timestamp::now());
        if let Some(stage) = stage {
            update = update.stage(stage);
        }
        update.exec(&mut db).await?;
        Ok(())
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

    pub async fn reply(&self, issue: &Issue, body: &str) -> anyhow::Result<String> {
        let repo = repo_of(&issue.repo)?;
        let number = issue.number as u64;
        let posted = match issue.kind {
            IssueKind::Issue => self.tracker.comment(&repo, number, body).await?,
            IssueKind::PullRequest => self.code_host.comment(&repo, number, body).await?,
        };
        let mut db = self.db.clone();
        Comment::upsert_by_id(posted.id.clone())
            .issue_id(issue.id.clone())
            .author(self.bot_login())
            .body(body.to_owned())
            .url(posted.url)
            .writer(Some(true))
            .created_at(Timestamp::now())
            .stored_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(posted.id)
    }

    async fn step(&self, thread_id: i64) -> anyhow::Result<bool> {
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
        let mut comments = Comment::filter_by_issue_id(issue.id.clone())
            .exec(&mut db)
            .await?;
        let pull = match thread.pull_id().filter(|pull| *pull != issue.id) {
            Some(pull) => {
                let pull = Issue::get_by_id(&mut db, &pull).await?;
                comments.extend(
                    Comment::filter_by_issue_id(pull.id.clone())
                        .exec(&mut db)
                        .await?,
                );
                Some(pull)
            }
            None => None,
        };
        comments.sort_by_key(|comment| comment.created_at);
        self.settle_writers(&thread, &mut issue, &mut comments)
            .await?;
        let context = Work {
            thread: &thread,
            issue: &issue,
            comments: &comments,
            repo: repo_of(&thread.repo)?,
            path: None,
        };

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
                    self.reply(target, &interview.comment).await?;
                }
                let waiting = if thread.pull.is_some() {
                    MERGE
                } else {
                    INTERVIEWER
                };
                match interview.action {
                    InterviewAction::Ask => {
                        self.set(thread_id, ThreadState::WaitingOnUser, None)
                            .await?
                    }
                    InterviewAction::Wait => {
                        self.set(thread_id, ThreadState::WaitingOnUser, Some(waiting))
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
                        self.set(thread_id, ThreadState::Queued, Some(TESTER))
                            .await?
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
    ) -> anyhow::Result<()> {
        let bot = self.bot_login();
        let mut db = self.db.clone();
        if issue.writer.is_none() {
            let writer = issue.author == bot
                || self
                    .can_steer(issue.kind, &repo_of(&issue.repo)?, &issue.author)
                    .await?;
            Issue::filter_by_id(issue.id.clone())
                .update()
                .writer(Some(writer))
                .exec(&mut db)
                .await?;
            issue.writer = Some(writer);
        }
        for comment in comments
            .iter_mut()
            .filter(|comment| comment.writer.is_none())
        {
            let (kind, repo) = if comment.issue_id == issue.id {
                (issue.kind, &issue.repo)
            } else {
                (IssueKind::PullRequest, &thread.repo)
            };
            let writer = comment.author == bot
                || self
                    .can_steer(kind, &repo_of(repo)?, &comment.author)
                    .await?;
            Comment::filter_by_id(comment.id.clone())
                .update()
                .writer(Some(writer))
                .exec(&mut db)
                .await?;
            comment.writer = Some(writer);
        }
        Ok(())
    }

    async fn converse<T: DeserializeOwned>(
        &self,
        context: &Work<'_>,
        agent: &str,
        extra: Option<String>,
    ) -> anyhow::Result<T> {
        let mut db = self.db.clone();
        let key = format!("{}:{agent}", context.issue.id);
        let previous = Session::filter_by_id(key.clone())
            .first()
            .exec(&mut db)
            .await?;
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
                    "Carry on from where you stopped.".to_owned()
                } else {
                    format!("New messages since your last turn:\n\n{}", new.join("\n\n"))
                }
            }
            None => {
                let mut parts = vec![context.heading(), context.opening()];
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
        let (answer, _) = self
            .invoke(context, agent, &message, Some((key, previous)))
            .await?;
        Ok(answer)
    }

    async fn invoke<T: DeserializeOwned>(
        &self,
        context: &Work<'_>,
        agent: &str,
        message: &str,
        session: Option<(String, Option<Session>)>,
    ) -> anyhow::Result<(T, String)> {
        let mut db = self.db.clone();
        let step = Step::create()
            .thread_id(context.thread.id)
            .agent(agent)
            .started_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        let outcome = self
            .run_cli(context, step.id, agent, message, session)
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
        let result = result?;
        Ok((parse(&result)?, result))
    }

    async fn run_cli(
        &self,
        context: &Work<'_>,
        step: i64,
        agent: &str,
        message: &str,
        session: Option<(String, Option<Session>)>,
    ) -> anyhow::Result<String> {
        let prompt = prompt(&self.prompts, agent)?;
        let place = self.place(context.issue);
        let home = place.join("home");
        let work = place.join("work");
        std::fs::create_dir_all(&home)?;
        std::fs::create_dir_all(&work)?;
        let previous = session.as_ref().and_then(|(_, previous)| previous.as_ref());
        if let Some(previous) = previous {
            let path = home.join(&previous.path);
            std::fs::create_dir_all(path.parent().context("session path has no folder")?)?;
            std::fs::write(path, &previous.transcript)?;
        }

        let mut command = tokio::process::Command::new(&self.command);
        command
            .current_dir(&work)
            .env_clear()
            .env(
                "PATH",
                context
                    .path
                    .clone()
                    .unwrap_or_else(|| std::env::var("PATH").unwrap_or_default()),
            )
            .env("HOME", &home)
            .env("ANTHROPIC_BASE_URL", &self.proxy_url)
            .env("ANTHROPIC_API_KEY", &context.thread.token)
            .args(["-p", message])
            .args(["--output-format", "stream-json", "--verbose"])
            .args(["--model", &prompt.model])
            .args(["--append-system-prompt", &prompt.body]);
        if let Some(previous) = previous {
            command.args(["--resume", &previous.session_id]);
        }
        if matches!(
            agent,
            TESTER
                | IMPLEMENTER
                | TEST_REVIEWER
                | IMPLEMENTATION_REVIEWER
                | DESCRIBER
                | CI_FIXER
                | REBASER
        ) {
            command.args(["--permission-mode", "bypassPermissions"]);
        }
        let mut child = command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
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
            let Ok(event) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if event["type"] == "result" {
                result = Some(serde_json::from_value::<Output>(event).context("agent output")?);
                continue;
            }
            for (kind, name, body) in run_events(&event) {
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
        if !status.success() {
            bail!(
                "the agent exited with {status}: {}",
                errors.await.unwrap_or_default()
            );
        }
        let output = result.context("the agent printed no result")?;
        if let Some((key, _)) = session {
            let file = find(&home, &format!("{}.jsonl", output.session_id))
                .context("the agent left no session")?;
            let mut db = self.db.clone();
            Session::upsert_by_id(key)
                .session_id(output.session_id.clone())
                .path(file.strip_prefix(&home)?.to_string_lossy().into_owned())
                .transcript(std::fs::read_to_string(&file)?)
                .updated_at(Timestamp::now())
                .exec(&mut db)
                .await?;
        }
        if output.is_error {
            bail!("the agent failed: {}", output.result);
        }
        Ok(output.result)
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
        bail!(
            "{program} failed: {}",
            redact(&String::from_utf8_lossy(&output.stderr))
        );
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

fn run_events(event: &serde_json::Value) -> Vec<(&'static str, Option<String>, String)> {
    let Some(content) = event["message"]["content"].as_array() else {
        return Vec::new();
    };
    content
        .iter()
        .filter_map(
            |part| match (event["type"].as_str(), part["type"].as_str()) {
                (Some("assistant"), Some("text")) => {
                    Some(("text", None, part["text"].as_str()?.to_owned()))
                }
                (Some("assistant"), Some("tool_use")) => Some((
                    "tool",
                    part["name"].as_str().map(str::to_owned),
                    serde_json::to_string_pretty(&part["input"]).ok()?,
                )),
                (Some("user"), Some("tool_result")) => {
                    let output = match &part["content"] {
                        serde_json::Value::String(text) => text.clone(),
                        serde_json::Value::Array(parts) => parts
                            .iter()
                            .filter_map(|part| part["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        _ => String::new(),
                    };
                    Some(("output", None, output))
                }
                _ => None,
            },
        )
        .collect()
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
