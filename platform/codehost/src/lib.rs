mod change;
mod fake;
mod github;
pub mod github_webhook;
mod health;

pub use change::{Change, CommentSnapshot, ThreadKind, ThreadSnapshot};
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

    pub async fn paths(&self, repo: &Repo) -> anyhow::Result<Vec<String>> {
        match self {
            CodeHost::GitHub(github) => github.paths(repo).await,
            CodeHost::Fake(fake) => Ok(fake.paths(repo)),
        }
    }
}
