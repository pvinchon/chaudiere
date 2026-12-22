use anyhow::{Context, bail};
use serde::{Deserialize, de::DeserializeOwned};

use super::Person;

const PAGE_SIZE: usize = 100;

pub struct GitHub {
    client_id: String,
    client_secret: String,
    site: String,
    api: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Exchange {
    access_token: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Installations {
    installations: Vec<Installation>,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
    suspended_at: Option<String>,
}

#[derive(Deserialize)]
struct Repositories {
    repositories: Vec<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
    permissions: Permissions,
}

#[derive(Deserialize)]
struct Permissions {
    push: bool,
}

impl GitHub {
    pub fn new(client_id: String, client_secret: String) -> Self {
        Self {
            client_id,
            client_secret,
            site: "https://github.com".to_owned(),
            api: "https://api.github.com".to_owned(),
            http: reqwest::Client::builder()
                .user_agent("chaudiere")
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .expect("the HTTP client starts"),
        }
    }

    pub fn authorize_url(&self, callback: &str, state: &str) -> String {
        let query = [
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", callback),
            ("state", state),
        ];
        reqwest::Url::parse_with_params(&format!("{}/login/oauth/authorize", self.site), query)
            .expect("the authorize URL is valid")
            .into()
    }

    pub async fn identify(&self, callback: &str, code: &str) -> anyhow::Result<Person> {
        let token = self.exchange(callback, code).await?;
        let user: User = self.get(&token, "/user").await?;
        Ok(Person {
            login: user.login,
            writes_to: self.writable_repo(&token).await?,
        })
    }

    async fn exchange(&self, callback: &str, code: &str) -> anyhow::Result<String> {
        let exchange: Exchange = self
            .http
            .post(format!("{}/login/oauth/access_token", self.site))
            .header("accept", "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", &self.client_secret),
                ("code", code),
                ("redirect_uri", callback),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if let Some(error) = exchange.error {
            bail!("GitHub refused the code: {error}");
        }
        exchange.access_token.context("GitHub gave no token")
    }

    async fn get<T: DeserializeOwned>(&self, token: &str, path: &str) -> anyhow::Result<T> {
        Ok(self
            .http
            .get(format!("{}{path}", self.api))
            .header("accept", "application/vnd.github+json")
            .bearer_auth(token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    async fn writable_repo(&self, token: &str) -> anyhow::Result<Option<String>> {
        for page in 1.. {
            let path = format!("/user/installations?per_page={PAGE_SIZE}&page={page}");
            let found: Installations = self.get(token, &path).await?;
            for installation in &found.installations {
                if installation.suspended_at.is_none()
                    && let Some(repo) = self.writable_repo_in(token, installation.id).await?
                {
                    return Ok(Some(repo));
                }
            }
            if found.installations.len() < PAGE_SIZE {
                break;
            }
        }
        Ok(None)
    }

    async fn writable_repo_in(
        &self,
        token: &str,
        installation: u64,
    ) -> anyhow::Result<Option<String>> {
        for page in 1.. {
            let path = format!(
                "/user/installations/{installation}/repositories?per_page={PAGE_SIZE}&page={page}"
            );
            let found: Repositories = self.get(token, &path).await?;
            let last = found.repositories.len() < PAGE_SIZE;
            let mut repos = found.repositories.into_iter();
            if let Some(repo) = repos.find(|repo| repo.permissions.push) {
                return Ok(Some(repo.full_name));
            }
            if last {
                break;
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use topcoat::{
        Result,
        context::Cx,
        router::{
            Router,
            content::{Form, Json},
            error::unauthorized,
            parse_query_params, path_param_segment,
            request::headers,
            route,
        },
    };

    use super::*;

    #[derive(Deserialize)]
    struct Sent {
        client_id: String,
        client_secret: String,
        code: String,
        redirect_uri: String,
    }

    #[route(POST "/login/oauth/access_token")]
    async fn access_token(cx: &Cx, Form(sent): Form<Sent>) -> Result<Json<Value>> {
        let known = sent.client_id == "id"
            && sent.client_secret == "secret"
            && sent.redirect_uri == "http://localhost/callback"
            && sent.code != "used";
        Ok(Json(if known {
            json!({ "access_token": sent.code, "token_type": "bearer" })
        } else {
            json!({ "error": "bad_verification_code" })
        }))
    }

    fn who(cx: &Cx) -> Result<&str> {
        headers(cx)
            .get("authorization")
            .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
            .ok_or_else(|| unauthorized().into())
    }

    #[route(GET "/user")]
    async fn user(cx: &Cx) -> Result<Json<Value>> {
        Ok(Json(json!({ "login": who(cx)? })))
    }

    #[route(GET "/user/installations")]
    async fn installations(cx: &Cx) -> Result<Json<Value>> {
        Ok(Json(match who(cx)? {
            "stranger" => json!({ "installations": [] }),
            "suspended" => {
                json!({ "installations": [{ "id": 3, "suspended_at": "2026-01-01T00:00:00Z" }] })
            }
            _ => json!({ "installations": [
                { "id": 1, "suspended_at": null },
                { "id": 2, "suspended_at": null },
            ] }),
        }))
    }

    #[derive(Deserialize)]
    struct Paging {
        page: usize,
    }

    #[route(GET "/user/installations/{id}/repositories")]
    async fn repositories(cx: &Cx) -> Result<Json<Value>> {
        let writer = who(cx)? == "writer";
        let page = parse_query_params::<Paging>(cx)?.page;
        let repo = |push: bool| json!({ "full_name": format!("acme/{page}"), "permissions": { "pull": true, "push": push } });
        let repositories = match (path_param_segment(cx, "id"), page) {
            ("1", _) => vec![repo(false)],
            ("2", 1) => vec![repo(false); PAGE_SIZE],
            ("2", 2) => vec![repo(writer)],
            _ => vec![repo(true)],
        };
        Ok(Json(json!({ "repositories": repositories })))
    }

    async fn stand_in() -> GitHub {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::builder()
            .route(access_token)
            .route(user)
            .route(installations)
            .route(repositories)
            .build();
        tokio::spawn(topcoat::serve(listener, router));
        GitHub {
            site: url.clone(),
            api: url,
            ..GitHub::new("id".to_owned(), "secret".to_owned())
        }
    }

    #[tokio::test]
    async fn only_someone_with_write_access_where_the_app_is_installed_may_enter() {
        let github = stand_in().await;
        for (who, writes_to) in [
            ("writer", Some("acme/2")),
            ("reader", None),
            ("stranger", None),
            ("suspended", None),
        ] {
            let person = github
                .identify("http://localhost/callback", who)
                .await
                .unwrap();
            assert_eq!(person.login, who);
            assert_eq!(person.writes_to.as_deref(), writes_to, "{who}");
        }
    }

    #[tokio::test]
    async fn a_code_github_refuses_identifies_nobody() {
        let refused = stand_in()
            .await
            .identify("http://localhost/callback", "used")
            .await;
        assert!(refused.is_err());
    }
}
