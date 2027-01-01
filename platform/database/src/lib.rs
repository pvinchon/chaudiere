mod activity;
mod comment;
mod delivery;
mod instance;
mod issue;
mod labels;
mod repo;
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
pub use repo::Repo;
pub use run_event::RunEvent;
pub use session::Session;
pub use state_change::StateChange;
pub use status::Status;
pub use step::Step;
pub use thread::{Thread, ThreadState};
pub use toasty::Db;

use toasty::stmt::Value;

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

pub async fn lock(db: &mut impl toasty::Executor, thread: i64) -> toasty::Result<()> {
    toasty::sql::query("SELECT id FROM threads WHERE id = $1 FOR UPDATE")
        .bind(thread)
        .exec(db)
        .await?;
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
        "UPDATE threads SET state = 'running', lease_owner = $1, lease_until = $2, token = $3, updated_at = $4, \
         error = NULL, retry_at = NULL \
         WHERE id = $5 AND ((state = 'queued' AND (retry_at IS NULL OR retry_at <= $4)) OR (state = 'running' AND (lease_until IS NULL OR lease_until < $4)))",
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

pub async fn crash(
    db: &Db,
    thread: i64,
    owner: &str,
    state: ThreadState,
    error: &str,
) -> toasty::Result<bool> {
    let mut db = db.clone();
    let crashed = toasty::sql::statement(
        "UPDATE threads SET state = $1::text::thread_state, expired = NULL, error = $2, updated_at = $3, \
         retries = 0, kept = NULL \
         WHERE id = $4 AND state = 'running' AND lease_owner = $5",
    )
    .bind(state.name().to_owned())
    .bind(error.to_owned())
    .bind(jiff::Timestamp::now())
    .bind(thread)
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    Ok(crashed == 1)
}

pub async fn retry(
    db: &Db,
    thread: i64,
    owner: &str,
    at: jiff::Timestamp,
    error: &str,
    kept: &str,
) -> toasty::Result<bool> {
    let mut db = db.clone();
    let queued = toasty::sql::statement(
        "UPDATE threads SET state = 'queued', retries = retries + 1, retry_at = $1, error = $2, kept = $3, \
         expired = NULL, lease_owner = NULL, lease_until = NULL, updated_at = $4 \
         WHERE id = $5 AND state = 'running' AND lease_owner = $6",
    )
    .bind(at)
    .bind(error.to_owned())
    .bind(kept.to_owned())
    .bind(jiff::Timestamp::now())
    .bind(thread)
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    Ok(queued == 1)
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

pub struct Found {
    pub number: i64,
    pub excerpt: String,
}

pub async fn search(
    db: &Db,
    repo: &str,
    words: &str,
    state: &str,
    except: [String; 2],
) -> toasty::Result<Vec<Found>> {
    let mut db = db.clone();
    let [issue, pull] = except;
    let rows = toasty::sql::query(
        "WITH asked AS ( \
           SELECT replace(plainto_tsquery('english', $2)::text, ' & ', ' | ')::tsquery AS words \
         ), posts AS ( \
           SELECT i.number, i.updated_at, i.title, left(concat_ws(E'\n', \
             CASE WHEN i.writer IS NOT FALSE THEN i.body END, \
             (SELECT string_agg(c.body, E'\n' ORDER BY c.created_at) FROM comments c \
              WHERE c.issue_id = i.id AND c.writer IS NOT FALSE \
              AND NOT EXISTS (SELECT 1 FROM statuses s WHERE s.comment_id = c.id))), 200000) AS body \
           FROM issues i \
           WHERE i.repo = $1 AND i.id <> $4 AND i.id <> $5 AND ($3 = '' OR $3 = \
             CASE WHEN i.open THEN 'open' WHEN i.merged THEN 'merged' ELSE 'closed' END) \
         ), indexed AS ( \
           SELECT *, setweight(to_tsvector('english', title), 'A') || to_tsvector('english', body) AS index \
           FROM posts \
         ), best AS ( \
           SELECT number, updated_at, body, words, ts_rank(index, words, 1) AS rank FROM indexed, asked \
           WHERE numnode(words) = 0 OR index @@ words \
           ORDER BY rank DESC, updated_at DESC LIMIT 10 \
         ) \
         SELECT number, ts_headline('english', body, words, \
           'StartSel=\"\", StopSel=\"\", MaxFragments=2, MaxWords=40, MinWords=15') \
         FROM best ORDER BY rank DESC, updated_at DESC",
    )
    .bind(repo.to_owned())
    .bind(words.to_owned())
    .bind(state.to_owned())
    .bind(issue)
    .bind(pull)
    .exec(&mut db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let Value::Record(row) = row else {
                return None;
            };
            let mut fields = row.fields.into_iter();
            match (fields.next()?, fields.next()?) {
                (Value::I64(number), Value::String(excerpt)) => Some(Found { number, excerpt }),
                _ => None,
            }
        })
        .collect())
}

pub async fn settle_writer(
    db: &Db,
    kind: IssueKind,
    repo: &str,
    author: &str,
    writer: bool,
) -> toasty::Result<()> {
    let mut db = db.clone();
    for update in [
        "UPDATE issues SET writer = $1 WHERE repo = $2 AND author = $3 AND writer IS NULL \
         AND (kind::text = 'pull_request') = $4",
        "UPDATE comments SET writer = $1 WHERE author = $3 AND writer IS NULL \
         AND issue_id IN (SELECT id FROM issues WHERE repo = $2 AND (kind::text = 'pull_request') = $4)",
    ] {
        toasty::sql::statement(update)
            .bind(writer)
            .bind(repo.to_owned())
            .bind(author.to_owned())
            .bind(kind == IssueKind::PullRequest)
            .exec(&mut db)
            .await?;
    }
    Ok(())
}

pub async fn add_repo(db: &mut impl toasty::Executor, name: &str) -> toasty::Result<()> {
    Repo::upsert_by_name(name.to_owned())
        .catch_up(false)
        .resync(false)
        .or_ignore()
        .exec(db)
        .await?;
    Ok(())
}

pub async fn lease_sync(
    db: &Db,
    repo: &str,
    owner: &str,
    until: jiff::Timestamp,
) -> toasty::Result<bool> {
    let mut db = db.clone();
    let leased = toasty::sql::statement(
        "UPDATE repos SET lease_owner = $1, lease_until = $2 \
         WHERE name = $3 AND (lease_owner = $1 OR lease_until IS NULL OR lease_until < $4)",
    )
    .bind(owner.to_owned())
    .bind(until)
    .bind(repo.to_owned())
    .bind(jiff::Timestamp::now())
    .exec(&mut db)
    .await?;
    Ok(leased == 1)
}

pub async fn synced(
    db: &Db,
    repo: &str,
    owner: &str,
    from: jiff::Timestamp,
    full: bool,
) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE repos SET synced_from = $1, synced_at = $2, error = NULL, catch_up = FALSE, \
         resync = resync AND NOT $3, lease_owner = NULL, lease_until = NULL \
         WHERE name = $4 AND lease_owner = $5",
    )
    .bind(from)
    .bind(jiff::Timestamp::now())
    .bind(full)
    .bind(repo.to_owned())
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    Ok(())
}

pub async fn sync_failed(
    db: &Db,
    repo: &str,
    owner: &str,
    error: &str,
    retry_at: jiff::Timestamp,
) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE repos SET error = $1, lease_owner = NULL, lease_until = $2 \
         WHERE name = $3 AND lease_owner = $4",
    )
    .bind(error.to_owned())
    .bind(retry_at)
    .bind(repo.to_owned())
    .bind(owner.to_owned())
    .exec(&mut db)
    .await?;
    Ok(())
}

pub async fn request_sync(db: &Db, repo: &str) -> toasty::Result<()> {
    let mut db = db.clone();
    toasty::sql::statement(
        "UPDATE repos SET resync = TRUE, \
         lease_until = CASE WHEN lease_owner IS NULL THEN NULL ELSE lease_until END \
         WHERE name = $1",
    )
    .bind(repo.to_owned())
    .exec(&mut db)
    .await?;
    Ok(())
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
    toasty::sql::statement(
        "UPDATE repos SET lease_owner = NULL, lease_until = NULL WHERE lease_owner = $1",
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
