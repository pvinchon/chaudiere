use database::{Issue, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        error::{not_found, see_other},
        parse_query_params, path_param_segment, route,
    },
};

use crate::{
    agents::{Agents, INTERVIEWER, MERGE},
    sign_in::Session,
};

fn waits_to_retry(thread: &Thread) -> bool {
    thread.state == ThreadState::Queued && thread.retry_at.is_some()
}

fn gave_up(thread: &Thread) -> bool {
    thread.state == ThreadState::WaitingOnUser
        && ![INTERVIEWER, MERGE].contains(&thread.stage.as_str())
}

pub fn actions(thread: &Thread) -> Vec<&'static str> {
    let state = thread.state;
    let mut actions = Vec::new();
    if matches!(
        state,
        ThreadState::Queued | ThreadState::Running | ThreadState::WaitingOnUser
    ) {
        actions.push("pause");
    }
    if matches!(
        state,
        ThreadState::Paused
            | ThreadState::Crashed
            | ThreadState::Blocked
            | ThreadState::OutOfTokens
            | ThreadState::Cancelled
    ) || waits_to_retry(thread)
        || gave_up(thread)
    {
        actions.push("retry");
    }
    if !matches!(state, ThreadState::Done | ThreadState::Cancelled) {
        actions.push("kill");
    }
    actions
}

#[derive(serde::Deserialize)]
struct Back {
    back: Option<String>,
}

#[route(POST "/threads/{id}/{action}")]
async fn act(cx: &Cx) -> Result<()> {
    let id: i64 = path_param_segment(cx, "id")
        .parse()
        .map_err(|_| not_found())?;
    let back = match parse_query_params::<Back>(cx)
        .ok()
        .and_then(|query| query.back)
    {
        Some(back) if back == "thread" => format!("/threads/{id}"),
        _ => "/issues".to_owned(),
    };
    let action = path_param_segment(cx, "action");
    let agents = context::<Agents>(cx);
    let mut db = agents.db.clone();
    let thread = Thread::get_by_id(&mut db, id).await?;
    if !actions(&thread).contains(&action) {
        return Err(see_other(&back).into());
    }
    let (state, comment) = match action {
        "pause" => (
            ThreadState::Paused,
            "Paused. I carry on once this is retried.",
        ),
        "kill" => (
            ThreadState::Cancelled,
            "Stopped. Mention me to start again.",
        ),
        _ => (ThreadState::Queued, "Restarted, so I am carrying on."),
    };
    let update = Thread::filter_by_id(id)
        .update()
        .retry_at(None)
        .retries(0)
        .updated_at(Timestamp::now());
    match action {
        "retry" if waits_to_retry(&thread) => update.error(None).exec(&mut db).await?,
        "retry" => {
            let update = update.state(state).error(None).attempts(0);
            update.exec(&mut db).await?
        }
        "kill" => update.state(state).kept(None).exec(&mut db).await?,
        _ => update.state(state).exec(&mut db).await?,
    };
    database::record(
        &mut db,
        thread.id,
        &context::<Session>(cx).login,
        &format!("{action} from the dashboard"),
        None,
    )
    .await?;
    let issue = Issue::get_by_id(&mut db, &thread.issue_id).await?;
    agents
        .reply(&issue, comment)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    agents.kick();
    Err(see_other(&back).into())
}
