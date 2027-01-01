use jiff::Timestamp;

use crate::{Fake, GitHub, Posted, Repo, Target};

#[derive(Clone)]
pub enum Tracker {
    GitHub(GitHub),
    Fake(Fake),
}

impl Tracker {
    pub async fn can_steer(&self, repo: &Repo, login: &str) -> anyhow::Result<bool> {
        match self {
            Tracker::GitHub(github) => github.can_write(repo, login).await,
            Tracker::Fake(fake) => fake.can_steer(login),
        }
    }

    pub async fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        match self {
            Tracker::GitHub(github) => github.comment(repo, number, body).await,
            Tracker::Fake(fake) => fake.comment(repo, number, body),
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
            Tracker::GitHub(github) => github.find_comment(repo, number, body, since).await,
            Tracker::Fake(fake) => Ok(fake.find_comment(repo, number, body, since)),
        }
    }

    pub async fn edit_comment(&self, repo: &Repo, id: &str, body: &str) -> anyhow::Result<()> {
        match self {
            Tracker::GitHub(github) => github.edit_comment(repo, id, body).await,
            Tracker::Fake(fake) => fake.edit_comment(id, body),
        }
    }

    pub async fn react(&self, repo: &Repo, target: &Target) -> anyhow::Result<()> {
        match self {
            Tracker::GitHub(github) => github.react(repo, target).await,
            Tracker::Fake(fake) => {
                fake.react(repo, target);
                Ok(())
            }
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
            Tracker::GitHub(github) => github.relabel(repo, number, remove, add).await,
            Tracker::Fake(fake) => {
                fake.relabel(repo, number, remove, add);
                Ok(())
            }
        }
    }

    pub async fn close(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        match self {
            Tracker::GitHub(github) => github.close_issue(repo, number).await,
            Tracker::Fake(fake) => fake.close_issue(repo, number),
        }
    }
}
