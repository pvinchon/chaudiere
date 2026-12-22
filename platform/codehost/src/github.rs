use anyhow::Context;
use std::sync::Arc;

use jsonwebtoken::EncodingKey;
use octocrab::{Octocrab, models::AppId};
use serde::Deserialize;

use crate::{Posted, Pull, Repo, Target};

#[derive(Clone)]
pub struct GitHub {
    app: Arc<Octocrab>,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct RawRepo {
    name: String,
    owner: Owner,
}

#[derive(Deserialize)]
struct RepositoriesPage {
    repositories: Vec<RawRepo>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Tree {
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct Created {
    id: u64,
    html_url: String,
}

#[derive(Deserialize)]
struct RepoInfo {
    default_branch: String,
}

#[derive(Deserialize)]
struct OpenedPull {
    number: u64,
    html_url: String,
}

#[derive(Deserialize)]
struct Permission {
    permission: String,
}

#[derive(Deserialize)]
struct AccessToken {
    token: String,
}

#[derive(Deserialize)]
struct Runs {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    id: u64,
}

#[derive(Deserialize)]
struct Jobs {
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    name: String,
    conclusion: Option<String>,
}

const PAGE_SIZE: usize = 100;
const LOG_TAIL: usize = 20_000;

fn tail(text: &str, limit: usize) -> &str {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}
const EMPTY_REPOSITORY: u16 = 409;

fn is_missing(error: &octocrab::Error) -> bool {
    matches!(error, octocrab::Error::GitHub { source, .. } if source.status_code.as_u16() == 404)
}

impl GitHub {
    pub fn new(app_id: u64, private_key: &str) -> anyhow::Result<Self> {
        let key = EncodingKey::from_rsa_pem(private_key.as_bytes())?;
        let app = Octocrab::builder().app(AppId(app_id), key).build()?;
        Ok(Self { app: Arc::new(app) })
    }

    async fn installations(&self) -> anyhow::Result<Vec<Octocrab>> {
        let page = self.app.apps().installations().per_page(100).send().await?;
        page.items
            .iter()
            .map(|installation| Ok(self.app.installation(installation.id)?))
            .collect()
    }

    async fn installation_for(&self, repo: &Repo) -> anyhow::Result<Octocrab> {
        let installation = self
            .app
            .apps()
            .get_repository_installation(&repo.owner, &repo.name)
            .await?;
        Ok(self.app.installation(installation.id)?)
    }

    pub async fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        let client = self.installation_for(repo).await?;
        let route = format!(
            "/repos/{}/{}/issues/{number}/comments",
            repo.owner, repo.name
        );
        let created: Created = client
            .post(route, Some(&serde_json::json!({ "body": body })))
            .await?;
        Ok(Posted {
            id: format!("github:{}", created.id),
            url: created.html_url,
        })
    }

    pub async fn can_write(&self, repo: &Repo, login: &str) -> anyhow::Result<bool> {
        let client = match self.installation_for(repo).await {
            Err(error) if error.downcast_ref().is_some_and(is_missing) => return Ok(false),
            client => client?,
        };
        let route = format!(
            "/repos/{}/{}/collaborators/{login}/permission",
            repo.owner, repo.name
        );
        let found: Result<Permission, _> = client.get(route, None::<&()>).await;
        match found {
            Ok(found) => Ok(matches!(
                found.permission.as_str(),
                "admin" | "maintain" | "write"
            )),
            Err(error) if is_missing(&error) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn default_branch(&self, repo: &Repo) -> anyhow::Result<String> {
        let client = self.installation_for(repo).await?;
        let info: RepoInfo = client
            .get(format!("/repos/{}/{}", repo.owner, repo.name), None::<&()>)
            .await?;
        Ok(info.default_branch)
    }

    pub async fn open_pull(
        &self,
        repo: &Repo,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<Pull> {
        let client = self.installation_for(repo).await?;
        let route = format!("/repos/{}/{}/pulls", repo.owner, repo.name);
        let pull = serde_json::json!({ "title": title, "head": head, "base": base, "body": body });
        let mut draft = pull.clone();
        draft["draft"] = true.into();
        let opened: OpenedPull = match client.post(route.clone(), Some(&draft)).await {
            Err(octocrab::Error::GitHub { source, .. })
                if source.status_code.as_u16() == 422 && source.message.contains("raft") =>
            {
                client.post(route, Some(&pull)).await?
            }
            opened => opened?,
        };
        Ok(Pull {
            number: opened.number,
            url: opened.html_url,
        })
    }

    pub async fn pull_head(&self, repo: &Repo, number: u64) -> anyhow::Result<String> {
        let client = self.installation_for(repo).await?;
        let pull: serde_json::Value = client
            .get(
                format!("/repos/{}/{}/pulls/{number}", repo.owner, repo.name),
                None::<&()>,
            )
            .await?;
        pull["head"]["ref"]
            .as_str()
            .map(str::to_owned)
            .context("the pull request has no head branch")
    }

    pub async fn describe_pull(
        &self,
        repo: &Repo,
        number: u64,
        section: &str,
    ) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let route = format!("/repos/{}/{}/pulls/{number}", repo.owner, repo.name);
        let pull: serde_json::Value = client.get(route.clone(), None::<&()>).await?;
        let body = crate::with_section(pull["body"].as_str().unwrap_or_default(), section);
        let _: serde_json::Value = client
            .patch(route, Some(&serde_json::json!({ "body": body })))
            .await?;
        Ok(())
    }

    pub async fn ready_pull(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let pull: serde_json::Value = client
            .get(
                format!("/repos/{}/{}/pulls/{number}", repo.owner, repo.name),
                None::<&()>,
            )
            .await?;
        if pull["draft"].as_bool() != Some(true) {
            return Ok(());
        }
        let id = pull["node_id"]
            .as_str()
            .context("the pull request has no node id")?;
        let _: serde_json::Value = client
            .graphql(&serde_json::json!({
                "query": "mutation($id: ID!) { markPullRequestReadyForReview(input: {pullRequestId: $id}) { clientMutationId } }",
                "variables": { "id": id },
            }))
            .await?;
        Ok(())
    }

    pub async fn close_issue(&self, repo: &Repo, number: u64) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let _: serde_json::Value = client
            .patch(
                format!("/repos/{}/{}/issues/{number}", repo.owner, repo.name),
                Some(&serde_json::json!({ "state": "closed", "state_reason": "completed" })),
            )
            .await?;
        Ok(())
    }

    pub async fn edit_comment(&self, repo: &Repo, id: &str, body: &str) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let _: serde_json::Value = client
            .patch(
                format!(
                    "/repos/{}/{}/issues/comments/{}",
                    repo.owner,
                    repo.name,
                    id.trim_start_matches("github:")
                ),
                Some(&serde_json::json!({ "body": body })),
            )
            .await?;
        Ok(())
    }

    pub async fn relabel(
        &self,
        repo: &Repo,
        number: u64,
        remove: &[String],
        add: Option<(&str, &str)>,
    ) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let base = format!("/repos/{}/{}", repo.owner, repo.name);
        for name in remove {
            let encoded = name
                .replace('%', "%25")
                .replace(' ', "%20")
                .replace(':', "%3A");
            let removed: Result<serde_json::Value, _> = client
                .delete(
                    format!("{base}/issues/{number}/labels/{encoded}"),
                    None::<&()>,
                )
                .await;
            if let Err(octocrab::Error::GitHub { source, .. }) = &removed
                && source.status_code == 404
            {
                continue;
            }
            removed?;
        }
        if let Some((name, color)) = add {
            let _: Result<serde_json::Value, _> = client
                .post(
                    format!("{base}/labels"),
                    Some(&serde_json::json!({ "name": name, "color": color })),
                )
                .await;
            let _: serde_json::Value = client
                .post(
                    format!("{base}/issues/{number}/labels"),
                    Some(&serde_json::json!({ "labels": [name] })),
                )
                .await?;
        }
        Ok(())
    }

    pub async fn react(&self, repo: &Repo, target: &Target) -> anyhow::Result<()> {
        let client = self.installation_for(repo).await?;
        let base = format!("/repos/{}/{}", repo.owner, repo.name);
        let route = match target {
            Target::Issue(number) => format!("{base}/issues/{number}/reactions"),
            Target::Comment(id) => match id.strip_prefix("github:review:") {
                Some(id) => format!("{base}/pulls/comments/{id}/reactions"),
                None => format!(
                    "{base}/issues/comments/{}/reactions",
                    id.trim_start_matches("github:")
                ),
            },
        };
        let _: serde_json::Value = client
            .post(route, Some(&serde_json::json!({ "content": "eyes" })))
            .await?;
        Ok(())
    }

    pub async fn ci_logs(&self, repo: &Repo, branch: &str) -> anyhow::Result<String> {
        let client = self.installation_for(repo).await?;
        let base = format!("/repos/{}/{}/actions", repo.owner, repo.name);
        let runs: Runs = client
            .get(
                format!("{base}/runs"),
                Some(&serde_json::json!({ "branch": branch, "status": "failure", "per_page": 1 })),
            )
            .await?;
        let token = self.repo_token(repo).await?;
        let http = reqwest::Client::builder().user_agent("chaudiere").build()?;
        let mut logs = String::new();
        for run in runs.workflow_runs {
            let jobs: Jobs = client
                .get(format!("{base}/runs/{}/jobs", run.id), None::<&()>)
                .await?;
            for job in jobs.jobs {
                if job.conclusion.as_deref() != Some("failure") {
                    continue;
                }
                let text = http
                    .get(format!("https://api.github.com{base}/jobs/{}/logs", job.id))
                    .bearer_auth(&token)
                    .send()
                    .await?
                    .error_for_status()?
                    .text()
                    .await?;
                logs.push_str(&format!("## {}\n{}\n", job.name, tail(&text, LOG_TAIL)));
            }
        }
        Ok(logs)
    }

    pub async fn repo_token(&self, repo: &Repo) -> anyhow::Result<String> {
        let installation = self
            .app
            .apps()
            .get_repository_installation(&repo.owner, &repo.name)
            .await?;
        let route = format!("/app/installations/{}/access_tokens", installation.id);
        let token: AccessToken = self
            .app
            .post(
                route,
                Some(&serde_json::json!({ "repositories": [repo.name] })),
            )
            .await?;
        Ok(token.token)
    }

    pub async fn repos(&self) -> anyhow::Result<Vec<Repo>> {
        let mut repos = Vec::new();
        for client in self.installations().await? {
            for page in 1.. {
                let query = [
                    ("per_page", PAGE_SIZE.to_string()),
                    ("page", page.to_string()),
                ];
                let batch: RepositoriesPage = client
                    .get("/installation/repositories", Some(&query))
                    .await?;
                let count = batch.repositories.len();
                repos.extend(batch.repositories.into_iter().map(|raw| Repo {
                    owner: raw.owner.login,
                    name: raw.name,
                }));
                if count < PAGE_SIZE {
                    break;
                }
            }
        }
        repos.sort_by_key(Repo::full_name);
        Ok(repos)
    }

    pub async fn paths(&self, repo: &Repo) -> anyhow::Result<Vec<String>> {
        let client = self.installation_for(repo).await?;
        let route = format!("/repos/{}/{}/git/trees/HEAD", repo.owner, repo.name);
        let tree: Result<Tree, _> = client.get(route, Some(&[("recursive", "1")])).await;
        match tree {
            Ok(tree) => Ok(tree
                .tree
                .into_iter()
                .filter(|entry| entry.kind == "blob")
                .map(|entry| entry.path)
                .collect()),
            Err(octocrab::Error::GitHub { source, .. })
                if source.status_code.as_u16() == EMPTY_REPOSITORY =>
            {
                Ok(Vec::new())
            }
            Err(error) => Err(error.into()),
        }
    }
}
