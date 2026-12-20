mod activity;
mod comment;
mod delivery;
mod instance;
mod issue;
mod labels;
mod run_event;
mod session;
mod state_change;
mod status;
mod step;
mod thread;

pub use activity::Activity;
pub use comment::Comment;
pub use delivery::Delivery;
pub use instance::Instance;
pub use issue::{Issue, IssueKind};
pub use labels::Labels;
pub use run_event::RunEvent;
pub use session::Session;
pub use state_change::StateChange;
pub use status::Status;
pub use step::Step;
pub use thread::{Thread, ThreadState};
pub use toasty::Db;

pub async fn record(
    db: &mut impl toasty::Executor,
    thread: i64,
    who: &str,
    what: &str,
    detail: Option<String>,
) -> toasty::Result<()> {
    Activity::create()
        .thread_id(thread)
        .at(jiff::Timestamp::now())
        .who(who.to_owned())
        .what(what.to_owned())
        .detail(detail)
        .exec(db)
        .await?;
    Ok(())
}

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
    thread: i64,
    owner: &str,
    until: jiff::Timestamp,
    token: &str,
) -> toasty::Result<bool> {
    let mut db = db.clone();
    let now = jiff::Timestamp::now();
    let claimed = toasty::sql::statement(
        "UPDATE threads SET state = 'running', lease_owner = $1, lease_until = $2, token = $3, updated_at = $4 \
         WHERE id = $5 AND (state = 'queued' OR (state = 'running' AND (lease_until IS NULL OR lease_until < $4)))",
    )
    .bind(owner.to_owned())
    .bind(until)
    .bind(token.to_owned())
    .bind(now)
    .bind(thread)
    .exec(&mut db)
    .await?;
    Ok(claimed == 1)
}

pub async fn heartbeat(db: &Db, token: &str, until: jiff::Timestamp) -> toasty::Result<bool> {
    let mut db = db.clone();
    let renewed = toasty::sql::statement(
        "UPDATE threads SET lease_until = $1 WHERE token = $2 AND state = 'running' AND lease_until >= $3",
    )
    .bind(until)
    .bind(token.to_owned())
    .bind(jiff::Timestamp::now())
    .exec(&mut db)
    .await?;
    Ok(renewed == 1)
}

pub async fn release(db: &Db, owner: &str) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE threads SET state = 'queued', lease_owner = NULL, lease_until = NULL \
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
