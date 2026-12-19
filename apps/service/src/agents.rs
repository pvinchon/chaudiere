use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use codehost::{CodeHost, Repo};
use database::{Comment, Db, Session, Task, TaskState, Thread};
use jiff::Timestamp;
use serde::Deserialize;

#[derive(Clone)]
pub struct Agents {
    pub db: Db,
    pub code_host: CodeHost,
    pub bot: String,
    pub command: String,
    pub proxy_url: String,
    pub prompts: PathBuf,
    pub data: PathBuf,
}

impl Agents {
    pub fn bot_login(&self) -> String {
        format!("{}[bot]", self.bot)
    }
}

pub const RESPONDER: &str = "interviewer";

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

fn conversation(thread: &Thread, comments: &[Comment]) -> String {
    let mut text = format!(
        "You are working on {} ({}), titled \"{}\".\n\n{} wrote:\n{}\n",
        thread.id, thread.url, thread.title, thread.author, thread.body
    );
    for comment in comments {
        text.push_str(&format!("\n{} wrote:\n{}\n", comment.author, comment.body));
    }
    text.push_str("\nReply to the latest message that mentions you.");
    text
}

pub async fn run(agents: Agents, task_id: i64) {
    if let Err(error) = attempt(&agents, task_id).await {
        let mut db = agents.db.clone();
        let _ = Task::filter_by_id(task_id)
            .update()
            .state(TaskState::Crashed)
            .error(Some(format!("{error:#}")))
            .finished_at(Some(Timestamp::now()))
            .exec(&mut db)
            .await;
    }
}

async fn attempt(agents: &Agents, task_id: i64) -> anyhow::Result<()> {
    let mut db = agents.db.clone();
    Task::filter_by_id(task_id)
        .update()
        .state(TaskState::Running)
        .exec(&mut db)
        .await?;
    let task = Task::get_by_id(&mut db, task_id).await?;
    let thread = Thread::get_by_id(&mut db, &task.thread_id).await?;
    let mut comments = Comment::filter_by_thread_id(thread.id.clone())
        .exec(&mut db)
        .await?;
    comments.sort_by_key(|comment| comment.created_at);
    let prompt = prompt(&agents.prompts, &task.agent)?;
    let (owner, name) = thread.repo.split_once('/').context("bad repo name")?;
    let repo = Repo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    };
    let repo_token = agents.code_host.repo_token(&repo).await?;

    let place = agents
        .data
        .join(thread.id.replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
    let home = place.join("home");
    let work = place.join("work");
    std::fs::create_dir_all(&home)?;
    std::fs::create_dir_all(&work)?;
    let session_key = format!("{}:{}", thread.id, task.agent);
    let previous = Session::filter_by_id(session_key.clone())
        .first()
        .exec(&mut db)
        .await?;
    if let Some(session) = &previous {
        let path = home.join(&session.path);
        std::fs::create_dir_all(path.parent().context("session path has no folder")?)?;
        std::fs::write(path, &session.transcript)?;
    }

    let mut command = tokio::process::Command::new(&agents.command);
    command
        .current_dir(&work)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("ANTHROPIC_BASE_URL", &agents.proxy_url)
        .env("ANTHROPIC_API_KEY", &task.token)
        .env("GH_TOKEN", &repo_token)
        .args(["-p", &conversation(&thread, &comments)])
        .args(["--output-format", "json"])
        .args(["--model", &prompt.model])
        .args(["--append-system-prompt", &prompt.body]);
    if let Some(session) = &previous {
        command.args(["--resume", &session.session_id]);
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

    let file = find(&home, &format!("{}.jsonl", output.session_id))
        .context("the agent left no session")?;
    Session::upsert_by_id(session_key)
        .session_id(output.session_id.clone())
        .path(file.strip_prefix(&home)?.to_string_lossy().into_owned())
        .transcript(std::fs::read_to_string(&file)?)
        .updated_at(Timestamp::now())
        .exec(&mut db)
        .await?;

    let posted = agents
        .code_host
        .comment(&repo, thread.number as u64, &output.result)
        .await?;
    Comment::upsert_by_id(posted.id)
        .thread_id(thread.id.clone())
        .author(agents.bot_login())
        .body(output.result)
        .url(posted.url)
        .created_at(Timestamp::now())
        .exec(&mut db)
        .await?;
    Task::filter_by_id(task_id)
        .update()
        .state(TaskState::Done)
        .finished_at(Some(Timestamp::now()))
        .exec(&mut db)
        .await?;
    Ok(())
}
