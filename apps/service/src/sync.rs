use std::{collections::HashSet, sync::atomic::Ordering, time::Duration};

use anyhow::{Context, bail};
use codehost::{Change, IssueSnapshot, Merged, Past, Post, Target};
use database::{Comment, Issue, IssueKind, Repo};
use jiff::Timestamp;
use tokio::time::Instant;

use crate::{
    agents::{Agents, repo_of},
    inbox::{self, Receipt, Source},
};

const RETRY: Duration = Duration::from_secs(60);
const OVERLAP: Duration = Duration::from_secs(60);

fn snapshot(issue: &Issue) -> anyhow::Result<IssueSnapshot> {
    Ok(IssueSnapshot {
        repo: repo_of(&issue.repo)?,
        number: issue.number as u64,
        kind: match issue.kind {
            IssueKind::Issue => codehost::IssueKind::Issue,
            IssueKind::PullRequest => codehost::IssueKind::PullRequest,
        },
        title: issue.title.clone(),
        body: issue.body.clone(),
        open: issue.open,
        merged: issue.merged,
        author: issue.author.clone(),
        author_can_write: issue.writer == Some(true),
        url: issue.url.clone(),
        labels: None,
        updated_at: Some(issue.updated_at),
    })
}

impl Agents {
    pub async fn keep_synced(self) {
        let mut starting = true;
        let mut list_after = Instant::now();
        loop {
            if Instant::now() >= list_after && self.pool.relist.swap(false, Ordering::Relaxed) {
                match self.list_repos(starting).await {
                    Ok(()) => starting = false,
                    Err(error) => {
                        eprintln!("could not list the repos: {error:#}");
                        self.pool.relist.store(true, Ordering::Relaxed);
                        list_after = Instant::now() + RETRY;
                    }
                }
            }
            if let Err(error) = self.sync_due().await {
                eprintln!("syncing: {error:#}");
            }
            tokio::select! {
                _ = self.pool.sync.notified() => {}
                _ = tokio::time::sleep(self.pool.poll) => {}
            }
        }
    }

    async fn list_repos(&self, starting: bool) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let known = Repo::all().exec(&mut db).await?;
        let listed: HashSet<String> = self
            .code_host
            .repos()
            .await?
            .iter()
            .map(|listed| listed.repo.full_name())
            .collect();
        for gone in known.iter().filter(|repo| !listed.contains(&repo.name)) {
            Repo::filter_by_name(gone.name.clone())
                .delete()
                .exec(&mut db)
                .await?;
        }
        for name in &listed {
            database::add_repo(&mut db, name).await?;
        }
        if starting {
            Repo::all().update().catch_up(true).exec(&mut db).await?;
        }
        Ok(())
    }

    async fn sync_due(&self) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let mut due: Vec<Repo> = Repo::all().exec(&mut db).await?;
        due.retain(Repo::is_due);
        due.sort_by_key(|repo| repo.synced_from.is_some());
        let instance = &self.pool.instance;
        for Repo { name, .. } in due {
            let until = Timestamp::now() + self.pool.lease;
            if !database::lease_sync(&self.db, &name, instance, until).await? {
                continue;
            }
            let repo = Repo::get_by_name(&mut db, &name).await?;
            let started = Timestamp::now();
            let full = repo.synced_from.is_none() || repo.resync;
            match self.sync(&repo, full).await {
                Ok(()) => {
                    database::synced(&self.db, &name, instance, started - OVERLAP, full).await?
                }
                Err(error) => {
                    eprintln!("could not sync {name}: {error:#}");
                    let retry_at = Timestamp::now() + RETRY;
                    let error = format!("{error:#}");
                    database::sync_failed(&self.db, &name, instance, &error, retry_at).await?;
                }
            }
            self.pool.wake.notify_one();
        }
        Ok(())
    }

    async fn sync(&self, repo: &Repo, full: bool) -> anyhow::Result<()> {
        let (owner, name) = repo.name.split_once('/').context("bad repo name")?;
        let on_host = codehost::Repo {
            owner: owner.to_owned(),
            name: name.to_owned(),
        };
        let since = repo.synced_from.filter(|_| !full);
        let first = repo.synced_from.is_none();
        let mut history = self.code_host.history(&on_host, since).await?;
        let mut listed = HashSet::new();
        loop {
            let fetched = Timestamp::now();
            let Some(page) = history.next().await? else {
                break;
            };
            let until = Timestamp::now() + self.pool.lease;
            if !database::lease_sync(&self.db, &repo.name, &self.pool.instance, until).await? {
                bail!("another instance took this sync over");
            }
            for past in page {
                if let Past::Comment { comment, .. } = &past {
                    listed.insert(comment.id.clone());
                }
                self.take_in(&on_host, past, Source::Sync { fetched, first })
                    .await?;
            }
        }
        if full {
            self.forget_deleted(&on_host, &listed).await?;
        }
        Ok(())
    }

    async fn take_in(
        &self,
        repo: &codehost::Repo,
        past: Past,
        source: Source<'_>,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let acts = !matches!(source, Source::Sync { first: true, .. });
        let number = match &past {
            Past::Issue { issue } => issue.number,
            Past::Comment { number, .. } => *number,
        };
        let known = Issue::filter_by_id(format!("{}#{number}", repo.full_name()))
            .first()
            .exec(&mut db)
            .await?;
        let (change, merged) = match (past, known) {
            (Past::Issue { issue }, known) => {
                let opened = (acts && known.is_none() && issue.open).then(|| Post {
                    author: issue.author.clone(),
                    body: issue.body.clone(),
                    can_write: issue.author_can_write,
                });
                let closed = !issue.open && known.is_some_and(|known| known.open);
                let merged = if issue.merged && closed {
                    Some(Merged {
                        repo: repo.clone(),
                        number,
                        branch: self.code_host.pull_head(repo, number).await?,
                    })
                } else {
                    None
                };
                (
                    Change::Issue {
                        issue,
                        opened,
                        closed,
                    },
                    merged,
                )
            }
            (Past::Comment { .. }, None) => return Ok(()),
            (Past::Comment { comment, .. }, Some(issue)) => {
                let new = Comment::filter_by_id(comment.id.clone())
                    .first()
                    .exec(&mut db)
                    .await?
                    .is_none();
                let created = (acts && new && issue.open).then(|| Post {
                    author: comment.author.clone(),
                    body: comment.body.clone(),
                    can_write: comment.author_can_write,
                });
                let change = Change::Comment {
                    issue: snapshot(&issue)?,
                    comment,
                    created,
                    deleted: false,
                };
                (change, None)
            }
        };
        let incoming = inbox::incoming(self, Some(&change)).await?;
        let target: Target = change.target();
        let issue = change.issue().clone();
        let bot = self.bot_login();
        let receipt =
            inbox::receive(&self.db, &bot, incoming, source, Some(change), merged).await?;
        if matches!(receipt, Receipt::Stored { read: true }) {
            inbox::acknowledge(self, &issue, &target).await;
        }
        Ok(())
    }

    async fn forget_deleted(
        &self,
        repo: &codehost::Repo,
        listed: &HashSet<String>,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let prefix = format!("{}#", repo.full_name());
        for comment in Comment::all().exec(&mut db).await? {
            if comment.issue_id.starts_with(&prefix)
                && !listed.contains(&comment.id)
                && !self.code_host.comment_exists(repo, &comment.id).await?
            {
                Comment::filter_by_id(comment.id)
                    .delete()
                    .exec(&mut db)
                    .await?;
            }
        }
        Ok(())
    }
}
