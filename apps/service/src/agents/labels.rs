use std::collections::HashMap;

use codehost::Repo;
use database::{Issue, Labels, Thread, ThreadState};
use jiff::Timestamp;

use super::{Agents, INTERVIEWER, MERGE};

pub(super) fn state_label(thread: &Thread, now: Timestamp) -> Option<&'static str> {
    Some(match thread.state {
        ThreadState::Queued => "queued",
        ThreadState::Running if thread.lease_until.is_none_or(|until| until < now) => "queued",
        ThreadState::Running => "working",
        ThreadState::WaitingOnUser if thread.stage == INTERVIEWER => "needs interview",
        ThreadState::WaitingOnUser if thread.stage == MERGE => "needs review",
        ThreadState::WaitingOnUser | ThreadState::Blocked | ThreadState::Crashed => "stuck",
        ThreadState::BlockedByScreener | ThreadState::Paused | ThreadState::OutOfTokens => {
            "needs admin"
        }
        ThreadState::Done => "done",
        ThreadState::Cancelled => return None,
    })
}

fn color(label: &str) -> &'static str {
    match label {
        "working" => "1d76db",
        "needs interview" | "needs review" => "fbca04",
        "stuck" => "f9a03f",
        "needs admin" => "b60205",
        "done" => "0e8a16",
        _ => "d4d4d4",
    }
}

pub(super) fn place(id: &str) -> Option<(Repo, u64)> {
    let (repo, number) = id.rsplit_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    Some((
        Repo {
            owner: owner.to_owned(),
            name: name.to_owned(),
        },
        number.parse().ok()?,
    ))
}

impl Agents {
    pub fn label_prefix(&self) -> String {
        format!("{}: ", self.bot.trim_end_matches("-bot"))
    }

    pub(super) async fn relabel(&self) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let prefix = self.label_prefix();
        let now = Timestamp::now();
        let mut wanted: HashMap<String, Option<&str>> = HashMap::new();
        let mut owner: HashMap<String, i64> = HashMap::new();
        for thread in Thread::all().exec(&mut db).await? {
            let label = state_label(&thread, now);
            if let (Some(pull), Some((repo, _))) = (thread.pull, thread.issue_id.rsplit_once('#')) {
                wanted.insert(format!("{repo}#{pull}"), label);
                owner.insert(format!("{repo}#{pull}"), thread.id);
            }
            owner.insert(thread.issue_id.clone(), thread.id);
            wanted.insert(thread.issue_id, label);
        }
        let stored: HashMap<String, Vec<String>> = Labels::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .map(|labels| {
                let names = labels.names.lines().filter(|name| !name.is_empty());
                (labels.issue_id, names.map(str::to_owned).collect())
            })
            .collect();
        for (id, names) in &stored {
            if wanted.contains_key(id) || !names.iter().any(|name| name.starts_with(&prefix)) {
                continue;
            }
            let open = Issue::filter_by_id(id.clone())
                .first()
                .exec(&mut db)
                .await?
                .is_some_and(|issue| issue.open);
            wanted.insert(id.clone(), (!open).then_some("done"));
        }
        for (id, label) in wanted {
            let names = stored.get(&id).cloned().unwrap_or_default();
            let want = label.map(|label| format!("{prefix}{label}"));
            let remove: Vec<String> = names
                .iter()
                .filter(|name| name.starts_with(&prefix) && Some(*name) != want.as_ref())
                .cloned()
                .collect();
            let add = want.as_ref().filter(|want| !names.contains(want));
            if remove.is_empty() && add.is_none() {
                continue;
            }
            let Some((repo, number)) = place(&id) else {
                continue;
            };
            let add = add
                .zip(label)
                .map(|(name, label)| (name.as_str(), color(label)));
            if let Err(error) = self.code_host.relabel(&repo, number, &remove, add).await {
                eprintln!("could not relabel {id}: {error:#}");
                continue;
            }
            if let Some(thread) = owner.get(&id) {
                let what = match &want {
                    Some(want) => format!("labelled {id} {want}"),
                    None => format!("removed the state label from {id}"),
                };
                database::record(&mut db, *thread, &self.bot_login(), &what, None).await?;
            }
            let kept: Vec<String> = names
                .into_iter()
                .filter(|name| !name.starts_with(&prefix))
                .chain(want)
                .collect();
            Labels::upsert_by_issue_id(id)
                .names(kept.join("\n"))
                .exec(&mut db)
                .await?;
        }
        Ok(())
    }
}
