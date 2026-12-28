use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::Context;
use serde::Deserialize;
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
};

#[derive(Clone)]
pub enum AgentCli {
    Claude { command: String, proxy_url: String },
}

pub struct Run<'a> {
    pub model: &'a str,
    pub prompt: &'a str,
    pub token: &'a str,
    pub resume: Option<&'a str>,
    pub allows: &'a [&'a str],
    pub reads: Option<&'a Path>,
    pub answers: Option<&'a str>,
    pub edits: bool,
}

#[derive(Deserialize)]
pub struct Output {
    pub result: String,
    pub session_id: String,
    #[serde(default)]
    pub is_error: bool,
}

pub type Event = (&'static str, Option<String>, String);

pub enum Line {
    Output(Output),
    Events(Vec<Event>),
}

impl AgentCli {
    pub fn command(&self, run: &Run) -> Command {
        match self {
            AgentCli::Claude { command, proxy_url } => {
                let mut command = Command::new(command);
                command
                    .env_clear()
                    .env("ANTHROPIC_BASE_URL", proxy_url)
                    .env("ANTHROPIC_API_KEY", run.token)
                    .stdin(Stdio::piped())
                    .arg("-p")
                    .args(["--output-format", "stream-json", "--verbose"])
                    .args(["--model", run.model])
                    .args(["--append-system-prompt", run.prompt]);
                if let Some(session) = run.resume {
                    command.args(["--resume", session]);
                }
                if !run.allows.is_empty() {
                    let allowed: Vec<String> = run
                        .allows
                        .iter()
                        .map(|command| format!("Bash({command}:*)"))
                        .collect();
                    command.args(["--allowedTools", &allowed.join(",")]);
                }
                if let Some(folder) = run.reads {
                    command.arg("--add-dir").arg(folder);
                }
                if let Some(schema) = run.answers {
                    command.args(["--json-schema", schema]);
                }
                if run.edits {
                    command.args(["--permission-mode", "bypassPermissions"]);
                }
                command
            }
        }
    }

    pub fn send(&self, child: &mut Child, message: &str) -> anyhow::Result<()> {
        match self {
            AgentCli::Claude { .. } => {
                let mut stdin = child.stdin.take().context("the agent has no stdin")?;
                let message = message.to_owned();
                tokio::spawn(async move {
                    let _ = stdin.write_all(message.as_bytes()).await;
                });
                Ok(())
            }
        }
    }

    pub fn read(&self, line: &str) -> anyhow::Result<Line> {
        match self {
            AgentCli::Claude { .. } => {
                let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
                    return Ok(Line::Events(Vec::new()));
                };
                if event["type"] == "result" {
                    return Ok(Line::Output(
                        serde_json::from_value(event).context("agent output")?,
                    ));
                }
                Ok(Line::Events(claude_events(&event)))
            }
        }
    }

    pub fn session(&self, home: &Path, id: &str) -> Option<PathBuf> {
        match self {
            AgentCli::Claude { .. } => find(home, &format!("{id}.jsonl")),
        }
    }

    pub fn out_of_tokens(&self, error: &str) -> bool {
        match self {
            AgentCli::Claude { .. } => {
                let error = error.to_lowercase();
                [
                    "usage limit",
                    "credit balance",
                    "rate limit",
                    "rate_limit",
                    "quota",
                ]
                .iter()
                .any(|sign| error.contains(sign))
            }
        }
    }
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

fn claude_events(event: &serde_json::Value) -> Vec<Event> {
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
