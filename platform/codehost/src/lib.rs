mod change;
mod fake;
mod github;
pub mod github_webhook;
mod health;

pub use change::{Change, CommentSnapshot, Post, ThreadKind, ThreadSnapshot, mentions};
pub use fake::Fake;
pub use github::GitHub;
pub use health::{Check, checks};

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

pub struct Posted {
    pub id: String,
    pub url: String,
}

#[derive(Clone)]
pub enum CodeHost {
    GitHub(GitHub),
    Fake(Fake),
}

impl CodeHost {
    pub async fn repos(&self) -> anyhow::Result<Vec<Repo>> {
        match self {
            CodeHost::GitHub(github) => github.repos().await,
            CodeHost::Fake(fake) => Ok(fake.repos()),
        }
    }

    pub async fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        match self {
            CodeHost::GitHub(github) => github.comment(repo, number, body).await,
            CodeHost::Fake(fake) => Ok(fake.comment(repo, number, body)),
        }
    }

    pub async fn can_write(&self, repo: &Repo, login: &str) -> anyhow::Result<bool> {
        match self {
            CodeHost::GitHub(github) => github.can_write(repo, login).await,
            CodeHost::Fake(_) => Ok(false),
        }
    }

    pub async fn repo_token(&self, repo: &Repo) -> anyhow::Result<String> {
        match self {
            CodeHost::GitHub(github) => github.repo_token(repo).await,
            CodeHost::Fake(_) => Ok(format!("fake-token-for-{}", repo.full_name())),
        }
    }

    pub async fn paths(&self, repo: &Repo) -> anyhow::Result<Vec<String>> {
        match self {
            CodeHost::GitHub(github) => github.paths(repo).await,
            CodeHost::Fake(fake) => Ok(fake.paths(repo)),
        }
    }
}
