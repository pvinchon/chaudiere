use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};
use codehost::{CodeHost, Repo};
use database::{Comment, Db, Session, Step, Task, TaskState, Thread};
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::Mutex;

pub const SCREENER: &str = "screener";
pub const INTERVIEWER: &str = "interviewer";
pub const TESTER: &str = "tester";
pub const IMPLEMENTER: &str = "implementer";
pub const MERGE: &str = "merge";

#[derive(Clone)]
pub struct Agents {
    pub db: Db,
    pub code_host: CodeHost,
    pub bot: String,
    pub command: String,
    pub proxy_url: String,
    pub prompts: PathBuf,
    pub data: PathBuf,
    pub running: Arc<Mutex<HashSet<i64>>>,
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
    format!("{}{you} wrote:\n{}", comment.author, comment.body)
}

impl Agents {
    pub fn bot_login(&self) -> String {
        format!("{}[bot]", self.bot)
    }

    pub async fn kick(&self, task: i64) {
        if !self.running.lock().await.insert(task) {
            return;
        }
        tokio::spawn(self.clone().drive(task));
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
            let mut running = self.running.lock().await;
            let mut db = self.db.clone();
            let queued = Task::get_by_id(&mut db, task)
                .await
                .is_ok_and(|task| task.state == TaskState::Queued);
            if !progressed || !queued {
                running.remove(&task);
                return;
            }
        }
    }

    async fn crash(&self, task: i64, error: anyhow::Error) {
        let mut db = self.db.clone();
        let _ = Task::filter_by_id(task)
            .update()
            .state(TaskState::Crashed)
            .error(Some(format!("{error:#}")))
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await;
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
        if task.state != TaskState::Queued
            || !matches!(task.stage.as_str(), INTERVIEWER | TESTER | IMPLEMENTER)
        {
            return Ok(false);
        }
        Task::filter_by_id(task_id)
            .update()
            .state(TaskState::Running)
            .token(token())
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        let task = Task::get_by_id(&mut db, task_id).await?;
        let thread = Thread::get_by_id(&mut db, &task.thread_id).await?;
        let mut comments = Comment::filter_by_thread_id(thread.id.clone())
            .exec(&mut db)
            .await?;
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
                let interview: Interview = self.converse(&context, INTERVIEWER).await?;
                self.reply(&thread, &interview.comment).await?;
                match interview.action {
                    InterviewAction::Ask => {
                        self.set(task_id, TaskState::WaitingOnUser, None).await?
                    }
                    InterviewAction::Start => {
                        self.set(task_id, TaskState::Queued, Some(TESTER)).await?
                    }
                }
            }
            agent => self.build(&context, agent).await?,
        }
        Ok(true)
    }

    fn place(&self, thread: &Thread) -> PathBuf {
        self.data
            .join(thread.id.replace(|c: char| !c.is_ascii_alphanumeric(), "-"))
    }

    async fn git(&self, dir: &Path, args: &[&str]) -> anyhow::Result<String> {
        let name = format!("user.name={}", self.bot_login());
        let email = format!("user.email={}@users.noreply.github.com", self.bot_login());
        run(dir, "git", &[&["-c", &name, "-c", &email], args].concat()).await
    }

    async fn toolchain(&self, work: &Path) -> anyhow::Result<String> {
        let path = std::env::var("PATH").unwrap_or_default();
        if !codehost::MISE_CONFIGS
            .iter()
            .any(|config| work.join(config).exists())
        {
            return Ok(path);
        }
        run(work, "mise", &["trust", "--quiet"]).await?;
        run(work, "mise", &["install", "--quiet"]).await?;
        let env: std::collections::HashMap<String, String> =
            serde_json::from_str(&run(work, "mise", &["env", "--json"]).await?)?;
        Ok(env.get("PATH").cloned().unwrap_or(path))
    }

    async fn build(&self, context: &Work<'_>, agent: &str) -> anyhow::Result<()> {
        let task = context.task;
        let work = self.place(context.thread).join("work");
        let base = self.code_host.default_branch(&context.repo).await?;
        let branch = task
            .branch
            .clone()
            .unwrap_or_else(|| format!("chaudiere/{}", context.thread.number));
        let token = self.code_host.repo_token(&context.repo).await?;
        let url = self.code_host.clone_url(&context.repo, &token).await;
        if work.join(".git").exists() {
            self.git(&work, &["remote", "set-url", "origin", &url])
                .await?;
            self.git(&work, &["fetch", "-q", "origin"]).await?;
        } else {
            std::fs::create_dir_all(&work)?;
            self.git(&work, &["clone", "-q", &url, "."]).await?;
        }
        let local = format!("refs/heads/{branch}");
        let remote = format!("refs/remotes/origin/{branch}");
        if self
            .git(&work, &["rev-parse", "-q", "--verify", &local])
            .await
            .is_ok()
        {
            self.git(&work, &["checkout", "-q", &branch]).await?;
        } else if self
            .git(&work, &["rev-parse", "-q", "--verify", &remote])
            .await
            .is_ok()
        {
            self.git(
                &work,
                &["checkout", "-q", "-B", &branch, &format!("origin/{branch}")],
            )
            .await?;
        } else {
            self.git(
                &work,
                &["checkout", "-q", "-B", &branch, &format!("origin/{base}")],
            )
            .await?;
        }
        let before = self.git(&work, &["rev-parse", "HEAD"]).await?;
        let files: Vec<String> = self
            .git(&work, &["ls-files"])
            .await?
            .lines()
            .map(str::to_owned)
            .collect();
        let missing: Vec<codehost::Check> = codehost::checks(&files)
            .into_iter()
            .filter(|check| !check.present)
            .collect();
        let tooled = Work {
            path: Some(self.toolchain(&work).await?),
            ..context.clone()
        };
        let built: Built = self.converse(&tooled, agent).await?;
        if !built.done {
            return self.blocked(context, &built.problem, &missing).await;
        }
        self.git(&work, &["add", "-A"]).await?;
        if !self
            .git(&work, &["status", "--porcelain"])
            .await?
            .trim()
            .is_empty()
        {
            let message = match agent {
                TESTER => format!("Add tests for #{}", context.thread.number),
                _ => format!("Implement #{}", context.thread.number),
            };
            self.git(&work, &["commit", "-q", "-m", &message]).await?;
        }
        if self.git(&work, &["rev-parse", "HEAD"]).await? == before {
            let problem = format!("the {agent} finished without changing anything");
            return self.blocked(context, &problem, &missing).await;
        }
        self.git(&work, &["push", "-q", "origin", &branch]).await?;

        let mut db = self.db.clone();
        let pull = match task.pull {
            Some(pull) => pull,
            None => {
                let opened = self
                    .code_host
                    .open_pull(
                        &context.repo,
                        &branch,
                        &base,
                        &context.thread.title,
                        &format!(
                            "Closes #{}.\n\nOpened by {} for #{}.",
                            context.thread.number,
                            self.bot_login(),
                            context.thread.number
                        ),
                    )
                    .await?;
                let pull_id = format!("{}#{}", context.thread.repo, opened.number);
                Thread::upsert_by_id(pull_id)
                    .repo(context.thread.repo.clone())
                    .number(opened.number as i64)
                    .kind(database::ThreadKind::PullRequest)
                    .title(context.thread.title.clone())
                    .body(format!("Closes #{}.", context.thread.number))
                    .open(true)
                    .author(self.bot_login())
                    .url(opened.url.clone())
                    .screened(true)
                    .updated_at(Timestamp::now())
                    .exec(&mut db)
                    .await?;
                self.reply(
                    context.thread,
                    &format!("I opened {} to work on this.", opened.url),
                )
                .await?;
                opened.number as i64
            }
        };
        Task::filter_by_id(task.id)
            .update()
            .branch(Some(branch))
            .pull(Some(pull))
            .exec(&mut db)
            .await?;
        let pull_thread =
            Thread::get_by_id(&mut db, &format!("{}#{pull}", context.thread.repo)).await?;
        let who = match agent {
            TESTER => "Tests",
            _ => "Implementation",
        };
        self.reply(&pull_thread, &format!("**{who}**: {}", built.summary))
            .await?;
        match agent {
            TESTER => {
                self.set(task.id, TaskState::Queued, Some(IMPLEMENTER))
                    .await
            }
            _ => {
                self.set(task.id, TaskState::WaitingOnUser, Some(MERGE))
                    .await
            }
        }
    }

    async fn blocked(
        &self,
        context: &Work<'_>,
        problem: &str,
        missing: &[codehost::Check],
    ) -> anyhow::Result<()> {
        let mut comment = format!("I could not finish this: {problem}");
        if !missing.is_empty() {
            comment.push_str("\n\nThis repo is missing what I rely on:\n");
            for check in missing {
                comment.push_str(&format!(
                    "\n- **{}**: expected {}",
                    check.name, check.expected
                ));
            }
        }
        comment.push_str(
            "\n\nTo fix it, sort out the above in the repo, then mention me here and I will try again.",
        );
        self.reply(context.thread, &comment).await?;
        self.set(context.task.id, TaskState::Blocked, None).await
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
                format!("New messages since your last turn:\n\n{}", new.join("\n\n"))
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
        let message = format!("Agent: {agent}\n\n{body}");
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
        if matches!(agent, TESTER | IMPLEMENTER) {
            command.args(["--permission-mode", "bypassPermissions"]);
        }
        let output = command.output().await?;
        if !output.status.success() {
            bail!(
                "the agent exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let output: Output = serde_json::from_slice(&output.stdout).context("agent output")?;
        if output.is_error {
            bail!("the agent failed: {}", output.result);
        }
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
    for comment in Comment::filter_by_thread_id(thread_id.to_owned())
        .exec(&mut db)
        .await?
    {
        if !comment.screened && only.is_none_or(|only| only.contains(&comment.id)) {
            Comment::filter_by_id(comment.id)
                .update()
                .screened(true)
                .exec(&mut db)
                .await?;
        }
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
