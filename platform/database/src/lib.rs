mod comment;
mod event;
mod instance;
mod session;
mod state_change;
mod step;
mod task;
mod thread;

pub use comment::Comment;
pub use event::Event;
pub use instance::Instance;
pub use session::Session;
pub use state_change::StateChange;
pub use step::Step;
pub use task::{Task, TaskState};
pub use thread::{Thread, ThreadKind};
pub use toasty::Db;

pub async fn connect(url: &str) -> toasty::Result<Db> {
    Db::builder()
        .models(toasty::models!(crate::*))
        .connect(url)
        .await
}

pub async fn ping(db: &Db) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::query("SELECT 1").exec(&mut db).await?;
    Ok(())
}

pub async fn claim(
    db: &Db,
    task: i64,
    owner: &str,
    until: jiff::Timestamp,
    token: &str,
) -> toasty::Result<bool> {
    let mut db = db.clone();
    let now = jiff::Timestamp::now();
    let claimed = toasty::sql::statement(
        "UPDATE tasks SET state = 'running', lease_owner = $1, lease_until = $2, token = $3, updated_at = $4 \
         WHERE id = $5 AND (state = 'queued' OR (state = 'running' AND (lease_until IS NULL OR lease_until < $4)))",
    )
    .bind(owner.to_owned())
    .bind(until)
    .bind(token.to_owned())
    .bind(now)
    .bind(task)
    .exec(&mut db)
    .await?;
    Ok(claimed == 1)
}

pub async fn renew(db: &Db, owner: &str, until: jiff::Timestamp) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE tasks SET lease_until = $1 WHERE lease_owner = $2 AND state = 'running'",
    )
    .bind(until)
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    Ok(())
}

pub async fn release(db: &Db, owner: &str) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE tasks SET state = 'queued', lease_owner = NULL, lease_until = NULL \
         WHERE lease_owner = $1 AND state = 'running'",
    )
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    toasty::sql::statement("DELETE FROM instances WHERE id = $1")
        .bind(owner.to_owned())
        .exec(&mut db)
        .await?;
    Ok(())
}
