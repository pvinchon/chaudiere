use jiff::Timestamp;

use crate::ThreadState;

#[derive(Debug, toasty::Model)]
#[table = "state_changes"]
pub struct StateChange {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub thread_id: i64,

    pub state: ThreadState,

    pub at: Timestamp,
}
