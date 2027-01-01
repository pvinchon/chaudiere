use codehost::{Change, CiResult, CommentSnapshot, IssueSnapshot, Merged, Target, mentions};
use database::{Comment, Db, Delivery, Issue, IssueKind, Labels, Thread, ThreadState};
use jiff::Timestamp;
use toasty::Executor;

use crate::agents::{self, Agents};

pub enum Receipt {
    Stored { read: bool },
    Duplicate,
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Delivery { id: &'a str, event: &'a str },
    Sync { fetched: Timestamp, first: bool },
}

pub struct Incoming {
    pub mention: bool,
    pub writer: bool,
}

async fn record_once(db: &mut impl Executor, id: &str, kind: &str) -> toasty::Result<bool> {
    let recorded = Delivery::upsert_by_delivery_id(id.to_owned())
        .kind(kind.to_owned())
        .received_at(Timestamp::now())
        .or_ignore()
        .exec(db)
        .await?;
    Ok(recorded.is_some())
}

fn kind(kind: codehost::IssueKind) -> IssueKind {
    match kind {
        codehost::IssueKind::Issue => IssueKind::Issue,
        codehost::IssueKind::PullRequest => IssueKind::PullRequest,
    }
}

async fn store_issue(
    db: &mut impl Executor,
    bot: &str,
    issue: &IssueSnapshot,
    writer: Option<bool>,
    updated_at: Timestamp,
) -> toasty::Result<()> {
    let known = Issue::filter_by_id(issue.id()).first().exec(db).await?;
    let writer = (issue.author == bot || issue.author_can_write)
        .then_some(true)
        .or(writer)
        .or(known.and_then(|known| known.writer));
    Issue::upsert_by_id(issue.id())
        .repo(issue.repo.full_name())
        .number(issue.number as i64)
        .kind(kind(issue.kind))
        .title(issue.title.clone())
        .body(issue.body.clone())
        .open(issue.open)
        .merged(issue.merged)
        .author(issue.author.clone())
        .url(issue.url.clone())
        .writer(writer)
        .updated_at(updated_at)
        .exec(db)
        .await?;
    if let Some(labels) = &issue.labels {
        if labels.is_empty() {
            Labels::filter_by_issue_id(issue.id())
                .delete()
                .exec(db)
                .await?;
        } else {
            Labels::upsert_by_issue_id(issue.id())
                .names(labels.join("\n"))
                .exec(db)
                .await?;
        }
    }
    Ok(())
}

async fn store_comment(
    db: &mut impl Executor,
    bot: &str,
    issue: &IssueSnapshot,
    comment: &CommentSnapshot,
    writer: Option<bool>,
    old: bool,
    created: bool,
) -> toasty::Result<()> {
    let known = Comment::filter_by_id(comment.id.clone())
        .first()
        .exec(db)
        .await?;
    let body = known
        .as_ref()
        .filter(|_| created)
        .map_or(&comment.body, |known| &known.body)
        .clone();
    let now = Timestamp::now();
    let created_at = comment
        .created_at
        .or(known.as_ref().map(|known| known.created_at))
        .unwrap_or(now);
    let stored_at = known
        .as_ref()
        .map_or(if old { created_at } else { now }, |known| known.stored_at);
    let writer = (comment.author == bot || comment.author_can_write)
        .then_some(true)
        .or(writer)
        .or(known.and_then(|known| known.writer));
    Comment::upsert_by_id(comment.id.clone())
        .issue_id(issue.id())
        .author(comment.author.clone())
        .body(body)
        .url(comment.url.clone())
        .writer(writer)
        .created_at(created_at)
        .stored_at(stored_at)
        .exec(db)
        .await?;
    Ok(())
}

pub async fn incoming(
    agents: &Agents,
    change: Option<&Change>,
) -> anyhow::Result<Option<Incoming>> {
    let Some(change) = change else {
        return Ok(None);
    };
    let Some(post) = change.new_post() else {
        return Ok(None);
    };
    if post.author == agents.bot_login() {
        return Ok(None);
    }
    let mention = mentions(&post.body, &agents.bot);
    let mut db = agents.db.clone();
    let has_thread = thread_of(&mut db, change.issue()).await?.is_some();
    if !mention && !has_thread {
        return Ok(None);
    }
    let writer = post.can_write
        || agents
            .can_steer(
                kind(change.issue().kind),
                &change.issue().repo,
                &post.author,
            )
            .await?;
    Ok(Some(Incoming { mention, writer }))
}

async fn queue_rebases(
    db: &mut impl Executor,
    repo: &str,
    except: Option<i64>,
) -> toasty::Result<()> {
    for thread in Thread::all().exec(db).await? {
        if thread.repo == repo
            && Some(thread.id) != except
            && thread.state == ThreadState::WaitingOnUser
            && thread.stage == agents::MERGE
        {
            Thread::filter_by_id(thread.id)
                .update()
                .state(ThreadState::Queued)
                .stage(agents::REBASER)
                .updated_at(Timestamp::now())
                .exec(db)
                .await?;
        }
    }
    Ok(())
}

async fn thread_of(
    db: &mut impl Executor,
    issue: &IssueSnapshot,
) -> toasty::Result<Option<Thread>> {
    if let Some(thread) = Thread::filter_by_issue_id(issue.id())
        .first()
        .exec(db)
        .await?
    {
        return Ok(Some(thread));
    }
    if issue.kind != codehost::IssueKind::PullRequest {
        return Ok(None);
    }
    let repo = issue.repo.full_name();
    Ok(Thread::filter_by_pull(Some(issue.number as i64))
        .exec(db)
        .await?
        .into_iter()
        .find(|thread| thread.repo == repo))
}

pub async fn receive_ci(db: &Db, delivery_id: &str, ci: CiResult) -> toasty::Result<Receipt> {
    let mut db = db.clone();
    let mut tx = db.transaction().await?;
    if !record_once(&mut tx, delivery_id, "check_suite").await? {
        tx.rollback().await?;
        return Ok(Receipt::Duplicate);
    }
    let repo = ci.repo.full_name();
    let thread = Thread::filter_by_branch(Some(ci.branch.clone()))
        .exec(&mut tx)
        .await?
        .into_iter()
        .find(|thread| thread.repo == repo);
    let at = ci.at.unwrap_or_else(Timestamp::now);
    let last = thread.as_ref().and_then(|thread| thread.ci_at);
    if last.is_some_and(|last| last > at) {
        tx.commit().await?;
        return Ok(Receipt::Stored { read: false });
    }
    if thread.is_none() {
        queue_rebases(&mut tx, &repo, None).await?;
    }
    if let Some(thread) = &thread {
        Thread::filter_by_id(thread.id)
            .update()
            .ci_sha(Some(ci.sha.clone()))
            .ci_passed(Some(ci.passed))
            .ci_at(Some(at))
            .exec(&mut tx)
            .await?;
        let what = if ci.passed { "CI passed" } else { "CI failed" };
        database::record(
            &mut tx,
            thread.id,
            "CI",
            &format!("{what} on {}", ci.branch),
            Some(ci.sha.clone()).filter(|sha| !sha.is_empty()),
        )
        .await?;
    }
    if let Some(thread) = thread.filter(|thread| {
        thread.state == ThreadState::WaitingOnUser && thread.stage == agents::MERGE
    }) {
        let update = Thread::filter_by_id(thread.id)
            .update()
            .updated_at(Timestamp::now());
        if ci.passed {
            update.attempts(0).exec(&mut tx).await?;
        } else {
            update
                .state(ThreadState::Queued)
                .stage(agents::CI_FIXER)
                .exec(&mut tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(Receipt::Stored { read: false })
}

pub async fn acknowledge(agents: &Agents, issue: &IssueSnapshot, target: &Target) {
    let reacted = match issue.kind {
        codehost::IssueKind::Issue => agents.tracker.react(&issue.repo, target).await,
        codehost::IssueKind::PullRequest => agents.code_host.react(&issue.repo, target).await,
    };
    if let Err(error) = reacted {
        eprintln!(
            "could not react to {target:?} in {}: {error:#}",
            issue.repo.full_name()
        );
    }
}

pub async fn receive(
    db: &Db,
    bot: &str,
    incoming: Option<Incoming>,
    source: Source<'_>,
    change: Option<Change>,
    merged: Option<Merged>,
) -> toasty::Result<Receipt> {
    let mut db = db.clone();
    let mut tx = db.transaction().await?;
    if let Source::Delivery { id, event } = source
        && !record_once(&mut tx, id, event).await?
    {
        tx.rollback().await?;
        return Ok(Receipt::Duplicate);
    }
    let Some(change) = change else {
        tx.commit().await?;
        return Ok(Receipt::Stored { read: false });
    };
    database::add_repo(&mut tx, &change.issue().repo.full_name()).await?;
    let known = Issue::filter_by_id(change.issue().id())
        .first()
        .exec(&mut tx)
        .await?;
    let poster = incoming
        .as_ref()
        .map(|incoming| incoming.writer)
        .or_else(|| {
            change
                .new_post()
                .filter(|post| post.can_write)
                .map(|_| true)
        });
    let comment_is_post = matches!(change, Change::Comment { .. });
    let synced = matches!(source, Source::Sync { .. });
    let updated_at = change.issue().updated_at.unwrap_or(match source {
        Source::Delivery { .. } => Timestamp::now(),
        Source::Sync { fetched, .. } => fetched,
    });
    let newer = known.filter(|known| known.updated_at > updated_at);
    if synced && !comment_is_post && newer.is_some() {
        tx.rollback().await?;
        return Ok(Receipt::Stored { read: false });
    }
    let open_since = newer.as_ref().is_some_and(|newer| newer.open);
    let closed_since = newer.as_ref().is_some_and(|newer| !newer.open);
    if newer.is_none() && !(synced && comment_is_post) {
        store_issue(
            &mut tx,
            bot,
            change.issue(),
            poster.filter(|_| !comment_is_post),
            updated_at,
        )
        .await?;
    }
    if incoming.is_some()
        && let Some(thread) = thread_of(&mut tx, change.issue()).await?
    {
        database::lock(&mut tx, thread.id).await?;
    }
    if matches!(change, Change::Issue { closed: true, .. })
        && !open_since
        && merged.is_none()
        && let Some(thread) = thread_of(&mut tx, change.issue()).await?
        && !matches!(thread.state, ThreadState::Done | ThreadState::Cancelled)
        && thread.stage != agents::PLANNER
    {
        Thread::filter_by_id(thread.id)
            .update()
            .state(ThreadState::Cancelled)
            .error(Some(format!(
                "Cancelled because #{} was closed.",
                change.issue().number
            )))
            .retry_at(None)
            .retries(0)
            .kept(None)
            .updated_at(Timestamp::now())
            .exec(&mut tx)
            .await?;
    }
    if let Change::Comment {
        issue,
        comment,
        created,
        deleted,
    } = &change
    {
        if *deleted {
            Comment::filter_by_id(comment.id.clone())
                .delete()
                .exec(&mut tx)
                .await?;
        } else {
            store_comment(
                &mut tx,
                bot,
                issue,
                comment,
                poster.filter(|_| comment_is_post),
                matches!(source, Source::Sync { first: true, .. }),
                created.is_some(),
            )
            .await?;
        }
    }
    let mut read = false;
    let post = match change.target() {
        Target::Issue(_) => format!("post:{}", change.issue().id()),
        Target::Comment(id) => format!("post:{id}"),
    };
    if let Some(incoming) = incoming.filter(|incoming| incoming.writer && !closed_since)
        && record_once(&mut tx, &post, "post").await?
    {
        let issue_id = change.issue().id();
        let thread = thread_of(&mut tx, change.issue()).await?;
        let now = Timestamp::now();
        read = match thread {
            None if incoming.mention => {
                Thread::create()
                    .issue_id(issue_id)
                    .repo(change.issue().repo.full_name())
                    .state(ThreadState::Queued)
                    .stage(agents::INTERVIEWER)
                    .attempts(0)
                    .part(0)
                    .retries(0)
                    .token(agents::token())
                    .created_at(now)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                true
            }
            Some(thread) => {
                if let Some(stage) = agents::woken(thread.state, &thread.stage, incoming.mention) {
                    Thread::filter_by_id(thread.id)
                        .update()
                        .state(ThreadState::Queued)
                        .stage(stage)
                        .error(None)
                        .updated_at(now)
                        .exec(&mut tx)
                        .await?;
                    true
                } else {
                    let survives_planning = thread.stage != agents::PLANNER
                        || (incoming.mention && thread.issue_id == issue_id);
                    survives_planning
                        && matches!(thread.state, ThreadState::Queued | ThreadState::Running)
                }
            }
            None => false,
        };
    }
    if let Some(merged) = merged {
        let repo = merged.repo.full_name();
        let thread = Thread::filter_by_branch(Some(merged.branch))
            .exec(&mut tx)
            .await?
            .into_iter()
            .find(|thread| thread.repo == repo);
        queue_rebases(&mut tx, &repo, thread.as_ref().map(|thread| thread.id)).await?;
        if let Some(thread) = thread.filter(|thread| {
            thread.stage != agents::PLANNER
                && !matches!(thread.state, ThreadState::Done | ThreadState::Cancelled)
        }) {
            let on_their_pull = thread.issue_id == format!("{repo}#{}", merged.number);
            let update = Thread::filter_by_id(thread.id)
                .update()
                .retry_at(None)
                .retries(0)
                .kept(None)
                .updated_at(Timestamp::now());
            if on_their_pull {
                update.state(ThreadState::Done).exec(&mut tx).await?;
            } else {
                update
                    .state(ThreadState::Queued)
                    .stage(agents::PLANNER)
                    .exec(&mut tx)
                    .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(Receipt::Stored { read })
}
