use database::{Comment, Issue, IssueKind, Status, Thread};
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{parse_query_params, route},
};

use super::{Agents, heading, opening, others::unreadable, written};
use crate::{proxy::calling_thread, sign_in::Public};

const PAGE: usize = 20_000;

#[derive(Deserialize)]
struct Search {
    repo: String,
    words: String,
    state: String,
}

#[derive(Deserialize)]
struct Read {
    repo: String,
    number: String,
    page: String,
}

#[route(GET "/repo-history/search", with(Public))]
async fn search(cx: &Cx) -> Result<String> {
    let thread = calling_thread(cx).await?;
    let Search { repo, words, state } = parse_query_params(cx)?;
    if !["", "open", "merged", "closed"].contains(&state.as_str()) {
        return Ok("The state is open, merged or closed.".to_owned());
    }
    context::<Agents>(cx)
        .search_history(&thread, &repo, &words, &state)
        .await
        .map_err(topcoat::Error::from_anyhow)
}

#[route(GET "/repo-history/read", with(Public))]
async fn read(cx: &Cx) -> Result<String> {
    let thread = calling_thread(cx).await?;
    let Read { repo, number, page } = parse_query_params(cx)?;
    context::<Agents>(cx)
        .read_history(&thread, &repo, &number, page.parse().unwrap_or(1))
        .await
        .map_err(topcoat::Error::from_anyhow)
}

fn state(issue: &Issue) -> &'static str {
    match (issue.open, issue.merged) {
        (true, _) => "open",
        (false, true) => "merged",
        (false, false) if issue.kind == IssueKind::PullRequest => "closed without merging",
        (false, false) => "closed",
    }
}

fn page_of(text: &str, page: usize) -> String {
    let letters: Vec<char> = text.chars().collect();
    let pages = letters.len().div_ceil(PAGE).max(1);
    let page = page.clamp(1, pages);
    let shown: String = letters.iter().skip((page - 1) * PAGE).take(PAGE).collect();
    if pages == 1 {
        return shown;
    }
    format!("{shown}\n\nPage {page} of {pages}.")
}

impl Agents {
    async fn with_comments(
        &self,
        thread: &Thread,
        repo: &str,
        number: &str,
    ) -> anyhow::Result<Option<(Issue, Vec<Comment>, bool)>> {
        let mut db = self.db.clone();
        let Some(mut issue) = Issue::filter_by_id(format!("{repo}#{number}"))
            .first()
            .exec(&mut db)
            .await?
        else {
            return Ok(None);
        };
        let mut comments = Comment::filter_by_issue_id(issue.id.clone())
            .exec(&mut db)
            .await?;
        if let Some(status) = Status::filter_by_issue_id(issue.id.clone())
            .first()
            .exec(&mut db)
            .await?
        {
            comments.retain(|comment| comment.id != status.comment_id);
        }
        comments.sort_by_key(|comment| comment.created_at);
        let settled = self
            .settle_writers(thread, &mut issue, &mut comments)
            .await?;
        Ok(Some((issue, comments, settled)))
    }

    async fn search_history(
        &self,
        thread: &Thread,
        repo: &str,
        words: &str,
        state_asked: &str,
    ) -> anyhow::Result<String> {
        let Some(repo) = &self.readable(thread, repo).await? else {
            return Ok(unreadable(repo));
        };
        loop {
            let own = [
                thread.issue_id.clone(),
                thread.pull_id().unwrap_or_default(),
            ];
            let found = database::search(&self.db, repo, words, state_asked, own).await?;
            let mut lines = Vec::new();
            let mut settled = false;
            for hit in found {
                if let Some((issue, _, asked)) = self
                    .with_comments(thread, repo, &hit.number.to_string())
                    .await?
                {
                    settled |= asked;
                    lines.push(format!(
                        "{} It is {}, last updated {}.\n{}",
                        heading(&issue),
                        state(&issue),
                        issue.updated_at.strftime("%Y-%m-%d"),
                        hit.excerpt
                    ));
                }
            }
            if settled {
                continue;
            }
            return Ok(if lines.is_empty() {
                "Nothing found. Try other words.".to_owned()
            } else {
                lines.join("\n\n")
            });
        }
    }

    async fn read_history(
        &self,
        thread: &Thread,
        repo: &str,
        number: &str,
        page: usize,
    ) -> anyhow::Result<String> {
        let Some(repo) = &self.readable(thread, repo).await? else {
            return Ok(unreadable(repo));
        };
        let number = number.trim_start_matches('#');
        let Some((issue, comments, _)) = self.with_comments(thread, repo, number).await? else {
            return Ok(format!("{repo} has no issue or pull request #{number}."));
        };
        let bot = self.bot_login();
        let mut parts = vec![
            format!("{} It is {}.", heading(&issue), state(&issue)),
            opening(&issue),
        ];
        parts.extend(comments.iter().map(|comment| {
            let day = comment.created_at.strftime("%Y-%m-%d");
            format!("On {day}, {}", written(&bot, comment))
        }));
        Ok(page_of(&parts.join("\n\n"), page))
    }
}

#[cfg(test)]
mod tests {
    use super::{PAGE, page_of};

    #[test]
    fn a_short_discussion_is_one_page() {
        assert_eq!(page_of("short", 1), "short");
        assert_eq!(page_of("short", 9), "short");
    }

    #[test]
    fn a_long_discussion_is_read_page_by_page() {
        let text = format!("{}end", "é".repeat(PAGE));
        assert!(page_of(&text, 1).ends_with("é\n\nPage 1 of 2."));
        assert_eq!(page_of(&text, 2), "end\n\nPage 2 of 2.");
        assert_eq!(page_of(&text, 7), "end\n\nPage 2 of 2.");
    }
}
