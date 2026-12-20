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
    pub body: String,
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
pub struct Post {
    pub author: String,
    pub body: String,
    pub can_write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiResult {
    pub repo: Repo,
    pub branch: String,
    pub passed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub repo: Repo,
    pub number: u64,
    pub branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Thread {
        thread: ThreadSnapshot,
        opened: Option<Post>,
    },
    Comment {
        thread: ThreadSnapshot,
        comment: CommentSnapshot,
        created: Option<Post>,
    },
}

impl Change {
    pub fn thread(&self) -> &ThreadSnapshot {
        match self {
            Change::Thread { thread, .. } | Change::Comment { thread, .. } => thread,
        }
    }

    pub fn new_post(&self) -> Option<&Post> {
        match self {
            Change::Thread { opened, .. } => opened.as_ref(),
            Change::Comment { created, .. } => created.as_ref(),
        }
    }
}

pub fn mentions(body: &str, login: &str) -> bool {
    let handle = format!("@{login}");
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || trimmed.starts_with('>') {
            continue;
        }
        let outside_code = line.split('`').step_by(2);
        for text in outside_code {
            for (at, _) in text.match_indices(&handle) {
                let before = text[..at].chars().next_back();
                let after = text[at + handle.len()..].chars().next();
                let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_' || c == '/';
                if !before.is_some_and(word) && !after.is_some_and(word) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::mentions;

    #[test]
    fn a_handle_in_plain_text_is_a_mention() {
        assert!(mentions("@bot please look", "bot"));
        assert!(mentions("Hey @bot, thanks.", "bot"));
        assert!(mentions("line one\n(@bot)", "bot"));
    }

    #[test]
    fn a_longer_handle_or_an_email_is_not_a_mention() {
        assert!(!mentions("@bot-two please", "bot"));
        assert!(!mentions("mail me at me@bot", "bot"));
        assert!(!mentions("see acme/@bot", "bot"));
        assert!(!mentions("no mention here", "bot"));
    }

    #[test]
    fn quotes_and_code_are_not_mentions() {
        assert!(!mentions("> @bot said this", "bot"));
        assert!(!mentions("run `@bot go`", "bot"));
        assert!(!mentions("```\n@bot\n```", "bot"));
        assert!(mentions("```\ncode\n```\n@bot after", "bot"));
    }
}
