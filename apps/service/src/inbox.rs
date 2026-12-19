use codehost::{Change, CommentSnapshot, ThreadSnapshot};
use database::{Comment, Db, Event, Thread, ThreadKind};
use jiff::Timestamp;
use toasty::Executor;

pub enum Receipt {
    Stored,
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

pub async fn receive(
    db: &Db,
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
    match &change {
        Some(Change::Thread(thread)) => store_thread(&mut tx, thread).await?,
        Some(Change::Comment { thread, comment }) => {
            store_thread(&mut tx, thread).await?;
            store_comment(&mut tx, thread, comment).await?;
        }
        None => {}
    }
    tx.commit().await?;
    Ok(Receipt::Stored)
}
