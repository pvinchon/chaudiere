use database::{Task, TaskState};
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

pub struct Upstream {
    pub url: String,
    pub key: Option<String>,
    pub client: reqwest::Client,
}

pub const PREFIX: &str = "/proxy/anthropic";

const FORWARDED: [&str; 4] = [
    "content-type",
    "anthropic-version",
    "anthropic-beta",
    "x-fake-agent-token",
];

#[route(POST "/proxy/anthropic/{*rest}")]
async fn forward(cx: &Cx, body: Bytes) -> Result<Response> {
    let token = headers(cx)
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let running = !token.is_empty()
        && Task::filter_by_token(token)
            .exec(&mut crate::db(cx))
            .await?
            .iter()
            .any(|task| task.state == TaskState::Running);
    if !running {
        return Err(unauthorized().into());
    }
    let upstream = context::<Upstream>(cx);
    let Some(key) = &upstream.key else {
        return Err(
            internal_server_error(std::io::Error::other("ANTHROPIC_API_KEY is not set")).into(),
        );
    };
    let path = uri(cx)
        .path_and_query()
        .map(|path| path.as_str())
        .unwrap_or_default()
        .trim_start_matches(PREFIX);
    let mut request = upstream
        .client
        .request(method(cx).clone(), format!("{}{path}", upstream.url))
        .header("x-api-key", key)
        .body(body);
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
