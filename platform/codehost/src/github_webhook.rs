use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

use crate::{Change, CommentSnapshot, Repo, ThreadKind, ThreadSnapshot};

pub fn signature_is_valid(secret: &str, body: &[u8], header: &str) -> bool {
    let Some(hex_digest) = header.strip_prefix("sha256=") else {
        return false;
    };
    let Ok(digest) = hex::decode(hex_digest) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(body);
    mac.verify_slice(&digest).is_ok()
}

pub fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct Repository {
    name: String,
    owner: Owner,
}

#[derive(Deserialize)]
struct Issue {
    number: u64,
    title: String,
    state: String,
    user: User,
    html_url: String,
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Comment {
    id: u64,
    user: User,
    body: String,
    html_url: String,
}

#[derive(Deserialize)]
struct Payload {
    action: Option<String>,
    repository: Option<Repository>,
    issue: Option<Issue>,
    pull_request: Option<Issue>,
    comment: Option<Comment>,
}

fn thread(repository: Repository, issue: Issue, kind: ThreadKind) -> ThreadSnapshot {
    ThreadSnapshot {
        repo: Repo {
            owner: repository.owner.login,
            name: repository.name,
        },
        number: issue.number,
        kind,
        title: issue.title,
        open: issue.state == "open",
        author: issue.user.login,
        url: issue.html_url,
    }
}

fn comment(comment: Comment) -> CommentSnapshot {
    CommentSnapshot {
        id: format!("github:{}", comment.id),
        author: comment.user.login,
        body: comment.body,
        url: comment.html_url,
    }
}

pub fn parse(event: &str, body: &[u8]) -> anyhow::Result<Option<Change>> {
    let payload: Payload = serde_json::from_slice(body)?;
    let Some(repository) = payload.repository else {
        return Ok(None);
    };
    let action = payload.action.unwrap_or_default();
    let change = match (event, payload.issue, payload.pull_request, payload.comment) {
        ("issues", Some(issue), _, _) => {
            let kind = if issue.pull_request.is_some() {
                ThreadKind::PullRequest
            } else {
                ThreadKind::Issue
            };
            Some(Change::Thread(thread(repository, issue, kind)))
        }
        ("pull_request", _, Some(pull), _) => Some(Change::Thread(thread(
            repository,
            pull,
            ThreadKind::PullRequest,
        ))),
        ("issue_comment", Some(issue), _, Some(body)) if action != "deleted" => {
            let kind = if issue.pull_request.is_some() {
                ThreadKind::PullRequest
            } else {
                ThreadKind::Issue
            };
            Some(Change::Comment {
                thread: thread(repository, issue, kind),
                comment: comment(body),
            })
        }
        ("pull_request_review_comment", _, Some(pull), Some(body)) if action != "deleted" => {
            Some(Change::Comment {
                thread: thread(repository, pull, ThreadKind::PullRequest),
                comment: comment(body),
            })
        }
        _ => None,
    };
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPOSITORY: &str = r#""repository": {"name": "app", "owner": {"login": "acme"}}"#;

    fn issue(extra: &str) -> String {
        format!(
            r#"{{"number": 7, "title": "Fix it", "state": "open", "user": {{"login": "ann"}}, "html_url": "https://github.com/acme/app/issues/7"{extra}}}"#
        )
    }

    #[test]
    fn a_signature_made_with_the_secret_is_valid() {
        let body = b"{}";
        assert!(signature_is_valid("s3cret", body, &sign("s3cret", body)));
    }

    #[test]
    fn a_wrong_or_missing_signature_is_invalid() {
        let body = b"{}";
        assert!(!signature_is_valid("s3cret", body, &sign("other", body)));
        assert!(!signature_is_valid("s3cret", body, ""));
        assert!(!signature_is_valid("s3cret", body, "sha256=zz"));
        assert!(!signature_is_valid("s3cret", b"{ }", &sign("s3cret", body)));
    }

    #[test]
    fn an_opened_issue_becomes_a_thread() {
        let body = format!(
            r#"{{"action": "opened", "issue": {}, {REPOSITORY}}}"#,
            issue("")
        );
        let Some(Change::Thread(thread)) = parse("issues", body.as_bytes()).unwrap() else {
            panic!("expected a thread");
        };
        assert_eq!(thread.id(), "acme/app#7");
        assert_eq!(thread.kind, ThreadKind::Issue);
        assert!(thread.open);
        assert_eq!(thread.author, "ann");
    }

    #[test]
    fn a_comment_on_a_pull_request_belongs_to_a_pull_request_thread() {
        let body = format!(
            r#"{{"action": "created", "issue": {}, "comment": {{"id": 99, "user": {{"login": "bob"}}, "body": "Looks good", "html_url": "u"}}, {REPOSITORY}}}"#,
            issue(r#", "pull_request": {}"#)
        );
        let Some(Change::Comment { thread, comment }) =
            parse("issue_comment", body.as_bytes()).unwrap()
        else {
            panic!("expected a comment");
        };
        assert_eq!(thread.kind, ThreadKind::PullRequest);
        assert_eq!(comment.id, "github:99");
        assert_eq!(comment.body, "Looks good");
    }

    #[test]
    fn events_without_threads_are_ignored() {
        let body = format!(r#"{{"zen": "Keep it simple", {REPOSITORY}}}"#);
        assert_eq!(parse("ping", body.as_bytes()).unwrap(), None);
        assert_eq!(parse("ping", br#"{"zen": "x"}"#).unwrap(), None);
    }

    #[test]
    fn deleted_comments_are_ignored() {
        let body = format!(
            r#"{{"action": "deleted", "issue": {}, "comment": {{"id": 1, "user": {{"login": "bob"}}, "body": "x", "html_url": "u"}}, {REPOSITORY}}}"#,
            issue("")
        );
        assert_eq!(parse("issue_comment", body.as_bytes()).unwrap(), None);
    }
}
