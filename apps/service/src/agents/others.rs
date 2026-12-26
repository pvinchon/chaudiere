use std::path::PathBuf;

use codehost::{Listed, Repo};
use database::Thread;
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{parse_query_params, route},
};

use super::{Agents, INTERVIEWER, repo_of};
use crate::{proxy::calling_thread, sign_in::Public};

const LISTED: usize = 100;

#[derive(Deserialize)]
struct Fetch {
    repo: String,
}

#[route(GET "/other-repos/list", with(Public))]
async fn list(cx: &Cx) -> Result<String> {
    let thread = calling_thread(cx).await?;
    context::<Agents>(cx)
        .list_others(&thread)
        .await
        .map_err(topcoat::Error::from_anyhow)
}

#[route(GET "/other-repos/fetch", with(Public))]
async fn fetch(cx: &Cx) -> Result<String> {
    let thread = calling_thread(cx).await?;
    let Fetch { repo } = parse_query_params(cx)?;
    context::<Agents>(cx)
        .fetch_other(&thread, &repo)
        .await
        .map_err(topcoat::Error::from_anyhow)
}

pub(super) fn unreadable(name: &str) -> String {
    format!("There is no repo {name} that you can look at from this issue.")
}

fn is_private(repos: &[Listed], repo: &Repo) -> bool {
    repos
        .iter()
        .any(|listed| listed.repo == *repo && !listed.public)
}

fn others(mut repos: Vec<Listed>, own: &Repo) -> Vec<Listed> {
    let private_too = is_private(&repos, own);
    repos.retain(|listed| listed.repo != *own && (listed.public || private_too));
    repos.sort_by_key(|listed| std::cmp::Reverse(listed.pushed_at));
    repos
}

fn line(listed: &Listed) -> String {
    let mut parts = vec![listed.repo.full_name()];
    parts.extend(listed.language.clone());
    parts.extend(
        listed
            .pushed_at
            .map(|at| format!("last pushed {}", at.strftime("%Y-%m-%d"))),
    );
    parts.extend(Some(listed.description.clone()).filter(|text| !text.is_empty()));
    parts.join(" | ")
}

impl Agents {
    pub(super) async fn is_private(&self, repo: &Repo) -> anyhow::Result<bool> {
        Ok(is_private(&self.code_host.repos().await?, repo))
    }

    pub(super) fn others(&self, issue: &str) -> PathBuf {
        self.place(issue).join(INTERVIEWER).join("repos")
    }

    async fn others_of(&self, thread: &Thread) -> anyhow::Result<Vec<Listed>> {
        let own = thread.issue_id.split('#').next().unwrap_or_default();
        Ok(others(self.code_host.repos().await?, &repo_of(own)?))
    }

    async fn other(&self, thread: &Thread, name: &str) -> anyhow::Result<Option<Repo>> {
        Ok(self
            .others_of(thread)
            .await?
            .into_iter()
            .map(|listed| listed.repo)
            .find(|repo| repo.full_name().eq_ignore_ascii_case(name)))
    }

    pub(super) async fn readable(
        &self,
        thread: &Thread,
        name: &str,
    ) -> anyhow::Result<Option<String>> {
        if name.is_empty() || name.eq_ignore_ascii_case(&thread.repo) {
            return Ok(Some(thread.repo.clone()));
        }
        Ok(self.other(thread, name).await?.map(|repo| repo.full_name()))
    }

    async fn list_others(&self, thread: &Thread) -> anyhow::Result<String> {
        let others = self.others_of(thread).await?;
        let lines: Vec<String> = others.iter().take(LISTED).map(line).collect();
        if lines.is_empty() {
            return Ok("There are no other repos that you can look at from this issue.".to_owned());
        }
        Ok(lines.join("\n"))
    }

    async fn fetch_other(&self, thread: &Thread, name: &str) -> anyhow::Result<String> {
        let Some(repo) = self.other(thread, name).await? else {
            return Ok(unreadable(name));
        };
        let folder = self
            .others(&thread.issue_id)
            .join(&repo.owner)
            .join(&repo.name);
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        std::fs::create_dir_all(&folder)?;
        let token = self.code_host.repo_token(&repo).await?;
        let url = self.code_host.clone_url(&repo, Some(&token)).await;
        self.git(&folder, &["init", "-q"]).await?;
        let fetched = self
            .git(&folder, &["fetch", "-q", "--depth", "1", &url, "HEAD"])
            .await;
        if let Err(error) = fetched {
            if format!("{error:#}").contains("couldn't find remote ref HEAD") {
                return Ok(format!("{} has no code yet.", repo.full_name()));
            }
            return Err(error);
        }
        self.git(&folder, &["checkout", "-q", "FETCH_HEAD"]).await?;
        std::fs::remove_dir_all(folder.join(".git"))?;
        Ok(format!(
            "The code of {} is in {}",
            repo.full_name(),
            std::fs::canonicalize(&folder)?.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, public: bool) -> Listed {
        Listed {
            repo: repo_of(name).unwrap(),
            public,
            description: String::new(),
            language: None,
            pushed_at: None,
        }
    }

    fn seen_from(own: &str) -> Vec<String> {
        let repos = vec![
            listed("acme/open", true),
            listed("acme/closed", false),
            listed("other/open", true),
            listed("other/closed", false),
        ];
        others(repos, &repo_of(own).unwrap())
            .iter()
            .map(|listed| listed.repo.full_name())
            .collect()
    }

    #[test]
    fn a_public_repo_sees_only_public_repos() {
        assert_eq!(seen_from("acme/open"), ["other/open"]);
    }

    #[test]
    fn a_repo_the_bot_no_longer_lists_sees_only_public_repos() {
        assert_eq!(seen_from("acme/gone"), ["acme/open", "other/open"]);
    }

    #[test]
    fn a_private_repo_sees_every_repo_of_every_owner() {
        assert_eq!(
            seen_from("acme/closed"),
            ["acme/open", "other/open", "other/closed"]
        );
    }
}
