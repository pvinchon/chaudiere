use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Thread {
    #[key]
    pub id: String,

    pub repo: String,

    pub number: i64,

    pub kind: ThreadKind,

    pub title: String,

    pub body: String,

    pub open: bool,

    pub author: String,

    pub url: String,

    pub screened: bool,

    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, toasty::Embed)]
pub enum ThreadKind {
    Issue,
    PullRequest,
}
