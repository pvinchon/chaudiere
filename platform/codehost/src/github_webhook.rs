use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

use crate::{Change, CiResult, CommentSnapshot, IssueKind, IssueSnapshot, Merged, Post, Repo};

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
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Issue {
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    user: User,
    html_url: String,
    author_association: Option<String>,
    pull_request: Option<serde_json::Value>,
    labels: Option<Vec<Label>>,
}

#[derive(Deserialize)]
struct Comment {
    id: u64,
    user: User,
    body: String,
    html_url: String,
    author_association: Option<String>,
}

#[derive(Deserialize)]
struct Payload {
    action: Option<String>,
    repository: Option<Repository>,
    issue: Option<Issue>,
    pull_request: Option<Issue>,
    comment: Option<Comment>,
}

fn can_write(association: Option<&str>) -> bool {
    matches!(association, Some("OWNER" | "MEMBER" | "COLLABORATOR"))
}

fn kind_of(issue: &Issue) -> IssueKind {
    if issue.pull_request.is_some() {
        IssueKind::PullRequest
    } else {
        IssueKind::Issue
    }
}

fn opened(action: &str, issue: &Issue) -> Option<Post> {
    (action == "opened").then(|| Post {
        author: issue.user.login.clone(),
        body: issue.body.clone().unwrap_or_default(),
        can_write: can_write(issue.author_association.as_deref()),
    })
}

fn created(action: &str, comment: &Comment) -> Option<Post> {
    (action == "created").then(|| Post {
        author: comment.user.login.clone(),
        body: comment.body.clone(),
        can_write: can_write(comment.author_association.as_deref()),
    })
}

fn snapshot(repository: Repository, issue: Issue, kind: IssueKind) -> IssueSnapshot {
    IssueSnapshot {
        repo: Repo {
            owner: repository.owner.login,
            name: repository.name,
        },
        number: issue.number,
        kind,
        title: issue.title,
        body: issue.body.unwrap_or_default(),
        open: issue.state == "open",
        author_can_write: can_write(issue.author_association.as_deref()),
        author: issue.user.login,
        url: issue.html_url,
        labels: issue
            .labels
            .map(|labels| labels.into_iter().map(|label| label.name).collect()),
    }
}

fn comment(comment: Comment, prefix: &str) -> CommentSnapshot {
    CommentSnapshot {
        id: format!("{prefix}{}", comment.id),
        author: comment.user.login,
        body: comment.body,
        url: comment.html_url,
    }
}

#[derive(Deserialize)]
struct CheckSuite {
    head_branch: Option<String>,
    #[serde(default)]
    head_sha: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct CiPayload {
    action: String,
    check_suite: CheckSuite,
    repository: Repository,
}

pub fn parse_ci(event: &str, body: &[u8]) -> anyhow::Result<Option<CiResult>> {
    if event != "check_suite" {
        return Ok(None);
    }
    let payload: CiPayload = serde_json::from_slice(body)?;
    let (Some(branch), Some(conclusion)) = (
        payload.check_suite.head_branch,
        payload.check_suite.conclusion,
    ) else {
        return Ok(None);
    };
    if payload.action != "completed" || conclusion == "cancelled" || conclusion == "stale" {
        return Ok(None);
    }
    Ok(Some(CiResult {
        repo: Repo {
            owner: payload.repository.owner.login,
            name: payload.repository.name,
        },
        branch,
        sha: payload.check_suite.head_sha,
        passed: matches!(conclusion.as_str(), "success" | "neutral" | "skipped"),
    }))
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    branch: String,
}

#[derive(Deserialize)]
struct MergedPull {
    number: u64,
    merged: Option<bool>,
    head: Option<Head>,
}

#[derive(Deserialize)]
struct MergePayload {
    pull_request: MergedPull,
    repository: Repository,
}

pub fn parse_merge(event: &str, body: &[u8]) -> anyhow::Result<Option<Merged>> {
    if event != "pull_request" {
        return Ok(None);
    }
    let payload: MergePayload = serde_json::from_slice(body)?;
    let (Some(true), Some(head)) = (payload.pull_request.merged, payload.pull_request.head) else {
        return Ok(None);
    };
    Ok(Some(Merged {
        repo: Repo {
            owner: payload.repository.owner.login,
            name: payload.repository.name,
        },
        number: payload.pull_request.number,
        branch: head.branch,
    }))
}

pub fn parse(event: &str, body: &[u8]) -> anyhow::Result<Option<Change>> {
    let payload: Payload = serde_json::from_slice(body)?;
    let Some(repository) = payload.repository else {
        return Ok(None);
    };
    let action = payload.action.unwrap_or_default();
    let change = match (event, payload.issue, payload.pull_request, payload.comment) {
        ("issues", Some(issue), _, _) => {
            let opened = opened(&action, &issue);
            let kind = kind_of(&issue);
            Some(Change::Issue {
                issue: snapshot(repository, issue, kind),
                opened,
            })
        }
        ("pull_request", _, Some(pull), _) => {
            let opened = opened(&action, &pull);
            Some(Change::Issue {
                issue: snapshot(repository, pull, IssueKind::PullRequest),
                opened,
            })
        }
        ("issue_comment", Some(issue), _, Some(body)) => {
            let kind = kind_of(&issue);
            Some(Change::Comment {
                issue: snapshot(repository, issue, kind),
                created: created(&action, &body),
                comment: comment(body, "github:"),
                deleted: action == "deleted",
            })
        }
        ("pull_request_review_comment", _, Some(pull), Some(body)) => Some(Change::Comment {
            issue: snapshot(repository, pull, IssueKind::PullRequest),
            created: created(&action, &body),
            comment: comment(body, "github:review:"),
            deleted: action == "deleted",
        }),
        _ => None,
    };
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Target;

    const REPOSITORY: &str = r#""repository": {"name": "app", "owner": {"login": "acme"}}"#;

    fn issue(extra: &str) -> String {
        format!(
            r#"{{"number": 7, "title": "Fix it", "body": "Please", "state": "open", "user": {{"login": "ann"}}, "html_url": "https://github.com/acme/app/issues/7", "author_association": "OWNER"{extra}}}"#
        )
    }

    fn suite(action: &str, conclusion: &str) -> String {
        format!(
            r#"{{"action": "{action}", "check_suite": {{"head_branch": "chaudiere/7", "head_sha": "abc123", "conclusion": {conclusion}}}, {REPOSITORY}}}"#
        )
    }

    #[test]
    fn a_completed_check_suite_is_a_ci_result() {
        let failed =
            parse_ci("check_suite", suite("completed", r#""failure""#).as_bytes()).unwrap();
        assert_eq!(
            failed,
            Some(CiResult {
                repo: Repo {
                    owner: "acme".into(),
                    name: "app".into()
                },
                branch: "chaudiere/7".into(),
                sha: "abc123".into(),
                passed: false
            })
        );
        let passed =
            parse_ci("check_suite", suite("completed", r#""success""#).as_bytes()).unwrap();
        assert!(passed.unwrap().passed);
    }

    #[test]
    fn a_merged_pull_request_names_its_branch() {
        let body = |action: &str, merged: bool| {
            format!(
                r#"{{"action": "{action}", "pull_request": {{"number": 7, "merged": {merged}, "head": {{"ref": "chaudiere/7"}}}}, {REPOSITORY}}}"#
            )
        };
        let merged = parse_merge("pull_request", body("closed", true).as_bytes()).unwrap();
        assert_eq!(merged.unwrap().branch, "chaudiere/7");
        assert_eq!(
            parse_merge("pull_request", body("closed", false).as_bytes()).unwrap(),
            None
        );
        assert_eq!(
            parse_merge("pull_request", body("opened", false).as_bytes()).unwrap(),
            None
        );
        let early = parse_merge("pull_request", body("unlabeled", true).as_bytes()).unwrap();
        assert_eq!(early.unwrap().branch, "chaudiere/7");
    }

    #[test]
    fn unfinished_or_cancelled_suites_are_ignored() {
        for body in [
            suite("requested", "null"),
            suite("completed", r#""cancelled""#),
        ] {
            assert_eq!(parse_ci("check_suite", body.as_bytes()).unwrap(), None);
        }
        assert_eq!(parse_ci("issues", b"{}").unwrap(), None);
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
    fn an_opened_issue_becomes_a_issue() {
        let body = format!(
            r#"{{"action": "opened", "issue": {}, {REPOSITORY}}}"#,
            issue("")
        );
        let Some(Change::Issue { issue, opened }) = parse("issues", body.as_bytes()).unwrap()
        else {
            panic!("expected an issue");
        };
        assert_eq!(opened.unwrap().author, "ann");
        assert_eq!(issue.id(), "acme/app#7");
        assert_eq!(issue.kind, IssueKind::Issue);
        assert!(issue.open);
        assert_eq!(issue.author, "ann");
    }

    #[test]
    fn a_comment_on_a_pull_request_belongs_to_a_pull_request_issue() {
        let body = format!(
            r#"{{"action": "created", "issue": {}, "comment": {{"id": 99, "user": {{"login": "bob"}}, "body": "Looks good", "html_url": "u"}}, {REPOSITORY}}}"#,
            issue(r#", "pull_request": {}"#)
        );
        let Some(Change::Comment { issue, comment, .. }) =
            parse("issue_comment", body.as_bytes()).unwrap()
        else {
            panic!("expected a comment");
        };
        assert_eq!(issue.kind, IssueKind::PullRequest);
        assert_eq!(comment.id, "github:99");
        assert_eq!(comment.body, "Looks good");
    }

    #[test]
    fn a_review_comment_is_told_apart_from_a_conversation_comment() {
        let body = format!(
            r#"{{"action": "created", "pull_request": {}, "comment": {{"id": 42, "user": {{"login": "bob"}}, "body": "Nit", "html_url": "u"}}, {REPOSITORY}}}"#,
            issue("")
        );
        let change = parse("pull_request_review_comment", body.as_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(change.target(), Target::Comment("github:review:42".into()));
    }

    #[test]
    fn events_without_issues_are_ignored() {
        let body = format!(r#"{{"zen": "Keep it simple", {REPOSITORY}}}"#);
        assert_eq!(parse("ping", body.as_bytes()).unwrap(), None);
        assert_eq!(parse("ping", br#"{"zen": "x"}"#).unwrap(), None);
    }

    #[test]
    fn only_owners_members_and_collaborators_can_write() {
        let comment = |association: &str| {
            format!(
                r#"{{"action": "created", "issue": {}, "comment": {{"id": 5, "user": {{"login": "eve"}}, "body": "@bot", "html_url": "u", "author_association": "{association}"}}, {REPOSITORY}}}"#,
                issue("")
            )
        };
        for (association, expected) in [
            ("OWNER", true),
            ("MEMBER", true),
            ("COLLABORATOR", true),
            ("CONTRIBUTOR", false),
            ("NONE", false),
        ] {
            let change = parse("issue_comment", comment(association).as_bytes())
                .unwrap()
                .unwrap();
            assert_eq!(
                change.new_post().unwrap().can_write,
                expected,
                "{association}"
            );
        }
    }

    #[test]
    fn an_edit_is_not_a_new_post() {
        let body = format!(
            r#"{{"action": "edited", "issue": {}, {REPOSITORY}}}"#,
            issue("")
        );
        let change = parse("issues", body.as_bytes()).unwrap().unwrap();
        assert_eq!(change.new_post(), None);
    }

    #[test]
    fn a_deleted_comment_is_a_deletion_and_no_new_post() {
        let body = format!(
            r#"{{"action": "deleted", "issue": {}, "comment": {{"id": 1, "user": {{"login": "bob"}}, "body": "x", "html_url": "u"}}, {REPOSITORY}}}"#,
            issue("")
        );
        let Some(Change::Comment {
            comment,
            created,
            deleted,
            ..
        }) = parse("issue_comment", body.as_bytes()).unwrap()
        else {
            panic!("a deleted comment is a comment change");
        };
        assert_eq!(
            (comment.id.as_str(), created, deleted),
            ("github:1", None, true)
        );
    }
}
