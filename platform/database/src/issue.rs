use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Issue {
    #[key]
    pub id: String,

    pub repo: String,

    pub number: i64,

    pub kind: IssueKind,

    pub title: String,

    pub body: String,

    pub open: bool,

    pub merged: bool,

    pub author: String,

    pub url: String,

    pub writer: Option<bool>,

    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, toasty::Embed)]
pub enum IssueKind {
    Issue,
    PullRequest,
}
