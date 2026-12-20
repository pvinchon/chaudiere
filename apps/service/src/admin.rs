use database::{Issue, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        error::{not_found, see_other},
        path_param_segment, route,
    },
};

use crate::agents::{self, Agents};

pub fn actions(state: ThreadState) -> Vec<&'static str> {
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
    ) {
        actions.push("retry");
    }
    if state == ThreadState::BlockedByScreener {
        actions.push("unblock");
    }
    if !matches!(state, ThreadState::Done | ThreadState::Cancelled) {
        actions.push("kill");
    }
    actions
}

#[route(POST "/threads/{id}/{action}")]
async fn act(cx: &Cx) -> Result<()> {
    let id: i64 = path_param_segment(cx, "id")
        .parse()
        .map_err(|_| not_found())?;
    let action = path_param_segment(cx, "action");
    let agents = context::<Agents>(cx);
    let mut db = agents.db.clone();
    let thread = Thread::get_by_id(&mut db, id).await?;
    if !actions(thread.state).contains(&action) {
        return Err(see_other("/issues").into());
    }
    let (state, comment) = match action {
        "pause" => (
            ThreadState::Paused,
            "An admin paused this. It carries on when an admin retries it.",
        ),
        "kill" => (
            ThreadState::Cancelled,
            "An admin stopped this. Mention me to start again.",
        ),
        "retry" => (
            ThreadState::Queued,
            "An admin restarted this, so I am carrying on.",
        ),
        _ => {
            agents::mark_screened(&agents.db, &thread.issue_id, None)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
            (
                ThreadState::Queued,
                "An admin reviewed this issue and cleared it, so I am carrying on.",
            )
        }
    };
    let update = Thread::filter_by_id(id)
        .update()
        .state(state)
        .updated_at(Timestamp::now());
    if action == "retry" {
        update.error(None).attempts(0).exec(&mut db).await?;
    } else {
        update.exec(&mut db).await?;
    }
    database::record(
        &mut db,
        thread.id,
        "admin",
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
    Err(see_other("/issues").into())
}
