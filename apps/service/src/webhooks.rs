use std::sync::atomic::Ordering;

use codehost::github_webhook;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        error::{bad_request, unauthorized},
        request::{Bytes, headers},
        route,
    },
};

use crate::{
    agents::Agents,
    inbox::{self, Receipt, Source},
    sign_in::Public,
};

pub struct WebhookSecret(pub String);

fn header<'a>(cx: &'a Cx, name: &str) -> Option<&'a str> {
    headers(cx).get(name).and_then(|value| value.to_str().ok())
}

#[route(POST "/webhooks/github", with(Public))]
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
            let source = Source::Delivery {
                id: delivery,
                event,
            };
            inbox::receive(&agents.db, &bot, incoming, source, change, merged).await?
        }
    };
    match receipt {
        Receipt::Stored { read } => {
            if read && let Some((repo, target)) = &target {
                inbox::acknowledge(agents, repo, target).await;
            }
            if github_webhook::changes_repos(event) {
                agents.pool.relist.store(true, Ordering::Relaxed);
            }
            agents.kick();
            Ok("stored")
        }
        Receipt::Duplicate => Ok("duplicate"),
    }
}
