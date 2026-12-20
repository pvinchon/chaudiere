use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use codehost::{CodeHost, Repo};
use database::{Comment, Db, Instance, Session, Step, Task, TaskState, Thread};
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::{Mutex, Notify};

mod build;

pub const SCREENER: &str = "screener";
pub const INTERVIEWER: &str = "interviewer";
pub const TESTER: &str = "tester";
pub const IMPLEMENTER: &str = "implementer";
pub const MERGE: &str = "merge";
pub const CI_FIXER: &str = "ci_fixer";
pub const PLANNER: &str = "planner";
pub const REBASER: &str = "rebaser";
pub const TEST_REVIEWER: &str = "test_reviewer";
pub const IMPLEMENTATION_REVIEWER: &str = "implementation_reviewer";

#[derive(Clone)]
pub struct Agents {
    pub db: Db,
    pub code_host: CodeHost,
    pub bot: String,
    pub command: String,
    pub proxy_url: String,
    pub prompts: PathBuf,
    pub data: PathBuf,
    pub pool: Arc<Pool>,
    pub retry_cap: i64,
}

pub struct Pool {
    pub instance: String,
    pub workers: usize,
    pub lease: Duration,
    pub poll: Duration,
    pub busy: Mutex<HashMap<i64, tokio::task::AbortHandle>>,
    pub wake: Notify,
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
            lease: Duration::from_secs(number("LEASE_SECONDS", 60)),
            poll: Duration::from_millis(number("POLL_MS", 1000)),
            busy: Mutex::default(),
            wake: Notify::new(),
        }
    }
}

#[derive(Debug)]
pub struct OutOfTokens(String);

impl std::fmt::Display for OutOfTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "out of tokens: {}", self.0)
    }
}

impl std::error::Error for OutOfTokens {}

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
struct Screening {
    flagged: bool,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InterviewAction {
    Ask,
    Start,
}

#[derive(Deserialize)]
struct Interview {
    action: InterviewAction,
    comment: String,
    #[serde(default)]
    plan: Vec<String>,
}

#[derive(Deserialize)]
struct Decision {
    done: bool,
    comment: String,
    #[serde(default)]
    next: Option<String>,
}

pub fn plan_of(task: &Task) -> Vec<String> {
    task.plan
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
    task: &'a Task,
    thread: &'a Thread,
    comments: &'a [Comment],
    repo: Repo,
    path: Option<String>,
}

impl Work<'_> {
    fn heading(&self) -> String {
        format!(
            "{} {} ({}), titled \"{}\".",
            if self.thread.kind == database::ThreadKind::Issue {
                "Issue"
            } else {
                "Pull request"
            },
            self.thread.id,
            self.thread.url,
            self.thread.title
        )
    }

    fn opening(&self) -> String {
        format!(
            "{} opened it with:\n{}",
            self.thread.author, self.thread.body
        )
    }
}

fn written(bot: &str, comment: &Comment) -> String {
    let you = if comment.author == bot { " (you)" } else { "" };
    let place = match comment.thread_id.rsplit_once('#') {
        Some((_, number)) => format!(" on #{number}"),
        None => String::new(),
    };
    format!("{}{you} wrote{place}:\n{}", comment.author, comment.body)
}

impl Agents {
    pub fn bot_login(&self) -> String {
        format!("{}[bot]", self.bot)
    }

    pub async fn kick(&self, _task: i64) {
        self.pool.wake.notify_one();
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
        database::renew(&self.db, &self.pool.instance, self.lease_until()).await?;
        let now = Timestamp::now();
        let mut waiting: Vec<Task> = Task::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .filter(|task| {
                task.state == TaskState::Queued
                    || (task.state == TaskState::Running
                        && task.lease_until.is_none_or(|until| until < now))
            })
            .collect();
        waiting.sort_by_key(|task| task.updated_at);
        let mut busy = self.pool.busy.lock().await;
        let ids: Vec<i64> = busy.keys().copied().collect();
        for id in ids {
            let task = Task::get_by_id(&mut db, id).await?;
            let mine = task.lease_owner.as_deref() == Some(self.pool.instance.as_str());
            let stopped = !matches!(task.state, TaskState::Running | TaskState::Queued);
            if (stopped || (task.state == TaskState::Running && !mine))
                && let Some(handle) = busy.remove(&id)
            {
                handle.abort();
            }
        }
        drop(busy);
        for task in waiting {
            let mut busy = self.pool.busy.lock().await;
            if busy.len() >= self.pool.workers {
                break;
            }
            if busy.contains_key(&task.id) {
                continue;
            }
            if database::claim(
                &self.db,
                task.id,
                &self.pool.instance,
                self.lease_until(),
                &token(),
            )
            .await?
            {
                let handle = tokio::spawn(self.clone().drive(task.id));
                busy.insert(task.id, handle.abort_handle());
            }
        }
        Ok(())
    }

    async fn drive(self, task: i64) {
        loop {
            let progressed = match self.step(task).await {
                Ok(progressed) => progressed,
                Err(error) => {
                    self.crash(task, error).await;
                    false
                }
            };
            let claimed = progressed
                && database::claim(
                    &self.db,
                    task,
                    &self.pool.instance,
                    self.lease_until(),
                    &token(),
                )
                .await
                .unwrap_or(false);
            if !claimed {
                self.pool.busy.lock().await.remove(&task);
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

    async fn crash(&self, task: i64, error: anyhow::Error) {
        let mut db = self.db.clone();
        let tokens = error.downcast_ref::<OutOfTokens>().is_some();
        let (state, comment) = if tokens {
            (
                TaskState::OutOfTokens,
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
                TaskState::Crashed,
                format!(
                    "I crashed while working on this: {reason}\n\nAn admin can retry it from the dashboard."
                ),
            )
        };
        let _ = Task::filter_by_id(task)
            .update()
            .state(state)
            .error(Some(format!("{error:#}")))
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await;
        if let Ok(task) = Task::get_by_id(&mut db, task).await
            && let Ok(thread) = Thread::get_by_id(&mut db, &task.thread_id).await
        {
            let _ = self.reply(&thread, &comment).await;
        }
    }

    async fn set(&self, task: i64, state: TaskState, stage: Option<&str>) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let mut update = Task::filter_by_id(task)
            .update()
            .state(state)
            .updated_at(Timestamp::now());
        if let Some(stage) = stage {
            update = update.stage(stage);
        }
        update.exec(&mut db).await?;
        Ok(())
    }

    pub async fn reply(&self, thread: &Thread, body: &str) -> anyhow::Result<()> {
        let repo = repo_of(thread)?;
        let posted = self
            .code_host
            .comment(&repo, thread.number as u64, body)
            .await?;
        let mut db = self.db.clone();
        Comment::upsert_by_id(posted.id)
            .thread_id(thread.id.clone())
            .author(self.bot_login())
            .body(body.to_owned())
            .url(posted.url)
            .screened(true)
            .created_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    async fn step(&self, task_id: i64) -> anyhow::Result<bool> {
        let mut db = self.db.clone();
        let task = Task::get_by_id(&mut db, task_id).await?;
        if task.state != TaskState::Running
            || task.lease_owner.as_deref() != Some(&self.pool.instance)
            || !matches!(
                task.stage.as_str(),
                INTERVIEWER
                    | TESTER
                    | IMPLEMENTER
                    | TEST_REVIEWER
                    | IMPLEMENTATION_REVIEWER
                    | CI_FIXER
                    | PLANNER
                    | REBASER
            )
        {
            return Ok(false);
        }
        let mut task = task;
        let thread = Thread::get_by_id(&mut db, &task.thread_id).await?;
        if thread.kind == database::ThreadKind::PullRequest && task.pull.is_none() {
            let head = self
                .code_host
                .pull_head(&repo_of(&thread)?, thread.number as u64)
                .await?;
            Task::filter_by_id(task_id)
                .update()
                .branch(Some(head))
                .pull(Some(thread.number))
                .exec(&mut db)
                .await?;
            task = Task::get_by_id(&mut db, task_id).await?;
        }
        let mut comments = Comment::filter_by_thread_id(thread.id.clone())
            .exec(&mut db)
            .await?;
        let pull = match task.pull.filter(|pull| *pull != thread.number) {
            Some(pull) => {
                let pull = Thread::get_by_id(&mut db, &format!("{}#{pull}", thread.repo)).await?;
                comments.extend(
                    Comment::filter_by_thread_id(pull.id.clone())
                        .exec(&mut db)
                        .await?,
                );
                Some(pull)
            }
            None => None,
        };
        comments.sort_by_key(|comment| comment.created_at);
        let context = Work {
            task: &task,
            thread: &thread,
            comments: &comments,
            repo: repo_of(&thread)?,
            path: None,
        };

        if !self.screen(&context).await? {
            return Ok(false);
        }

        match task.stage.as_str() {
            INTERVIEWER => {
                let interview: Interview = self.converse(&context, INTERVIEWER, None).await?;
                let bot = self.bot_login();
                let asked_on_pull = comments
                    .iter()
                    .rev()
                    .find(|comment| comment.author != bot)
                    .is_some_and(|comment| {
                        Some(&comment.thread_id) == pull.as_ref().map(|pull| &pull.id)
                    });
                let target = pull.as_ref().filter(|_| asked_on_pull).unwrap_or(&thread);
                self.reply(target, &interview.comment).await?;
                match interview.action {
                    InterviewAction::Ask => {
                        self.set(task_id, TaskState::WaitingOnUser, None).await?
                    }
                    InterviewAction::Start => {
                        if task.pull.is_none() {
                            let plan = (interview.plan.len() > 1)
                                .then(|| serde_json::to_string(&interview.plan))
                                .transpose()?;
                            let mut db = self.db.clone();
                            Task::filter_by_id(task_id)
                                .update()
                                .plan(plan)
                                .exec(&mut db)
                                .await?;
                        }
                        self.set(task_id, TaskState::Queued, Some(TESTER)).await?
                    }
                }
            }
            TESTER | IMPLEMENTER | CI_FIXER => self.build(&context, &task.stage).await?,
            PLANNER => self.plan_next(&context).await?,
            REBASER => self.rebase(&context).await?,
            reviewer => self.review(&context, reviewer).await?,
        }
        Ok(true)
    }

    async fn screen(&self, context: &Work<'_>) -> anyhow::Result<bool> {
        let bot = self.bot_login();
        let mut unscreened = Vec::new();
        if !context.thread.screened {
            unscreened.push(context.opening());
        }
        unscreened.extend(
            context
                .comments
                .iter()
                .filter(|comment| !comment.screened && comment.author != bot)
                .map(|comment| written(&bot, comment)),
        );
        if unscreened.is_empty() {
            return Ok(true);
        }
        let message = format!(
            "Agent: {SCREENER}\n\n{}\n\nMessages to screen:\n\n{}",
            context.heading(),
            unscreened.join("\n\n---\n\n")
        );
        let (screening, _): (Screening, _) = self.invoke(context, SCREENER, &message, None).await?;
        if screening.flagged {
            self.reply(context.thread, &screening.reason).await?;
            self.set(context.task.id, TaskState::BlockedByScreener, None)
                .await?;
            return Ok(false);
        }
        let ids: Vec<String> = context
            .comments
            .iter()
            .filter(|comment| !comment.screened)
            .map(|comment| comment.id.clone())
            .collect();
        mark_screened(&self.db, &context.thread.id, Some(&ids)).await?;
        Ok(true)
    }

    async fn converse<T: DeserializeOwned>(
        &self,
        context: &Work<'_>,
        agent: &str,
        extra: Option<String>,
    ) -> anyhow::Result<T> {
        let mut db = self.db.clone();
        let key = format!("{}:{agent}", context.thread.id);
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
                    .filter(|comment| comment.created_at > session.updated_at)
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
        let plan = plan_of(context.task);
        if let Some(current) = plan.get(context.task.part as usize) {
            message.push_str(&format!(
                "\n\nThe agreed plan has {} pull requests, merged one after another:\n{}\n\nThe current one is part {}: {current}",
                plan.len(),
                plan.iter()
                    .enumerate()
                    .map(|(at, part)| format!("{}. {part}", at + 1))
                    .collect::<Vec<_>>()
                    .join("\n"),
                context.task.part + 1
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
            .task_id(context.task.id)
            .agent(agent)
            .started_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        let outcome = self.run_cli(context, agent, message, session).await;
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
        agent: &str,
        message: &str,
        session: Option<(String, Option<Session>)>,
    ) -> anyhow::Result<String> {
        let prompt = prompt(&self.prompts, agent)?;
        let repo_token = self.code_host.repo_token(&context.repo).await?;
        let place = self.place(context.thread);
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
            .env("ANTHROPIC_API_KEY", &context.task.token)
            .env("GH_TOKEN", &repo_token)
            .args(["-p", message])
            .args(["--output-format", "json"])
            .args(["--model", &prompt.model])
            .args(["--append-system-prompt", &prompt.body]);
        if let Some(previous) = previous {
            command.args(["--resume", &previous.session_id]);
        }
        if matches!(
            agent,
            TESTER | IMPLEMENTER | TEST_REVIEWER | IMPLEMENTATION_REVIEWER | CI_FIXER | REBASER
        ) {
            command.args(["--permission-mode", "bypassPermissions"]);
        }
        let output = command.kill_on_drop(true).output().await?;
        if !output.status.success() {
            bail!(
                "the agent exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let output: Output = serde_json::from_slice(&output.stdout).context("agent output")?;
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
        if output.is_error && out_of_tokens(&output.result) {
            return Err(OutOfTokens(output.result).into());
        }
        if output.is_error {
            bail!("the agent failed: {}", output.result);
        }
        Ok(output.result)
    }
}

pub async fn mark_screened(
    db: &Db,
    thread_id: &str,
    only: Option<&[String]>,
) -> anyhow::Result<()> {
    let mut db = db.clone();
    Thread::filter_by_id(thread_id.to_owned())
        .update()
        .screened(true)
        .exec(&mut db)
        .await?;
    let ids = match only {
        Some(only) => only.to_vec(),
        None => Comment::filter_by_thread_id(thread_id.to_owned())
            .exec(&mut db)
            .await?
            .into_iter()
            .map(|comment| comment.id)
            .collect(),
    };
    for id in ids {
        Comment::filter_by_id(id)
            .update()
            .screened(true)
            .exec(&mut db)
            .await?;
    }
    Ok(())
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

pub fn repo_of(thread: &Thread) -> anyhow::Result<Repo> {
    let (owner, name) = thread.repo.split_once('/').context("bad repo name")?;
    Ok(Repo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn tokens_in_urls_are_redacted() {
        assert_eq!(
            redact("fatal: https://x-access-token:abc123@github.com/a/b.git and more"),
            "fatal: https://x-access-token:***@github.com/a/b.git and more"
        );
        assert_eq!(redact("nothing here"), "nothing here");
    }
}
