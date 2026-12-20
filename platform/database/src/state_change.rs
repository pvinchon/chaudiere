use jiff::Timestamp;

use crate::TaskState;

#[derive(Debug, toasty::Model)]
#[table = "state_changes"]
pub struct StateChange {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub task_id: i64,

    pub state: TaskState,

    pub at: Timestamp,
}
