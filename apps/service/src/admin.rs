use database::{Task, TaskState, Thread};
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

pub fn actions(state: TaskState) -> Vec<&'static str> {
    let mut actions = Vec::new();
    if matches!(
        state,
        TaskState::Queued | TaskState::Running | TaskState::WaitingOnUser
    ) {
        actions.push("pause");
    }
    if matches!(
        state,
        TaskState::Paused
            | TaskState::Crashed
            | TaskState::Blocked
            | TaskState::OutOfTokens
            | TaskState::Cancelled
    ) {
        actions.push("retry");
    }
    if state == TaskState::BlockedByScreener {
        actions.push("unblock");
    }
    if !matches!(state, TaskState::Done | TaskState::Cancelled) {
        actions.push("kill");
    }
    actions
}

#[route(POST "/tasks/{id}/{action}")]
async fn act(cx: &Cx) -> Result<()> {
    let id: i64 = path_param_segment(cx, "id")
        .parse()
        .map_err(|_| not_found())?;
    let action = path_param_segment(cx, "action");
    let agents = context::<Agents>(cx);
    let mut db = agents.db.clone();
    let task = Task::get_by_id(&mut db, id).await?;
    if !actions(task.state).contains(&action) {
        return Err(see_other("/threads").into());
    }
    let (state, comment) = match action {
        "pause" => (
            TaskState::Paused,
            "An admin paused this. It carries on when an admin retries it.",
        ),
        "kill" => (
            TaskState::Cancelled,
            "An admin stopped this. Mention me to start again.",
        ),
        "retry" => (
            TaskState::Queued,
            "An admin restarted this, so I am carrying on.",
        ),
        _ => {
            agents::mark_screened(&agents.db, &task.thread_id, None)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
            (
                TaskState::Queued,
                "An admin reviewed this thread and cleared it, so I am carrying on.",
            )
        }
    };
    let update = Task::filter_by_id(id)
        .update()
        .state(state)
        .updated_at(Timestamp::now());
    if action == "retry" {
        update.error(None).attempts(0).exec(&mut db).await?;
    } else {
        update.exec(&mut db).await?;
    }
    let thread = Thread::get_by_id(&mut db, &task.thread_id).await?;
    agents
        .reply(&thread, comment)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    agents.kick(id).await;
    Err(see_other("/threads").into())
}
