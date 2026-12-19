use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Task {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub thread_id: String,

    pub agent: String,

    pub state: TaskState,

    #[index]
    pub token: String,

    pub error: Option<String>,

    pub created_at: Timestamp,

    pub finished_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, toasty::Embed)]
pub enum TaskState {
    Queued,
    Running,
    Done,
    Crashed,
}
