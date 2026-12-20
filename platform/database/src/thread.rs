use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Thread {
    #[key]
    #[auto]
    pub id: i64,

    #[unique]
    pub issue_id: String,

    pub state: ThreadState,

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

    pub ci_sha: Option<String>,

    pub ci_passed: Option<bool>,

    pub summary: Option<String>,

    pub expired: Option<String>,

    #[index]
    pub lease_owner: Option<String>,

    pub lease_until: Option<Timestamp>,

    pub created_at: Timestamp,

    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, toasty::Embed)]
pub enum ThreadState {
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

impl ThreadState {
    pub fn name(self) -> &'static str {
        match self {
            ThreadState::Queued => "queued",
            ThreadState::Running => "running",
            ThreadState::WaitingOnUser => "waiting_on_user",
            ThreadState::Blocked => "blocked",
            ThreadState::BlockedByScreener => "blocked_by_screener",
            ThreadState::Paused => "paused",
            ThreadState::Crashed => "crashed",
            ThreadState::OutOfTokens => "out_of_tokens",
            ThreadState::Cancelled => "cancelled",
            ThreadState::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThreadState::Queued => "Queued",
            ThreadState::Running => "Running",
            ThreadState::WaitingOnUser => "Waiting on user",
            ThreadState::Blocked => "Blocked",
            ThreadState::BlockedByScreener => "Blocked by screener",
            ThreadState::Paused => "Paused",
            ThreadState::Crashed => "Crashed",
            ThreadState::OutOfTokens => "Out of tokens",
            ThreadState::Cancelled => "Cancelled",
            ThreadState::Done => "Done",
        }
    }
}
