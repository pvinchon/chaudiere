mod comment;
mod event;
mod session;
mod step;
mod task;
mod thread;

pub use comment::Comment;
pub use event::Event;
pub use session::Session;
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
