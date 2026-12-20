use codehost::{Change, CiResult, CommentSnapshot, Merged, ThreadSnapshot, mentions};
use database::{Comment, Db, Event, Task, TaskState, Thread, ThreadKind};
use jiff::Timestamp;
use toasty::Executor;

use crate::agents::{self, Agents};

pub enum Receipt {
    Stored { kick: Vec<i64> },
    Duplicate,
}

pub struct Incoming {
    pub mention: bool,
    pub writer: bool,
}

fn kind(kind: codehost::ThreadKind) -> ThreadKind {
    match kind {
        codehost::ThreadKind::Issue => ThreadKind::Issue,
        codehost::ThreadKind::PullRequest => ThreadKind::PullRequest,
    }
}

async fn store_thread(
    db: &mut impl Executor,
    bot: &str,
    thread: &ThreadSnapshot,
) -> toasty::Result<()> {
    let known = Thread::filter_by_id(thread.id()).first().exec(db).await?;
    let screened = thread.author == bot
        || known.is_some_and(|known| known.screened && known.body == thread.body);
    Thread::upsert_by_id(thread.id())
        .repo(thread.repo.full_name())
        .number(thread.number as i64)
        .kind(kind(thread.kind))
        .title(thread.title.clone())
        .body(thread.body.clone())
        .open(thread.open)
        .author(thread.author.clone())
        .url(thread.url.clone())
        .screened(screened)
        .updated_at(Timestamp::now())
        .exec(db)
        .await?;
    Ok(())
}

async fn store_comment(
    db: &mut impl Executor,
    bot: &str,
    thread: &ThreadSnapshot,
    comment: &CommentSnapshot,
) -> toasty::Result<()> {
    let known = Comment::filter_by_id(comment.id.clone())
        .first()
        .exec(db)
        .await?;
    let created_at = known
        .as_ref()
        .map_or_else(Timestamp::now, |known| known.created_at);
    let screened = comment.author == bot
        || known.is_some_and(|known| known.screened && known.body == comment.body);
    Comment::upsert_by_id(comment.id.clone())
        .thread_id(thread.id())
        .author(comment.author.clone())
        .body(comment.body.clone())
        .url(comment.url.clone())
        .screened(screened)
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
    let has_task = task_of(&mut db, change.thread()).await?.is_some();
    if !mention && !has_task {
        return Ok(None);
    }
    let writer = post.can_write
        || agents
            .code_host
            .can_write(&change.thread().repo, &post.author)
            .await?;
    Ok(Some(Incoming { mention, writer }))
}

async fn queue_rebases(
    db: &mut impl Executor,
    prefix: &str,
    except: Option<i64>,
) -> toasty::Result<Vec<i64>> {
    let mut queued = Vec::new();
    for task in Task::all().exec(db).await? {
        if task.thread_id.starts_with(prefix)
            && Some(task.id) != except
            && task.state == TaskState::WaitingOnUser
            && task.stage == agents::MERGE
        {
            Task::filter_by_id(task.id)
                .update()
                .state(TaskState::Queued)
                .stage(agents::REBASER)
                .updated_at(Timestamp::now())
                .exec(db)
                .await?;
            queued.push(task.id);
        }
    }
    Ok(queued)
}

async fn task_of(db: &mut impl Executor, thread: &ThreadSnapshot) -> toasty::Result<Option<Task>> {
    if let Some(task) = Task::filter_by_thread_id(thread.id())
        .first()
        .exec(db)
        .await?
    {
        return Ok(Some(task));
    }
    if thread.kind != codehost::ThreadKind::PullRequest {
        return Ok(None);
    }
    let prefix = format!("{}#", thread.repo.full_name());
    Ok(Task::filter_by_pull(Some(thread.number as i64))
        .exec(db)
        .await?
        .into_iter()
        .find(|task| task.thread_id.starts_with(&prefix)))
}

pub async fn receive_ci(db: &Db, delivery_id: &str, ci: CiResult) -> toasty::Result<Receipt> {
    let mut db = db.clone();
    let mut tx = db.transaction().await?;
    let recorded = Event::upsert_by_delivery_id(delivery_id.to_owned())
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
    let task = Task::filter_by_branch(Some(ci.branch))
        .exec(&mut tx)
        .await?
        .into_iter()
        .find(|task| task.thread_id.starts_with(&prefix));
    let mut kick = Vec::new();
    if task.is_none() {
        kick = queue_rebases(&mut tx, &prefix, None).await?;
    }
    if let Some(task) =
        task.filter(|task| task.state == TaskState::WaitingOnUser && task.stage == agents::MERGE)
    {
        let update = Task::filter_by_id(task.id)
            .update()
            .updated_at(Timestamp::now());
        if ci.passed {
            update.attempts(0).exec(&mut tx).await?;
        } else {
            update
                .state(TaskState::Queued)
                .stage(agents::CI_FIXER)
                .exec(&mut tx)
                .await?;
            kick.push(task.id);
        }
    }
    tx.commit().await?;
    Ok(Receipt::Stored { kick })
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
    let recorded = Event::upsert_by_delivery_id(delivery_id.to_owned())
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
        return Ok(Receipt::Stored { kick: Vec::new() });
    };
    let was_open = Thread::filter_by_id(change.thread().id())
        .first()
        .exec(&mut tx)
        .await?
        .is_some_and(|thread| thread.open);
    store_thread(&mut tx, bot, change.thread()).await?;
    if was_open
        && !change.thread().open
        && merged.is_none()
        && let Some(task) = task_of(&mut tx, change.thread()).await?
        && !matches!(task.state, TaskState::Done | TaskState::Cancelled)
    {
        Task::filter_by_id(task.id)
            .update()
            .state(TaskState::Cancelled)
            .error(Some(format!(
                "Cancelled because #{} was closed.",
                change.thread().number
            )))
            .updated_at(Timestamp::now())
            .exec(&mut tx)
            .await?;
    }
    if let Change::Comment {
        thread, comment, ..
    } = &change
    {
        store_comment(&mut tx, bot, thread, comment).await?;
    }
    let mut kick = None;
    if let Some(incoming) = incoming.filter(|incoming| incoming.writer) {
        let thread_id = change.thread().id();
        let task = task_of(&mut tx, change.thread()).await?;
        let now = Timestamp::now();
        match task {
            None if incoming.mention => {
                let created = Task::create()
                    .thread_id(thread_id)
                    .state(TaskState::Queued)
                    .stage(agents::INTERVIEWER)
                    .attempts(0)
                    .part(0)
                    .token(agents::token())
                    .created_at(now)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                kick = Some(created.id);
            }
            Some(task)
                if incoming.mention
                    && task.state == TaskState::WaitingOnUser
                    && task.stage == agents::MERGE =>
            {
                Task::filter_by_id(task.id)
                    .update()
                    .state(TaskState::Queued)
                    .stage(agents::INTERVIEWER)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                kick = Some(task.id);
            }
            Some(task) if task.state == TaskState::WaitingOnUser && task.stage != agents::MERGE => {
                Task::filter_by_id(task.id)
                    .update()
                    .state(TaskState::Queued)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                kick = Some(task.id);
            }
            Some(task)
                if incoming.mention
                    && matches!(task.state, TaskState::Done | TaskState::Cancelled) =>
            {
                Task::filter_by_id(task.id)
                    .update()
                    .state(TaskState::Queued)
                    .stage(agents::INTERVIEWER)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                kick = Some(task.id);
            }
            Some(task)
                if incoming.mention
                    && matches!(task.state, TaskState::Blocked | TaskState::Crashed) =>
            {
                Task::filter_by_id(task.id)
                    .update()
                    .state(TaskState::Queued)
                    .error(None)
                    .updated_at(now)
                    .exec(&mut tx)
                    .await?;
                kick = Some(task.id);
            }
            _ => {}
        }
    }
    let mut kick: Vec<i64> = kick.into_iter().collect();
    if let Some(merged) = merged {
        let prefix = format!("{}#", merged.repo.full_name());
        let task = Task::filter_by_branch(Some(merged.branch))
            .exec(&mut tx)
            .await?
            .into_iter()
            .find(|task| task.thread_id.starts_with(&prefix));
        kick.extend(queue_rebases(&mut tx, &prefix, task.as_ref().map(|task| task.id)).await?);
        if let Some(task) = task {
            let on_their_pull = task.thread_id == format!("{prefix}{}", merged.number);
            let update = Task::filter_by_id(task.id)
                .update()
                .updated_at(Timestamp::now());
            if on_their_pull {
                update.state(TaskState::Done).exec(&mut tx).await?;
            } else {
                update
                    .state(TaskState::Queued)
                    .stage(agents::PLANNER)
                    .exec(&mut tx)
                    .await?;
                kick.push(task.id);
            }
        }
    }
    tx.commit().await?;
    Ok(Receipt::Stored { kick })
}
