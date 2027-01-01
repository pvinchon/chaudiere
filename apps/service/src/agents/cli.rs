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

use super::retry::{Trouble, Troubled};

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
    pub answers: &'a str,
    pub edits: bool,
}

#[derive(Deserialize)]
pub struct Output {
    #[serde(default)]
    pub result: String,
    pub session_id: String,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    errors: Vec<String>,
    api_error_status: Option<u16>,
    terminal_reason: Option<String>,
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
                command.args(["--json-schema", run.answers]);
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

    pub fn failure(&self, output: &Output) -> Option<anyhow::Error> {
        match self {
            AgentCli::Claude { .. } => {
                if !output.is_error {
                    return None;
                }
                let reason = if output.result.is_empty() {
                    output.errors.join("; ")
                } else {
                    output.result.clone()
                };
                let said = reason.to_lowercase();
                let used_up = [
                    "usage limit",
                    "hit your",
                    "credit balance",
                    "out of extra usage",
                    "out of usage credits",
                    "quota",
                ]
                .iter()
                .any(|sign| said.contains(sign));
                let unreachable = output.terminal_reason.as_deref() == Some("api_error");
                let trouble = match output.api_error_status {
                    _ if used_up => Some(Trouble::OutOfTokens),
                    Some(429) => Some(Trouble::RateLimited),
                    Some(408 | 500..) => Some(Trouble::Temporary),
                    None if unreachable => Some(Trouble::Temporary),
                    _ => None,
                };
                let reason = format!("the agent failed: {reason}");
                Some(match trouble {
                    Some(trouble) => Troubled { trouble, reason }.into(),
                    None => anyhow::Error::msg(reason),
                })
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

#[cfg(test)]
mod tests {
    use super::{AgentCli, Line, Trouble};
    use crate::agents::retry::trouble;

    fn failure(result: &str) -> Option<anyhow::Error> {
        let cli = AgentCli::Claude {
            command: String::new(),
            proxy_url: String::new(),
        };
        let line = format!(r#"{{"type": "result", "session_id": "one", {result}}}"#);
        match cli.read(&line).unwrap() {
            Line::Output(output) => cli.failure(&output),
            Line::Events(_) => panic!("not a result"),
        }
    }

    #[test]
    fn claude_says_which_failures_may_pass() {
        for (result, expected) in [
            (
                r#""is_error": true, "api_error_status": 529, "terminal_reason": "api_error", "result": "API Error: 529 Overloaded.""#,
                Some(Trouble::Temporary),
            ),
            (
                r#""is_error": true, "api_error_status": null, "terminal_reason": "api_error", "result": "API Error: Connection dropped (ECONNRESET).""#,
                Some(Trouble::Temporary),
            ),
            (
                r#""is_error": true, "api_error_status": 429, "terminal_reason": "api_error", "result": "API Error: Request rejected (429)""#,
                Some(Trouble::RateLimited),
            ),
            (
                r#""is_error": true, "api_error_status": 429, "terminal_reason": "api_error", "result": "You've hit your session limit""#,
                Some(Trouble::OutOfTokens),
            ),
            (
                r#""is_error": true, "api_error_status": 400, "terminal_reason": "api_error", "result": "Credit balance is too low""#,
                Some(Trouble::OutOfTokens),
            ),
            (
                r#""is_error": true, "api_error_status": 401, "terminal_reason": "api_error", "result": "Invalid API key""#,
                None,
            ),
        ] {
            assert_eq!(trouble(&failure(result).unwrap()), expected, "{result}");
        }
    }

    #[test]
    fn an_answer_that_never_fits_its_schema_says_why() {
        let error = failure(
            r#""is_error": true, "subtype": "error_max_structured_output_retries", "errors": ["no valid output"]"#,
        )
        .unwrap();
        assert_eq!(error.to_string(), "the agent failed: no valid output");
        assert_eq!(trouble(&error), None);
        assert!(failure(r#""is_error": false, "result": "{}""#).is_none());
    }
}
