use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Task {
    #[key]
    #[auto]
    pub id: i64,

    #[unique]
    pub thread_id: String,

    pub state: TaskState,

    pub stage: String,

    #[index]
    pub token: String,

    pub error: Option<String>,

    #[index]
    pub branch: Option<String>,

    #[index]
    pub pull: Option<i64>,

    pub attempts: i64,

    pub feedback: Option<String>,

    pub plan: Option<String>,

    pub part: i64,

    #[index]
    pub lease_owner: Option<String>,

    pub lease_until: Option<Timestamp>,

    pub created_at: Timestamp,

    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, toasty::Embed)]
pub enum TaskState {
    Queued,
    Running,
    Done,
    Crashed,
    WaitingOnUser,
    Blocked,
    BlockedByScreener,
    Paused,
    OutOfTokens,
    Cancelled,
}

impl TaskState {
    pub fn name(self) -> &'static str {
        match self {
            TaskState::Queued => "queued",
            TaskState::Running => "running",
            TaskState::WaitingOnUser => "waiting_on_user",
            TaskState::Blocked => "blocked",
            TaskState::BlockedByScreener => "blocked_by_screener",
            TaskState::Paused => "paused",
            TaskState::Crashed => "crashed",
            TaskState::OutOfTokens => "out_of_tokens",
            TaskState::Cancelled => "cancelled",
            TaskState::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskState::Queued => "Queued",
            TaskState::Running => "Running",
            TaskState::WaitingOnUser => "Waiting on user",
            TaskState::Blocked => "Blocked",
            TaskState::BlockedByScreener => "Blocked by screener",
            TaskState::Paused => "Paused",
            TaskState::Crashed => "Crashed",
            TaskState::OutOfTokens => "Out of tokens",
            TaskState::Cancelled => "Cancelled",
            TaskState::Done => "Done",
        }
    }
}
