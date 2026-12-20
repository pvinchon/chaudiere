use codehost::github_webhook;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        Router,
        error::{bad_request, unauthorized},
        request::{Bytes, headers},
        route,
    },
};

use crate::{
    agents::Agents,
    inbox::{self, Receipt},
};

pub struct WebhookSecret(pub String);

pub fn router(agents: Agents, secret: WebhookSecret) -> Router {
    Router::builder()
        .route(github)
        .with(agents)
        .with(secret)
        .build()
}

fn header<'a>(cx: &'a Cx, name: &str) -> Option<&'a str> {
    headers(cx).get(name).and_then(|value| value.to_str().ok())
}

#[route(POST "/webhooks/github")]
async fn github(cx: &Cx, body: Bytes) -> Result<&'static str> {
    let secret = &context::<WebhookSecret>(cx).0;
    let signature = header(cx, "x-hub-signature-256").unwrap_or_default();
    if !github_webhook::signature_is_valid(secret, &body, signature) {
        return Err(unauthorized().into());
    }
    let delivery = header(cx, "x-github-delivery").ok_or_else(|| bad_request("no delivery id"))?;
    let event = header(cx, "x-github-event").ok_or_else(|| bad_request("no event name"))?;
    let agents = context::<Agents>(cx);
    let ci =
        github_webhook::parse_ci(event, &body).map_err(|error| bad_request(error.to_string()))?;
    let mut target = None;
    let receipt = match ci {
        Some(ci) => inbox::receive_ci(&agents.db, delivery, ci).await?,
        None => {
            let change = github_webhook::parse(event, &body)
                .map_err(|error| bad_request(error.to_string()))?;
            let incoming = inbox::incoming(agents, change.as_ref())
                .await
                .map_err(topcoat::Error::from_anyhow)?;
            let merged = github_webhook::parse_merge(event, &body)
                .map_err(|error| bad_request(error.to_string()))?;
            let bot = agents.bot_login();
            target = change
                .as_ref()
                .map(|change| (change.issue().repo.clone(), change.target()));
            inbox::receive(&agents.db, &bot, incoming, delivery, event, change, merged).await?
        }
    };
    match receipt {
        Receipt::Stored { read } => {
            if read
                && let Some((repo, target)) = &target
                && let Err(error) = agents.code_host.react(repo, target).await
            {
                eprintln!(
                    "could not react to {target:?} in {}: {error:#}",
                    repo.full_name()
                );
            }
            agents.kick();
            Ok("stored")
        }
        Receipt::Duplicate => Ok("duplicate"),
    }
}
