use codehost::{Change, CiResult, CommentSnapshot, IssueSnapshot, Merged, mentions};
use database::{Comment, Db, Delivery, Issue, IssueKind, Labels, Thread, ThreadState};
use jiff::Timestamp;
use toasty::Executor;

use crate::agents::{self, Agents};

pub enum Receipt {
    Stored { read: bool },
    Duplicate,
}

pub struct Incoming {
    pub mention: bool,
    pub writer: bool,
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
        .author(issue.author.clone())
        .url(issue.url.clone())
        .writer(writer)
        .updated_at(Timestamp::now())
        .exec(db)
        .await?;
    if let Some(labels) = &issue.labels {
        Labels::upsert_by_issue_id(issue.id())
            .names(labels.join("\n"))
            .exec(db)
            .await?;
    }
    Ok(())
}

async fn store_comment(
    db: &mut impl Executor,
    bot: &str,
    issue: &IssueSnapshot,
    comment: &CommentSnapshot,
    writer: Option<bool>,
) -> toasty::Result<()> {
    let known = Comment::filter_by_id(comment.id.clone())
        .first()
        .exec(db)
        .await?;
    let created_at = known
        .as_ref()
        .map_or_else(Timestamp::now, |known| known.created_at);
    let writer = (comment.author == bot)
        .then_some(true)
        .or(writer)
        .or(known.and_then(|known| known.writer));
    Comment::upsert_by_id(comment.id.clone())
        .issue_id(issue.id())
        .author(comment.author.clone())
        .body(comment.body.clone())
        .url(comment.url.clone())
        .writer(writer)
        .created_at(created_at)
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
            .code_host
            .can_write(&change.issue().repo, &post.author)
            .await?;
    Ok(Some(Incoming { mention, writer }))
}

async fn queue_rebases(
    db: &mut impl Executor,
    prefix: &str,
    except: Option<i64>,
) -> toasty::Result<()> {
    for thread in Thread::all().exec(db).await? {
        if thread.issue_id.starts_with(prefix)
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
    let prefix = format!("{}#", issue.repo.full_name());
    Ok(Thread::filter_by_pull(Some(issue.number as i64))
        .exec(db)
        .await?
        .into_iter()
        .find(|thread| thread.issue_id.starts_with(&prefix)))
}

pub async fn receive_ci(db: &Db, delivery_id: &str, ci: CiResult) -> toasty::Result<Receipt> {
    let mut db = db.clone();
    let mut tx = db.transaction().await?;
    let recorded = Delivery::upsert_by_delivery_id(delivery_id.to_owned())
        .kind("check_suite".to_owned())
        .received_at(Timestamp::now())
        .or_ignore()
        .exec(&mut tx)
        .await?;
    if recorded.is_none() {
        tx.rollback().await?;
        return Ok(Receipt::Duplicate);
    }
    let prefix = format!("{}#", ci.repo.full_name());
    let thread = Thread::filter_by_branch(Some(ci.branch.clone()))
        .exec(&mut tx)
        .await?
        .into_iter()
        .find(|thread| thread.issue_id.starts_with(&prefix));
    if thread.is_none() {
        queue_rebases(&mut tx, &prefix, None).await?;
    }
    if let Some(thread) = &thread {
        Thread::filter_by_id(thread.id)
            .update()
            .ci_sha(Some(ci.sha.clone()))
            .ci_passed(Some(ci.passed))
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

pub async fn receive(
    db: &Db,
    bot: &str,
    incoming: Option<Incoming>,
    delivery_id: &str,
    event: &str,
    change: Option<Change>,
    merged: Option<Merged>,
) -> toasty::Result<Receipt> {
    let mut db = db.clone();
    let mut tx = db.transaction().await?;
    let recorded = Delivery::upsert_by_delivery_id(delivery_id.to_owned())
        .kind(event.to_owned())
        .received_at(Timestamp::now())
        .or_ignore()
        .exec(&mut tx)
        .await?;
    if recorded.is_none() {
        tx.rollback().await?;
        return Ok(Receipt::Duplicate);
    }
    let Some(change) = change else {
        tx.commit().await?;
        return Ok(Receipt::Stored { read: false });
    };
    let was_open = Issue::filter_by_id(change.issue().id())
        .first()
        .exec(&mut tx)
        .await?
        .is_some_and(|issue| issue.open);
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
    store_issue(
        &mut tx,
        bot,
        change.issue(),
        poster.filter(|_| !comment_is_post),
    )
    .await?;
    if was_open
        && !change.issue().open
        && matches!(change, Change::Issue { .. })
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
            .updated_at(Timestamp::now())
            .exec(&mut tx)
            .await?;
    }
    if let Change::Comment {
        issue,
        comment,
        deleted,
        ..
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
            )
            .await?;
        }
    }
    let mut read = false;
    if let Some(incoming) = incoming.filter(|incoming| incoming.writer) {
        let issue_id = change.issue().id();
        let thread = thread_of(&mut tx, change.issue()).await?;
        let now = Timestamp::now();
        read = match thread {
            None if incoming.mention => {
                Thread::create()
                    .issue_id(issue_id)
                    .state(ThreadState::Queued)
                    .stage(agents::INTERVIEWER)
                    .attempts(0)
                    .part(0)
                    .token(agents::token())
                    .created_at(now)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                true
            }
            Some(thread) if thread.state == ThreadState::WaitingOnUser => {
                let mut update = Thread::filter_by_id(thread.id)
                    .update()
                    .state(ThreadState::Queued)
                    .updated_at(now);
                if thread.stage == agents::MERGE {
                    update = update.stage(agents::INTERVIEWER);
                }
                update.exec(&mut tx).await?;
                true
            }
            Some(thread)
                if incoming.mention
                    && matches!(thread.state, ThreadState::Done | ThreadState::Cancelled) =>
            {
                Thread::filter_by_id(thread.id)
                    .update()
                    .state(ThreadState::Queued)
                    .stage(agents::INTERVIEWER)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                true
            }
            Some(thread)
                if incoming.mention
                    && matches!(thread.state, ThreadState::Blocked | ThreadState::Crashed) =>
            {
                Thread::filter_by_id(thread.id)
                    .update()
                    .state(ThreadState::Queued)
                    .error(None)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                true
            }
            Some(thread) => matches!(thread.state, ThreadState::Queued | ThreadState::Running),
            None => false,
        };
    }
    if let Some(merged) = merged {
        let prefix = format!("{}#", merged.repo.full_name());
        let thread = Thread::filter_by_branch(Some(merged.branch))
            .exec(&mut tx)
            .await?
            .into_iter()
            .find(|thread| thread.issue_id.starts_with(&prefix));
        queue_rebases(&mut tx, &prefix, thread.as_ref().map(|thread| thread.id)).await?;
        if let Some(thread) = thread.filter(|thread| {
            thread.stage != agents::PLANNER
                && !matches!(thread.state, ThreadState::Done | ThreadState::Cancelled)
        }) {
            let on_their_pull = thread.issue_id == format!("{prefix}{}", merged.number);
            let update = Thread::filter_by_id(thread.id)
                .update()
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
