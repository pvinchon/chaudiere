use std::{
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

use anyhow::{Context, bail};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{Attempt, Listed, Past, Posted, Pull, Repo, Target, trouble::Unavailable};

#[derive(Default, Serialize, Deserialize)]
struct World {
    past: Vec<(Repo, Past)>,
    deleted: Vec<String>,
    failing: bool,
    #[serde(default)]
    outages: Vec<Outage>,
}

#[derive(Serialize, Deserialize)]
pub struct Outage {
    call: String,
    #[serde(default)]
    about: String,
    landed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct SeededRepo {
    repo: Repo,
    paths: Vec<String>,
    description: String,
    private: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct FakePull {
    pub repo: String,
    pub number: u64,
    pub head: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct FakeDelivery {
    pub delivery: String,
    pub event: String,
    pub body: String,
    pub signature: String,
    pub at: Timestamp,
    pub status: u16,
    #[serde(default)]
    pub redelivery: bool,
}

#[derive(Clone)]
pub struct Fake {
    root: PathBuf,
    address: String,
    files: Arc<Mutex<()>>,
    ci_logs: Arc<Mutex<Vec<(String, String, String)>>>,
    closed: Arc<Mutex<Vec<String>>>,
    reactions: Arc<Mutex<Vec<String>>>,
    labels: Arc<Mutex<Vec<String>>>,
    webhook: Arc<Mutex<Option<String>>>,
}

const FIRST_PULL: u64 = 1000;

fn same(one: &Past, other: &Past) -> bool {
    match (one, other) {
        (Past::Issue { issue: one }, Past::Issue { issue: other }) => one.number == other.number,
        (Past::Comment { comment: one, .. }, Past::Comment { comment: other, .. }) => {
            one.id == other.id
        }
        _ => false,
    }
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=fake", "-c", "user.email=fake@fake.invalid"])
        .args(args)
        .output()?;
    if !output.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

impl Fake {
    pub fn new(root: PathBuf, address: String) -> Self {
        Self {
            root,
            address,
            files: Default::default(),
            ci_logs: Default::default(),
            closed: Default::default(),
            reactions: Default::default(),
            labels: Default::default(),
            webhook: Default::default(),
        }
    }

    pub fn point_webhook_at(&self, url: &str) {
        *self.webhook.lock().unwrap() = Some(url.to_owned());
    }

    pub fn webhook(&self) -> Option<String> {
        self.webhook.lock().unwrap().clone()
    }

    pub fn log_delivery(&self, delivery: FakeDelivery) {
        self.with_file("deliveries.json", |log: &mut Vec<FakeDelivery>| {
            log.push(delivery)
        });
    }

    pub fn deliveries(&self) -> Vec<FakeDelivery> {
        self.with_file("deliveries.json", |log: &mut Vec<FakeDelivery>| log.clone())
    }

    pub fn attempts(&self, since: Timestamp) -> Vec<Attempt> {
        let attempts = self.deliveries().into_iter().zip(0..);
        attempts
            .filter(|(attempt, _)| attempt.at >= since)
            .map(|(attempt, id)| Attempt {
                id,
                delivery: attempt.delivery,
                at: attempt.at,
                status: attempt.status,
                redelivery: attempt.redelivery,
            })
            .collect()
    }

    pub async fn redeliver(&self, attempt: u64) -> anyhow::Result<()> {
        let known = self.deliveries().into_iter().nth(attempt as usize);
        let mut again = known.context("no such delivery")?;
        let answer = reqwest::Client::new()
            .post(format!("{}/webhooks/github", self.address))
            .header("x-github-event", &again.event)
            .header("x-github-delivery", &again.delivery)
            .header("x-hub-signature-256", &again.signature)
            .body(again.body.clone())
            .send()
            .await;
        again.status = answer.map_or(502, |answer| answer.status().as_u16());
        again.at = Timestamp::now();
        again.redelivery = true;
        self.log_delivery(again);
        Ok(())
    }

    pub fn can_steer(&self, login: &str) -> anyhow::Result<bool> {
        self.unless_out("can_steer", login, || false)
    }

    fn with_file<F: Default + Serialize + DeserializeOwned, T>(
        &self,
        name: &str,
        change: impl FnOnce(&mut F) -> T,
    ) -> T {
        let _held = self.files.lock().unwrap();
        let file = self.root.join(name);
        let mut content = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let result = change(&mut content);
        std::fs::create_dir_all(&self.root).expect("the fake remotes folder");
        std::fs::write(
            &file,
            serde_json::to_vec(&content).expect("content as JSON"),
        )
        .expect("the fake file");
        result
    }

    fn with_pulls<T>(&self, change: impl FnOnce(&mut Vec<FakePull>) -> T) -> T {
        self.with_file("pulls.json", change)
    }

    fn seeded(&self) -> Vec<SeededRepo> {
        self.with_file("repos.json", |repos: &mut Vec<SeededRepo>| repos.clone())
    }

    fn with_world<T>(&self, change: impl FnOnce(&mut World) -> T) -> T {
        self.with_file("world.json", change)
    }

    pub fn write(&self, repo: Repo, post: Past) {
        self.with_world(|world| {
            world
                .past
                .retain(|(on, known)| *on != repo || !same(known, &post));
            world.past.push((repo, post));
        });
    }

    pub fn delete_comment(&self, id: &str) {
        self.with_world(|world| {
            world.past.retain(
                |(_, past)| !matches!(past, Past::Comment { comment, .. } if comment.id == id),
            );
            world.deleted.push(id.to_owned());
        });
    }

    pub fn fail_history(&self, failing: bool) {
        self.with_world(|world| world.failing = failing);
    }

    pub fn break_call(&self, outage: Outage) {
        self.with_world(|world| world.outages.push(outage));
    }

    fn unless_out<T>(
        &self,
        call: &'static str,
        about: &str,
        act: impl FnOnce() -> T,
    ) -> anyhow::Result<T> {
        let outage = self.with_world(|world| {
            let at = world
                .outages
                .iter()
                .position(|outage| outage.call == call && about.contains(&outage.about))?;
            Some(world.outages.remove(at))
        });
        let Some(outage) = outage else {
            return Ok(act());
        };
        if outage.landed {
            act();
        }
        Err(Unavailable(call).into())
    }

    pub fn comment_exists(&self, id: &str) -> bool {
        self.with_world(|world| !world.deleted.iter().any(|deleted| deleted == id))
    }

    pub fn history(&self, repo: &Repo) -> anyhow::Result<Vec<Past>> {
        let (failing, mut past) = self.with_world(|world| {
            let past = world.past.iter().filter(|(on, _)| on == repo);
            let past: Vec<Past> = past.map(|(_, past)| past.clone()).collect();
            (world.failing, past)
        });
        if failing {
            bail!("the fake code host is down");
        }
        past.sort_by_key(|past| matches!(past, Past::Comment { .. }));
        Ok(past)
    }

    fn remote(&self, repo: &Repo) -> PathBuf {
        self.root
            .join(&repo.owner)
            .join(format!("{}.git", repo.name))
    }

    pub fn seed_repo(
        &self,
        repo: Repo,
        paths: Vec<String>,
        description: String,
        private: bool,
    ) -> anyhow::Result<()> {
        let remote = self.remote(&repo);
        let draft = self.root.join("drafts").join(&repo.owner).join(&repo.name);
        std::fs::create_dir_all(&remote)?;
        std::fs::create_dir_all(&draft)?;
        git(&remote, &["init", "--bare", "-q", "-b", "main"])?;
        git(&draft, &["init", "-q", "-b", "main"])?;
        for path in &paths {
            let file = draft.join(path);
            std::fs::create_dir_all(file.parent().context("a path has no folder")?)?;
            std::fs::write(file, "")?;
        }
        git(&draft, &["add", "-A"])?;
        git(
            &draft,
            &["commit", "-q", "--allow-empty", "-m", "Initial commit"],
        )?;
        let url = remote.to_string_lossy().into_owned();
        git(&draft, &["push", "-q", &url, "main"])?;
        std::fs::remove_dir_all(&draft)?;
        self.with_file("repos.json", |repos: &mut Vec<SeededRepo>| {
            repos.push(SeededRepo {
                repo,
                paths,
                description,
                private,
            })
        });
        Ok(())
    }

    pub fn set_private(&self, repo: &Repo, private: bool) {
        self.with_file("repos.json", |repos: &mut Vec<SeededRepo>| {
            for seeded in repos.iter_mut().filter(|seeded| seeded.repo == *repo) {
                seeded.private = private;
            }
        });
    }

    pub fn repos(&self) -> Vec<Listed> {
        self.seeded()
            .into_iter()
            .map(|seeded| Listed {
                repo: seeded.repo,
                public: !seeded.private,
                description: seeded.description,
                language: None,
                pushed_at: None,
            })
            .collect()
    }

    pub fn paths(&self, repo: &Repo) -> Vec<String> {
        self.seeded()
            .into_iter()
            .find(|seeded| &seeded.repo == repo)
            .map(|seeded| seeded.paths)
            .unwrap_or_default()
    }

    pub fn clone_url(&self, repo: &Repo) -> String {
        format!("file://{}", self.remote(repo).display())
    }

    fn posted(repo: &Repo, number: u64, id: &str) -> Posted {
        Posted {
            id: format!("fake:{id}"),
            url: format!(
                "https://fake.invalid/{}/issues/{number}#{id}",
                repo.full_name()
            ),
        }
    }

    pub fn find_comment(
        &self,
        repo: &Repo,
        number: u64,
        body: &str,
        since: Timestamp,
    ) -> Option<Posted> {
        let folder = std::fs::read_dir(self.root.join("comments")).ok()?;
        folder.flatten().find_map(|file| {
            let written = Timestamp::try_from(file.metadata().ok()?.modified().ok()?).ok()?;
            let same = std::fs::read_to_string(file.path()).ok()? == body;
            (same && written >= since)
                .then(|| Self::posted(repo, number, &file.file_name().to_string_lossy()))
        })
    }

    pub fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        self.unless_out("comment", body, || self.write_comment(repo, number, body))
    }

    fn write_comment(&self, repo: &Repo, number: u64, body: &str) -> Posted {
        let folder = self.root.join("comments");
        std::fs::create_dir_all(&folder).expect("the fake comments folder");
        let mut id = 1;
        let mut file = loop {
            match std::fs::File::create_new(folder.join(id.to_string())) {
                Ok(file) => break file,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => id += 1,
                Err(error) => panic!("the fake comment file: {error}"),
            }
        };
        file.write_all(body.as_bytes())
            .expect("the fake comment body");
        Self::posted(repo, number, &id.to_string())
    }

    pub fn seed_pull(
        &self,
        repo: &Repo,
        head: &str,
        title: &str,
        files: &[(String, String)],
    ) -> anyhow::Result<Pull> {
        let remote = self.remote(repo);
        let draft = self.root.join("drafts").join(&repo.owner).join(head);
        let url = remote.to_string_lossy().into_owned();
        std::fs::create_dir_all(&draft)?;
        git(&draft, &["clone", "-q", &url, "."])?;
        git(&draft, &["checkout", "-q", "-b", head])?;
        for (path, content) in files {
            let file = draft.join(path);
            std::fs::create_dir_all(file.parent().context("a path has no folder")?)?;
            std::fs::write(file, content)?;
        }
        git(&draft, &["add", "-A"])?;
        git(&draft, &["commit", "-q", "-m", "Human work"])?;
        git(&draft, &["push", "-q", "origin", head])?;
        std::fs::remove_dir_all(&draft)?;
        Ok(self.open_pull(repo, head, "main", title, "Their description.", false))
    }

    pub fn push(
        &self,
        repo: &Repo,
        branch: &str,
        files: &[(String, String)],
    ) -> anyhow::Result<()> {
        let remote = self.remote(repo);
        let draft = self.root.join("drafts").join(&repo.owner).join("push");
        let url = remote.to_string_lossy().into_owned();
        std::fs::create_dir_all(&draft)?;
        git(&draft, &["clone", "-q", "-b", branch, &url, "."])?;
        for (path, content) in files {
            let file = draft.join(path);
            std::fs::create_dir_all(file.parent().context("a path has no folder")?)?;
            std::fs::write(file, content)?;
        }
        git(&draft, &["add", "-A"])?;
        git(&draft, &["commit", "-q", "-m", "Someone else's change"])?;
        git(&draft, &["push", "-q", "origin", branch])?;
        std::fs::remove_dir_all(&draft)?;
        Ok(())
    }

    pub fn pull_head(&self, repo: &Repo, number: u64) -> anyhow::Result<String> {
        self.pulls()
            .into_iter()
            .find(|pull| pull.repo == repo.full_name() && pull.number == number)
            .map(|pull| pull.head)
            .context("no such pull request")
    }

    pub fn open_draft(
        &self,
        repo: &Repo,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<Pull> {
        self.unless_out("open_pull", title, || {
            self.open_pull(repo, head, base, title, body, true)
        })
    }

    pub fn open_pull(
        &self,
        repo: &Repo,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
        draft: bool,
    ) -> Pull {
        let number = self.with_pulls(|pulls| {
            let open = pulls
                .iter()
                .find(|pull| pull.repo == repo.full_name() && pull.head == head);
            if let Some(open) = open {
                return open.number;
            }
            let number = FIRST_PULL + pulls.len() as u64;
            pulls.push(FakePull {
                repo: repo.full_name(),
                number,
                head: head.to_owned(),
                base: base.to_owned(),
                title: title.to_owned(),
                body: body.to_owned(),
                draft,
            });
            number
        });
        Pull {
            number,
            url: format!("https://fake.invalid/{}/pull/{number}", repo.full_name()),
        }
    }

    fn pull_mut<T>(
        &self,
        repo: &Repo,
        number: u64,
        change: impl FnOnce(&mut FakePull) -> T,
    ) -> anyhow::Result<T> {
        self.with_pulls(|pulls| {
            let pull = pulls
                .iter_mut()
                .find(|pull| pull.repo == repo.full_name() && pull.number == number)
                .context("no such pull request")?;
            Ok(change(pull))
        })
    }

    pub fn describe_pull(&self, repo: &Repo, number: u64, section: &str) -> anyhow::Result<()> {
        self.pull_mut(repo, number, |pull| {
            pull.body = crate::with_section(&pull.body, section)
        })
    }

    pub fn ready_pull(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        self.pull_mut(repo, number, |pull| pull.draft = false)
    }

    pub fn pulls(&self) -> Vec<FakePull> {
        self.with_pulls(|pulls| pulls.clone())
    }

    pub fn close_issue(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        self.unless_out("close", "", || {
            self.closed
                .lock()
                .unwrap()
                .push(format!("{}#{number}", repo.full_name()));
        })
    }

    pub fn react(&self, repo: &Repo, target: &Target) {
        let on = match target {
            Target::Issue(number) => format!("{}#{number}", repo.full_name()),
            Target::Comment(id) => id.clone(),
        };
        self.reactions.lock().unwrap().push(on);
    }

    pub fn edit_comment(&self, id: &str, body: &str) -> anyhow::Result<()> {
        let number: usize = id.trim_start_matches("fake:").parse()?;
        let file = self.root.join("comments").join(number.to_string());
        if !file.exists() {
            bail!("no comment {id}");
        }
        std::fs::write(file, body)?;
        Ok(())
    }

    pub fn relabel(&self, repo: &Repo, number: u64, remove: &[String], add: Option<(&str, &str)>) {
        let on = format!("{}#{number}", repo.full_name());
        let mut labels = self.labels.lock().unwrap();
        labels.extend(remove.iter().map(|name| format!("-{on} {name}")));
        labels.extend(add.map(|(name, _)| format!("+{on} {name}")));
    }

    pub fn labels(&self) -> Vec<String> {
        self.labels.lock().unwrap().clone()
    }

    pub fn reactions(&self) -> Vec<String> {
        self.reactions.lock().unwrap().clone()
    }

    pub fn closed(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }

    pub fn merge(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        let pull = self
            .pulls()
            .into_iter()
            .find(|pull| pull.repo == repo.full_name() && pull.number == number)
            .context("no such pull request")?;
        let bare = self
            .root
            .join(&repo.owner)
            .join(format!("{}.git", repo.name));
        git(
            &bare,
            &[
                "update-ref",
                &format!("refs/heads/{}", pull.base),
                &format!("refs/heads/{}", pull.head),
            ],
        )
    }

    pub fn fail_ci(&self, repo: &Repo, branch: &str, log: &str) {
        self.ci_logs
            .lock()
            .unwrap()
            .push((repo.full_name(), branch.to_owned(), log.to_owned()));
    }

    pub fn ci_logs(&self, repo: &Repo, branch: &str) -> String {
        self.ci_logs
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(name, on, _)| *name == repo.full_name() && on == branch)
            .map(|(_, _, log)| log.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instances_sharing_remotes_share_comments() {
        let root = std::env::temp_dir().join(format!("fake-comments-{}", std::process::id()));
        let (first, second) = (
            Fake::new(root.clone(), String::new()),
            Fake::new(root.clone(), String::new()),
        );
        let repo = Repo {
            owner: "acme".to_owned(),
            name: "app".to_owned(),
        };
        let status = first.comment(&repo, 1, "status").unwrap().id;
        let reply = second.comment(&repo, 1, "reply").unwrap().id;
        let edited = second.edit_comment(&status, "new status");
        let missing = second.edit_comment("fake:99", "nothing");
        let _ = std::fs::remove_dir_all(&root);
        assert_ne!(status, reply);
        assert!(edited.is_ok());
        assert!(missing.is_err());
    }
}
