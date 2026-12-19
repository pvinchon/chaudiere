use crate::Repo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadKind {
    Issue,
    PullRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSnapshot {
    pub repo: Repo,
    pub number: u64,
    pub kind: ThreadKind,
    pub title: String,
    pub open: bool,
    pub author: String,
    pub url: String,
}

impl ThreadSnapshot {
    pub fn id(&self) -> String {
        format!("{}#{}", self.repo.full_name(), self.number)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentSnapshot {
    pub id: String,
    pub author: String,
    pub body: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Thread(ThreadSnapshot),
    Comment {
        thread: ThreadSnapshot,
        comment: CommentSnapshot,
    },
}
