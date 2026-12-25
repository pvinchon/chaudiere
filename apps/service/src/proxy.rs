use database::{Thread, ThreadState};
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        Body,
        error::{internal_server_error, unauthorized},
        request::{Bytes, headers, method, uri},
        response::Response,
        route,
    },
};

use crate::sign_in::Public;

pub enum Credential {
    ApiKey(String),
    Subscription(String),
    Missing,
}

impl Credential {
    pub fn from_env() -> Self {
        let set = |name| {
            std::env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        match (set("CLAUDE_CODE_OAUTH_TOKEN"), set("ANTHROPIC_API_KEY")) {
            (Some(token), _) => Credential::Subscription(token),
            (None, Some(key)) => Credential::ApiKey(key),
            (None, None) => Credential::Missing,
        }
    }
}

pub struct Upstream {
    pub url: String,
    pub credential: Credential,
    pub client: reqwest::Client,
}

const SUBSCRIPTION_BETA: &str = "oauth-2025-04-20";

pub const PREFIX: &str = "/proxy/anthropic";

const FORWARDED: [&str; 3] = ["content-type", "anthropic-version", "x-fake-agent-token"];

pub async fn calling_thread(cx: &Cx) -> Result<Thread> {
    let token = headers(cx)
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let running = Thread::filter_by_token(token)
        .exec(&mut crate::db(cx))
        .await?
        .into_iter()
        .find(|thread| thread.state == ThreadState::Running && !thread.token.is_empty());
    Ok(running.ok_or_else(unauthorized)?)
}

#[route(POST "/proxy/anthropic/{*rest}", with(Public))]
async fn forward(cx: &Cx, body: Bytes) -> Result<Response> {
    let token = calling_thread(cx).await?.token;
    context::<crate::agents::Agents>(cx).heartbeat(&token).await;
    let upstream = context::<Upstream>(cx);
    let path = uri(cx)
        .path_and_query()
        .map(|path| path.as_str())
        .unwrap_or_default()
        .trim_start_matches(PREFIX);
    let mut request = upstream
        .client
        .request(method(cx).clone(), format!("{}{path}", upstream.url))
        .body(body);
    let beta = headers(cx)
        .get("anthropic-beta")
        .and_then(|value| value.to_str().ok());
    request = match &upstream.credential {
        Credential::ApiKey(key) => {
            if let Some(beta) = beta {
                request = request.header("anthropic-beta", beta);
            }
            request.header("x-api-key", key)
        }
        Credential::Subscription(token) => {
            let beta = match beta {
                Some(beta) => format!("{beta},{SUBSCRIPTION_BETA}"),
                None => SUBSCRIPTION_BETA.to_owned(),
            };
            request.bearer_auth(token).header("anthropic-beta", beta)
        }
        Credential::Missing => {
            return Err(internal_server_error(std::io::Error::other(
                "neither CLAUDE_CODE_OAUTH_TOKEN nor ANTHROPIC_API_KEY is set",
            ))
            .into());
        }
    };
    for name in FORWARDED {
        if let Some(value) = headers(cx).get(name) {
            request = request.header(name, value);
        }
    }
    let response = request.send().await.map_err(internal_server_error)?;
    let mut forwarded = Response::builder().status(response.status());
    if let Some(kind) = response.headers().get("content-type") {
        forwarded = forwarded.header("content-type", kind);
    }
    let body = Body::new(Response::from(response).into_body());
    Ok(forwarded.body(body).map_err(internal_server_error)?)
}
