use std::{
    fmt,
    sync::{Mutex, MutexGuard},
};

use database::{Issue, IssueKind, Thread, ThreadState};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Agents, Work, repo_of};

pub const RETRIES: i64 = 7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trouble {
    Temporary,
    RateLimited,
    OutOfTokens,
}

#[derive(Debug)]
pub struct Troubled {
    pub trouble: Trouble,
    pub reason: String,
}

impl fmt::Display for Troubled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for Troubled {}

pub fn trouble(error: &anyhow::Error) -> Option<Trouble> {
    match error.downcast_ref::<Troubled>() {
        Some(troubled) => Some(troubled.trouble),
        None => codehost::may_pass(error).then_some(Trouble::Temporary),
    }
}

pub fn network_failed(stderr: &str) -> bool {
    let stderr = stderr.to_lowercase();
    let refused = ["error: 4", "http 4"]
        .iter()
        .any(|sign| stderr.contains(sign));
    let throttled = ["error: 408", "error: 429", "http 408", "http 429"]
        .iter()
        .any(|sign| stderr.contains(sign));
    throttled
        || !refused
            && [
                "could not resolve host",
                "couldn't connect to server",
                "failed to connect",
                "connection refused",
                "connection reset",
                "timed out",
                "timeout",
                "recv failure",
                "send failure",
                "returned error: 5",
                "internal server error",
                "rpc failed",
                "early eof",
                "unexpected disconnect",
                "hung up unexpectedly",
                "ssl_error_syscall",
            ]
            .iter()
            .any(|sign| stderr.contains(sign))
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ending {
    pub comment: String,
    pub blocked: bool,
    pub stage: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Kept {
    since: Timestamp,
    pub answer: Option<String>,
    pub before: Option<String>,
    pub head: Option<String>,
    pub ending: Option<Ending>,
    #[serde(skip)]
    pub lost: bool,
}

pub struct Keeper {
    kept: Mutex<Kept>,
    retried: bool,
}

impl Keeper {
    pub fn of(thread: &Thread) -> Self {
        let kept = thread
            .kept
            .as_deref()
            .and_then(|kept| serde_json::from_str(kept).ok());
        Keeper {
            retried: kept.is_some(),
            kept: Mutex::new(kept.unwrap_or_else(|| Kept {
                since: Timestamp::now(),
                answer: None,
                before: None,
                head: None,
                ending: None,
                lost: false,
            })),
        }
    }

    pub fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().expect("nothing panics while holding it")
    }
}

impl Agents {
    pub(super) async fn failed(&self, id: i64, error: anyhow::Error, keeper: &Keeper) {
        let owner = &self.pool.instance;
        let mut db = self.db.clone();
        let passes = matches!(
            trouble(&error),
            Some(Trouble::Temporary | Trouble::RateLimited)
        );
        let kept = serde_json::to_string(&*keeper.kept()).unwrap_or_default();
        if passes
            && let Ok(thread) = Thread::get_by_id(&mut db, id).await
            && thread.retries < RETRIES
        {
            let at = Timestamp::now() + self.pool.retry * (1 << thread.retries);
            let reason = format!("{error:#}");
            match database::retry(&self.db, id, owner, at, &reason, &kept).await {
                Ok(true) => {
                    let what = format!(
                        "could not finish the {} step, so it waits for retry {} of {RETRIES}",
                        thread.stage,
                        thread.retries + 1
                    );
                    let bot = self.bot_login();
                    let _ = database::record(&mut db, id, &bot, &what, Some(reason)).await;
                    return;
                }
                Ok(false) => return,
                Err(error) => eprintln!("could not queue a retry of thread {id}: {error:#}"),
            }
        }
        self.crash(id, owner, error).await;
    }

    pub(super) async fn say(
        &self,
        context: &Work<'_>,
        issue: &Issue,
        body: &str,
    ) -> anyhow::Result<()> {
        if context.keeper.retried {
            let since = context.keeper.kept().since;
            let repo = repo_of(&issue.repo)?;
            let number = issue.number as u64;
            let found = match issue.kind {
                IssueKind::Issue => {
                    self.tracker
                        .find_comment(&repo, number, body, since)
                        .await?
                }
                IssueKind::PullRequest => {
                    self.code_host
                        .find_comment(&repo, number, body, since)
                        .await?
                }
            };
            if let Some(posted) = found {
                return self.remember(issue, body, &posted).await;
            }
        }
        self.reply(issue, body).await?;
        Ok(())
    }

    pub(super) async fn finish(&self, context: &Work<'_>, ending: Ending) -> anyhow::Result<()> {
        context.keeper.kept().ending = Some(ending.clone());
        self.say(context, context.issue, &ending.comment).await?;
        let state = if ending.blocked {
            ThreadState::Blocked
        } else {
            ThreadState::WaitingOnUser
        };
        self.set(context.thread, state, &ending.stage).await
    }
}

#[cfg(test)]
mod tests {
    use super::network_failed;

    #[test]
    fn only_network_trouble_makes_git_worth_trying_again() {
        for stderr in [
            "fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host: github.com",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 502",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 429",
            "error: RPC failed; curl 56 Recv failure: Connection reset by peer",
            "remote: Internal Server Error",
        ] {
            assert!(network_failed(stderr), "{stderr}");
        }
        for stderr in [
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 403",
            "error: RPC failed; HTTP 413 curl 22 The requested URL returned error: 413\nfatal: the remote end hung up unexpectedly",
            "! [rejected] chaudiere/1 -> chaudiere/1 (fetch first)",
            "! [remote rejected] main -> main (protected branch hook declined)",
        ] {
            assert!(!network_failed(stderr), "{stderr}");
        }
    }
}
