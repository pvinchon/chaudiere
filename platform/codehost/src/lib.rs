mod change;
mod description;
mod fake;
mod github;
pub mod github_webhook;
mod health;
mod tracker;
mod trouble;

pub use change::{
    Change, CiResult, CommentSnapshot, IssueKind, IssueSnapshot, Merged, Past, Post, Target,
    mentions,
};
pub use description::with_section;
pub use fake::{Fake, FakeDelivery, FakePull, Outage};
pub use github::GitHub;
pub use health::{Check, MISE_CONFIGS, checks};
pub use tracker::Tracker;
pub use trouble::may_pass;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Repo {
    pub owner: String,
    pub name: String,
}

impl Repo {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

pub struct Listed {
    pub repo: Repo,
    pub public: bool,
    pub description: String,
    pub language: Option<String>,
    pub pushed_at: Option<Timestamp>,
}

pub struct Attempt {
    pub id: u64,
    pub delivery: String,
    pub at: Timestamp,
    pub status: u16,
    pub redelivery: bool,
}

impl Attempt {
    pub fn arrived(&self) -> bool {
        (200..400).contains(&self.status)
    }

    pub fn refused(&self) -> bool {
        matches!(self.status, 400 | 401)
    }
}

pub struct Posted {
    pub id: String,
    pub url: String,
}

pub struct Pull {
    pub number: u64,
    pub url: String,
}

pub enum History {
    GitHub(Box<github::GitHubHistory>),
    Fake(Option<Vec<Past>>),
}

impl History {
    pub async fn next(&mut self) -> anyhow::Result<Option<Vec<Past>>> {
        match self {
            History::GitHub(history) => history.next().await,
            History::Fake(past) => Ok(past.take()),
        }
    }
}

#[derive(Clone)]
pub enum CodeHost {
    GitHub(GitHub),
    Fake(Fake),
}

impl CodeHost {
    pub async fn repos(&self) -> anyhow::Result<Vec<Listed>> {
        match self {
            CodeHost::GitHub(github) => github.repos().await,
            CodeHost::Fake(fake) => Ok(fake.repos()),
        }
    }

    pub async fn point_webhook_at(&self, url: &str) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.point_webhook_at(url).await,
            CodeHost::Fake(fake) => {
                fake.point_webhook_at(url);
                Ok(())
            }
        }
    }

    pub async fn attempts(&self, since: Timestamp) -> anyhow::Result<Vec<Attempt>> {
        match self {
            CodeHost::GitHub(github) => github.attempts(since).await,
            CodeHost::Fake(fake) => Ok(fake.attempts(since)),
        }
    }

    pub async fn redeliver(&self, attempt: u64) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.redeliver(attempt).await,
            CodeHost::Fake(fake) => fake.redeliver(attempt).await,
        }
    }

    pub async fn history(&self, repo: &Repo) -> anyhow::Result<History> {
        match self {
            CodeHost::GitHub(github) => Ok(History::GitHub(Box::new(github.history(repo).await?))),
            CodeHost::Fake(fake) => Ok(History::Fake(Some(fake.history(repo)?))),
        }
    }

    pub async fn comment_exists(&self, repo: &Repo, id: &str) -> anyhow::Result<bool> {
        match self {
            CodeHost::GitHub(github) => github.comment_exists(repo, id).await,
            CodeHost::Fake(fake) => Ok(fake.comment_exists(id)),
        }
    }

    pub async fn edit_comment(&self, repo: &Repo, id: &str, body: &str) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.edit_comment(repo, id, body).await,
            CodeHost::Fake(fake) => fake.edit_comment(id, body),
        }
    }

    pub async fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        match self {
            CodeHost::GitHub(github) => github.comment(repo, number, body).await,
            CodeHost::Fake(fake) => fake.comment(repo, number, body),
        }
    }

    pub async fn find_comment(
        &self,
        repo: &Repo,
        number: u64,
        body: &str,
        since: Timestamp,
    ) -> anyhow::Result<Option<Posted>> {
        match self {
            CodeHost::GitHub(github) => github.find_comment(repo, number, body, since).await,
            CodeHost::Fake(fake) => Ok(fake.find_comment(repo, number, body, since)),
        }
    }

    pub async fn can_write(&self, repo: &Repo, login: &str) -> anyhow::Result<bool> {
        match self {
            CodeHost::GitHub(github) => github.can_write(repo, login).await,
            CodeHost::Fake(_) => Ok(false),
        }
    }

    pub async fn clone_url(&self, repo: &Repo, token: Option<&str>) -> String {
        match self {
            CodeHost::GitHub(_) => format!(
                "https://{}github.com/{}/{}.git",
                token.map_or(String::new(), |token| format!("x-access-token:{token}@")),
                repo.owner,
                repo.name
            ),
            CodeHost::Fake(fake) => fake.clone_url(repo),
        }
    }

    pub async fn default_branch(&self, repo: &Repo) -> anyhow::Result<String> {
        match self {
            CodeHost::GitHub(github) => github.default_branch(repo).await,
            CodeHost::Fake(_) => Ok("main".to_owned()),
        }
    }

    pub async fn open_pull(
        &self,
        repo: &Repo,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<Pull> {
        match self {
            CodeHost::GitHub(github) => github.open_pull(repo, head, base, title, body).await,
            CodeHost::Fake(fake) => fake.open_draft(repo, head, base, title, body),
        }
    }

    pub async fn describe_pull(
        &self,
        repo: &Repo,
        number: u64,
        section: &str,
    ) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.describe_pull(repo, number, section).await,
            CodeHost::Fake(fake) => fake.describe_pull(repo, number, section),
        }
    }

    pub async fn ready_pull(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.ready_pull(repo, number).await,
            CodeHost::Fake(fake) => fake.ready_pull(repo, number),
        }
    }

    pub async fn repo_token(&self, repo: &Repo) -> anyhow::Result<String> {
        match self {
            CodeHost::GitHub(github) => github.repo_token(repo).await,
            CodeHost::Fake(_) => Ok(format!("fake-token-for-{}", repo.full_name())),
        }
    }

    pub async fn pull_head(&self, repo: &Repo, number: u64) -> anyhow::Result<String> {
        match self {
            CodeHost::GitHub(github) => github.pull_head(repo, number).await,
            CodeHost::Fake(fake) => fake.pull_head(repo, number),
        }
    }

    pub async fn relabel(
        &self,
        repo: &Repo,
        number: u64,
        remove: &[String],
        add: Option<(&str, &str)>,
    ) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.relabel(repo, number, remove, add).await,
            CodeHost::Fake(fake) => {
                fake.relabel(repo, number, remove, add);
                Ok(())
            }
        }
    }

    pub async fn react(&self, repo: &Repo, target: &Target) -> anyhow::Result<()> {
        match self {
            CodeHost::GitHub(github) => github.react(repo, target).await,
            CodeHost::Fake(fake) => {
                fake.react(repo, target);
                Ok(())
            }
        }
    }

    pub async fn ci_logs(&self, repo: &Repo, branch: &str) -> anyhow::Result<String> {
        match self {
            CodeHost::GitHub(github) => github.ci_logs(repo, branch).await,
            CodeHost::Fake(fake) => Ok(fake.ci_logs(repo, branch)),
        }
    }

    pub async fn paths(&self, repo: &Repo) -> anyhow::Result<Vec<String>> {
        match self {
            CodeHost::GitHub(github) => github.paths(repo).await,
            CodeHost::Fake(fake) => Ok(fake.paths(repo)),
        }
    }
}
