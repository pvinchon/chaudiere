use std::collections::HashMap;

use database::{Comment, Issue, IssueKind, Status, Thread, ThreadState};
use jiff::Timestamp;

use super::{Agents, labels::state_label, repo_of, retry::RETRIES, shortened};

fn waiting_on(label: &str, page: &str) -> Option<String> {
    Some(match label {
        "queued" => "a free worker".to_owned(),
        "working" => "nothing, the agent is working".to_owned(),
        "needs interview" => "your answer to the question above".to_owned(),
        "needs review" => {
            "your review: comment to ask for changes, merge the PR or ask me to".to_owned()
        }
        "stuck" => "a reply or a mention here, to try again".to_owned(),
        "needs admin" => {
            format!("an admin: only an admin can move this on, with the buttons at {page}")
        }
        _ => return None,
    })
}

fn body(prefix: &str, dashboard: &str, thread: &Thread, now: Timestamp) -> String {
    let label = state_label(thread, now);
    let mut body = format!("**{prefix}{}**\n", label.unwrap_or(thread.state.name()));
    if thread.state != ThreadState::Done {
        body.push_str(&format!("\n- Step: {}", thread.stage));
    }
    let page = format!("{dashboard}/threads/{}", thread.id);
    if let Some(at) = thread.retry_at
        && thread.state == ThreadState::Queued
    {
        let reason = thread.error.as_deref().unwrap_or_default();
        body.push_str(&format!(
            "\n- Waiting on: another try at {} ({} of {RETRIES}), because {}",
            at.strftime("%H:%M UTC"),
            thread.retries,
            shortened(reason.lines().next().unwrap_or_default())
        ));
    } else if let Some(waiting) = label.and_then(|label| waiting_on(label, &page)) {
        body.push_str(&format!("\n- Waiting on: {waiting}"));
    }
    if let Some(error) = &thread.error
        && matches!(
            thread.state,
            ThreadState::Cancelled | ThreadState::Crashed | ThreadState::Blocked
        )
    {
        body.push_str(&format!("\n- Why: {}", error.lines().next().unwrap_or("")));
    }
    if let Some(pull) = thread.pull
        && thread.pull_id().as_ref() != Some(&thread.issue_id)
    {
        body.push_str(&format!("\n- Pull request: #{pull}"));
    }
    if let Some(summary) = &thread.summary {
        body.push_str(&format!("\n- Latest: {summary}"));
    }
    body.push_str(&format!(
        "\n- Timeline: {}/threads/{}",
        dashboard.trim_end_matches('/'),
        thread.id
    ));
    body
}

impl Agents {
    pub(super) async fn restatus(&self) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let prefix = self.label_prefix();
        let now = Timestamp::now();
        let mut wanted: HashMap<String, (String, Timestamp)> = HashMap::new();
        let mut owner: HashMap<String, i64> = HashMap::new();
        for thread in Thread::all().exec(&mut db).await? {
            let heartbeat = match (thread.state, thread.lease_until) {
                (ThreadState::Running, Some(until)) => until - self.pool.lease,
                _ => thread.updated_at,
            };
            let status = (body(&prefix, &self.dashboard_url, &thread, now), heartbeat);
            if let Some(pull) = thread.pull_id() {
                wanted.insert(pull.clone(), status.clone());
                owner.insert(pull, thread.id);
            }
            owner.insert(thread.issue_id.clone(), thread.id);
            wanted.insert(thread.issue_id, status);
        }
        let stored: HashMap<String, Status> = Status::all()
            .exec(&mut db)
            .await?
            .into_iter()
            .map(|status| (status.issue_id.clone(), status))
            .collect();
        let earlier: Vec<String> = stored
            .keys()
            .filter(|id| !wanted.contains_key(*id))
            .cloned()
            .collect();
        for id in earlier {
            let closed = Issue::filter_by_id(id.clone())
                .first()
                .exec(&mut db)
                .await?
                .is_some_and(|issue| !issue.open);
            if closed {
                let merged = format!("**{prefix}done**\n\n- This part is merged.");
                wanted.insert(id, (merged, now));
            }
        }
        for (id, (body, heartbeat)) in wanted {
            let previous = stored.get(&id);
            if previous.is_some_and(|status| status.body == body) {
                continue;
            }
            let Some(issue) = Issue::filter_by_id(id.clone())
                .first()
                .exec(&mut db)
                .await?
            else {
                continue;
            };
            let shown = format!(
                "{body}\n- Last heartbeat: {}",
                heartbeat.strftime("%Y-%m-%d %H:%M:%S UTC")
            );
            let comment_id = match previous {
                Some(status) => {
                    let repo = repo_of(&issue.repo)?;
                    let comment = &status.comment_id;
                    let edited = match issue.kind {
                        IssueKind::Issue => self.tracker.edit_comment(&repo, comment, &shown).await,
                        IssueKind::PullRequest => {
                            self.code_host.edit_comment(&repo, comment, &shown).await
                        }
                    };
                    if let Err(error) = edited {
                        eprintln!("could not edit the status of {id}: {error:#}");
                        continue;
                    }
                    status.comment_id.clone()
                }
                None => match self.reply(&issue, &shown).await {
                    Ok(id) => id,
                    Err(error) => {
                        eprintln!("could not post the status of {id}: {error:#}");
                        continue;
                    }
                },
            };
            if let Some(thread) = owner.get(&id) {
                let what = match previous {
                    Some(_) => format!("updated the status comment on {id}"),
                    None => format!("posted the status comment on {id}"),
                };
                database::record(
                    &mut db,
                    *thread,
                    &self.bot_login(),
                    &what,
                    Some(body.clone()),
                )
                .await?;
            }
            Comment::filter_by_id(comment_id.clone())
                .update()
                .body(shown)
                .exec(&mut db)
                .await?;
            Status::upsert_by_issue_id(id)
                .comment_id(comment_id)
                .body(body)
                .exec(&mut db)
                .await?;
        }
        Ok(())
    }
}
