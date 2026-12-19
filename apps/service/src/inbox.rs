use codehost::{Change, CommentSnapshot, ThreadSnapshot, mentions};
use database::{Comment, Db, Event, Task, TaskState, Thread, ThreadKind};

use crate::agents;
use jiff::Timestamp;
use toasty::Executor;

pub enum Receipt {
    Stored { task: Option<i64> },
    Duplicate,
}

fn kind(kind: codehost::ThreadKind) -> ThreadKind {
    match kind {
        codehost::ThreadKind::Issue => ThreadKind::Issue,
        codehost::ThreadKind::PullRequest => ThreadKind::PullRequest,
    }
}

async fn store_thread(db: &mut impl Executor, thread: &ThreadSnapshot) -> toasty::Result<()> {
    Thread::upsert_by_id(thread.id())
        .repo(thread.repo.full_name())
        .number(thread.number as i64)
        .kind(kind(thread.kind))
        .title(thread.title.clone())
        .body(thread.body.clone())
        .open(thread.open)
        .author(thread.author.clone())
        .url(thread.url.clone())
        .updated_at(Timestamp::now())
        .exec(db)
        .await?;
    Ok(())
}

async fn store_comment(
    db: &mut impl Executor,
    thread: &ThreadSnapshot,
    comment: &CommentSnapshot,
) -> toasty::Result<()> {
    Comment::upsert_by_id(comment.id.clone())
        .thread_id(thread.id())
        .author(comment.author.clone())
        .body(comment.body.clone())
        .url(comment.url.clone())
        .created_at(Timestamp::now())
        .exec(db)
        .await?;
    Ok(())
}

fn wants_work(change: &Change, bot: &str) -> bool {
    change.new_post().is_some_and(|post| {
        post.can_write && post.author != format!("{bot}[bot]") && mentions(&post.body, bot)
    })
}

pub async fn receive(
    db: &Db,
    bot: &str,
    delivery_id: &str,
    event: &str,
    change: Option<Change>,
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
        return Ok(Receipt::Stored { task: None });
    };
    store_thread(&mut tx, change.thread()).await?;
    if let Change::Comment {
        thread, comment, ..
    } = &change
    {
        store_comment(&mut tx, thread, comment).await?;
    }
    let mut task = None;
    if wants_work(&change, bot) {
        let created = Task::create()
            .thread_id(change.thread().id())
            .agent(agents::RESPONDER)
            .state(TaskState::Queued)
            .token(agents::token())
            .created_at(Timestamp::now())
            .exec(&mut tx)
            .await?;
        task = Some(created.id);
    }
    tx.commit().await?;
    Ok(Receipt::Stored { task })
}
