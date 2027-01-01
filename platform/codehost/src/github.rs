use anyhow::Context;
use std::{collections::VecDeque, sync::Arc};

use jiff::Timestamp;
use jsonwebtoken::EncodingKey;
use octocrab::{
    Octocrab, Page,
    models::{AppId, InstallationId},
    service::middleware::retry::RetryConfig,
};
use serde::Deserialize;

use crate::{
    Attempt, Listed, Past, Posted, Pull, Repo, Target,
    github_webhook::{Comment, Issue, past_comment, past_issue},
};

#[derive(Clone)]
pub struct GitHub {
    app: Arc<Octocrab>,
    app_sending_once: Arc<Octocrab>,
}

#[derive(Deserialize)]
struct RawAttempt {
    id: u64,
    guid: String,
    delivered_at: Timestamp,
    redelivery: bool,
    status_code: u16,
}

impl From<RawAttempt> for Attempt {
    fn from(raw: RawAttempt) -> Self {
        Attempt {
            id: raw.id,
            delivery: raw.guid,
            at: raw.delivered_at,
            status: raw.status_code,
            redelivery: raw.redelivery,
        }
    }
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct RawRepo {
    name: String,
    owner: Owner,
    private: bool,
    description: Option<String>,
    language: Option<String>,
    pushed_at: Option<Timestamp>,
}

impl From<RawRepo> for Listed {
    fn from(raw: RawRepo) -> Self {
        Listed {
            repo: Repo {
                owner: raw.owner.login,
                name: raw.name,
            },
            public: !raw.private,
            description: raw.description.unwrap_or_default(),
            language: raw.language,
            pushed_at: raw.pushed_at,
        }
    }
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
    body: Option<String>,
}

impl From<Created> for Posted {
    fn from(created: Created) -> Self {
        Posted {
            id: format!("github:{}", created.id),
            url: created.html_url,
        }
    }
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

fn is_already_open(error: &octocrab::Error) -> bool {
    matches!(error, octocrab::Error::GitHub { source, .. }
    if source.status_code.as_u16() == 422
        && source.errors.iter().flatten().any(|error| {
            error["message"]
                .as_str()
                .is_some_and(|message| message.contains("already exists"))
        }))
}

fn is_suspended(error: &octocrab::Error) -> bool {
    matches!(error, octocrab::Error::GitHub { source, .. }
        if source.status_code.as_u16() == 403 && source.message.contains("suspended"))
}

fn comment_route(repo: &Repo, id: &str) -> String {
    let base = format!("/repos/{}/{}", repo.owner, repo.name);
    match id.strip_prefix("github:review:") {
        Some(id) => format!("{base}/pulls/comments/{id}"),
        None => format!(
            "{base}/issues/comments/{}",
            id.trim_start_matches("github:")
        ),
    }
}

enum Listing {
    Issues(String),
    Comments(String),
}

pub struct GitHubHistory {
    client: Octocrab,
    repo: Repo,
    listings: VecDeque<Listing>,
}

impl GitHubHistory {
    pub async fn next(&mut self) -> anyhow::Result<Option<Vec<Past>>> {
        let (found, next) = match self.listings.pop_front() {
            None => return Ok(None),
            Some(Listing::Issues(route)) => {
                let page: Page<Issue> = self.client.get(route, None::<&()>).await?;
                let found = page
                    .items
                    .into_iter()
                    .map(|issue| past_issue(&self.repo, issue))
                    .collect();
                (
                    found,
                    page.next.map(|next| Listing::Issues(next.to_string())),
                )
            }
            Some(Listing::Comments(route)) => {
                let page: Page<Comment> = self.client.get(route, None::<&()>).await?;
                let found = page.items.into_iter().filter_map(past_comment).collect();
                (
                    found,
                    page.next.map(|next| Listing::Comments(next.to_string())),
                )
            }
        };
        if let Some(next) = next {
            self.listings.push_front(next);
        }
        Ok(Some(found))
    }
}

impl GitHub {
    pub fn new(app_id: u64, private_key: &str) -> anyhow::Result<Self> {
        let key = EncodingKey::from_rsa_pem(private_key.as_bytes())?;
        let app = Octocrab::builder()
            .app(AppId(app_id), key.clone())
            .build()?;
        let app_sending_once = Octocrab::builder()
            .app(AppId(app_id), key)
            .add_retry_config(RetryConfig::None)
            .build()?;
        Ok(Self {
            app: Arc::new(app),
            app_sending_once: Arc::new(app_sending_once),
        })
    }

    pub async fn point_webhook_at(&self, url: &str) -> anyhow::Result<()> {
        let config = serde_json::json!({ "url": url });
        let _: serde_json::Value = self.app.patch("/app/hook/config", Some(&config)).await?;
        Ok(())
    }

    pub async fn attempts(&self, since: Timestamp) -> anyhow::Result<Vec<Attempt>> {
        let mut attempts = Vec::new();
        let mut route = Some(format!("/app/hook/deliveries?per_page={PAGE_SIZE}"));
        while let Some(next) = route {
            let page: Page<RawAttempt> = self.app.get(next, None::<&()>).await?;
            let reached = page
                .items
                .iter()
                .any(|attempt| attempt.delivered_at < since);
            attempts.extend(page.items.into_iter().map(Attempt::from));
            route = page.next.filter(|_| !reached).map(|next| next.to_string());
        }
        attempts.retain(|attempt| attempt.at >= since);
        Ok(attempts)
    }

    pub async fn redeliver(&self, attempt: u64) -> anyhow::Result<()> {
        let _: serde_json::Value = self
            .app
            .post(
                format!("/app/hook/deliveries/{attempt}/attempts"),
                None::<&()>,
            )
            .await?;
        Ok(())
    }

    async fn installations(&self) -> anyhow::Result<Vec<Octocrab>> {
        let page = self.app.apps().installations().per_page(100).send().await?;
        page.items
            .iter()
            .map(|installation| Ok(self.app.installation(installation.id)?))
            .collect()
    }

    async fn installation_id(&self, repo: &Repo) -> anyhow::Result<InstallationId> {
        let installation = self
            .app
            .apps()
            .get_repository_installation(&repo.owner, &repo.name)
            .await?;
        Ok(installation.id)
    }

    async fn installation_for(&self, repo: &Repo) -> anyhow::Result<Octocrab> {
        Ok(self.app.installation(self.installation_id(repo).await?)?)
    }

    pub async fn comment(&self, repo: &Repo, number: u64, body: &str) -> anyhow::Result<Posted> {
        let installation = self.installation_id(repo).await?;
        let client = self.app_sending_once.installation(installation)?;
        let route = format!(
            "/repos/{}/{}/issues/{number}/comments",
            repo.owner, repo.name
        );
        let created: Created = client
            .post(route, Some(&serde_json::json!({ "body": body })))
            .await?;
        Ok(created.into())
    }

    pub async fn find_comment(
        &self,
        repo: &Repo,
        number: u64,
        body: &str,
        since: Timestamp,
    ) -> anyhow::Result<Option<Posted>> {
        let client = self.installation_for(repo).await?;
        let route = format!(
            "/repos/{}/{}/issues/{number}/comments?per_page={PAGE_SIZE}&since={}",
            repo.owner,
            repo.name,
            since.strftime("%Y-%m-%dT%H:%M:%SZ")
        );
        let recent: Vec<Created> = client.get(route, None::<&()>).await?;
        Ok(recent
            .into_iter()
            .find(|comment| {
                let posted = comment.body.as_deref().unwrap_or_default();
                posted.trim().lines().eq(body.trim().lines())
            })
            .map(Posted::from))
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
            Err(error) if is_already_open(&error) => {
                let open: Vec<OpenedPull> = client
                    .get(
                        format!("{route}?state=open&head={}:{head}", repo.owner),
                        None::<&()>,
                    )
                    .await?;
                open.into_iter().next().ok_or(error)?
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
        let route = match target {
            Target::Issue(number) => format!(
                "/repos/{}/{}/issues/{number}/reactions",
                repo.owner, repo.name
            ),
            Target::Comment(id) => format!("{}/reactions", comment_route(repo, id)),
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

    pub async fn repos(&self) -> anyhow::Result<Vec<Listed>> {
        let mut repos = Vec::new();
        for client in self.installations().await? {
            for page in 1.. {
                let query = [
                    ("per_page", PAGE_SIZE.to_string()),
                    ("page", page.to_string()),
                ];
                let batch: RepositoriesPage =
                    match client.get("/installation/repositories", Some(&query)).await {
                        Err(error) if is_suspended(&error) => break,
                        batch => batch?,
                    };
                let count = batch.repositories.len();
                repos.extend(batch.repositories.into_iter().map(Listed::from));
                if count < PAGE_SIZE {
                    break;
                }
            }
        }
        repos.sort_by_key(|listed: &Listed| listed.repo.full_name());
        Ok(repos)
    }

    pub async fn history(&self, repo: &Repo) -> anyhow::Result<GitHubHistory> {
        let route = |list: &str| {
            format!(
                "/repos/{}/{}/{list}sort=created&direction=asc&per_page={PAGE_SIZE}",
                repo.owner, repo.name
            )
        };
        Ok(GitHubHistory {
            client: self.installation_for(repo).await?,
            repo: repo.clone(),
            listings: VecDeque::from([
                Listing::Issues(route("issues?state=all&")),
                Listing::Comments(route("issues/comments?")),
                Listing::Comments(route("pulls/comments?")),
            ]),
        })
    }

    pub async fn comment_exists(&self, repo: &Repo, id: &str) -> anyhow::Result<bool> {
        let client = self.installation_for(repo).await?;
        let found: Result<serde_json::Value, _> =
            client.get(comment_route(repo, id), None::<&()>).await;
        match found {
            Ok(_) => Ok(true),
            Err(error) if is_missing(&error) => Ok(false),
            Err(error) => Err(error.into()),
        }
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
