#![recursion_limit = "256"]

mod admin;
mod agents;
mod dashboard;
mod fake;
mod inbox;
mod issues;
mod metrics;
mod proxy;
mod public_address;
mod redeliveries;
mod settings;
mod sign_in;
mod sync;
mod threads;
mod timeline;
mod webhooks;
mod workers;

use std::path::PathBuf;

use agents::{AgentCli, Agents};
use codehost::{CodeHost, Fake, GitHub, Tracker};
use database::Db;
use sign_in::{Provider, RouterBuilderSignInExt, SignIn};
use topcoat::context::{Cx, context};

#[tokio::main]
async fn main() {
    let db = database::connect(&required("DATABASE_URL"))
        .await
        .expect("cannot connect to DATABASE_URL");
    let data = std::env::var("DATA_DIR").map_or_else(
        |_| std::env::temp_dir().join(format!("chaudiere-{}", std::process::id())),
        PathBuf::from,
    );
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_owned());
    let (tracker, code_host, provider, session_secret, fake) = match required("CODE_HOST").as_str()
    {
        "github" => {
            let provider = Provider::GitHub(sign_in::GitHub::new(
                required("GITHUB_APP_CLIENT_ID"),
                required("GITHUB_APP_CLIENT_SECRET"),
            ));
            let github = github();
            (
                Tracker::GitHub(github.clone()),
                CodeHost::GitHub(github),
                provider,
                session_secret(),
                None,
            )
        }
        "fake" => {
            let remotes = std::env::var("FAKE_REMOTES")
                .map_or_else(|_| data.join("fake-remotes"), PathBuf::from);
            let fake = Fake::new(remotes, format!("http://127.0.0.1:{port}"));
            (
                Tracker::Fake(fake.clone()),
                CodeHost::Fake(fake.clone()),
                Provider::Fake,
                "fake".to_owned(),
                Some(fake),
            )
        }
        other => panic!("CODE_HOST must be github or fake, not {other}"),
    };
    let agents = Agents {
        db: db.clone(),
        tracker,
        code_host: code_host.clone(),
        bot: required("GITHUB_APP_SLUG"),
        cli: AgentCli::Claude {
            command: std::env::var("AGENT_COMMAND").unwrap_or_else(|_| "claude".to_owned()),
            proxy_url: format!("http://127.0.0.1:{port}{}", proxy::PREFIX),
        },
        prompts: std::env::var("PROMPTS_DIR").map_or_else(
            |_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../prompts")),
            PathBuf::from,
        ),
        data,
        pool: std::sync::Arc::new(agents::Pool::from_env()),
        retry_cap: std::env::var("RETRY_CAP")
            .ok()
            .and_then(|cap| cap.parse().ok())
            .unwrap_or(3),
        dashboard_url: std::env::var("DASHBOARD_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}")),
    };
    let sign_in = SignIn::new(vec![provider], session_secret, &agents.dashboard_url);
    let secret = webhooks::WebhookSecret(required("GITHUB_WEBHOOK_SECRET"));
    let upstream = proxy::Upstream {
        url: std::env::var("ANTHROPIC_UPSTREAM")
            .unwrap_or_else(|_| "https://api.anthropic.com".to_owned()),
        credential: proxy::Credential::from_env(),
        client: reqwest::Client::builder()
            .read_timeout(std::time::Duration::from_secs(
                std::env::var("TIMING_CLAUDE_SILENCE_SECONDS")
                    .ok()
                    .and_then(|seconds| seconds.parse().ok())
                    .unwrap_or(180),
            ))
            .build()
            .expect("cannot build the client for Claude"),
    };
    let router = dashboard::router()
        .with(db)
        .with(code_host)
        .with(upstream)
        .with(agents.clone())
        .with(secret)
        .sign_in(sign_in);
    let router = match fake {
        Some(fake) => router.with(fake),
        None => router,
    };
    let worker = tokio::spawn(agents.clone().work());
    let syncer = tokio::spawn(agents.clone().keep_synced());
    let tunnel = std::env::var("TUNNEL").ok().filter(|url| !url.is_empty());
    let pointer = tokio::spawn(agents.clone().keep_webhook_pointed(tunnel));
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("cannot listen for SIGTERM");
    tokio::select! {
        served = topcoat::start(router.build()) => served.unwrap(),
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    worker.abort();
    syncer.abort();
    pointer.abort();
    let _ = worker.await;
    let _ = syncer.await;
    let _ = pointer.await;
    agents.shut_down().await;
}

fn github() -> GitHub {
    let app_id = required("GITHUB_APP_ID")
        .parse()
        .expect("GITHUB_APP_ID is a number");
    GitHub::new(app_id, &required("GITHUB_APP_PRIVATE_KEY")).expect("the GitHub App key is valid")
}

fn session_secret() -> String {
    let secret = required("SESSION_SECRET");
    assert!(
        secret.len() >= 32,
        "SESSION_SECRET must have at least 32 characters"
    );
    secret
}

pub fn db(cx: &Cx) -> Db {
    context::<Db>(cx).clone()
}

pub fn code_host(cx: &Cx) -> CodeHost {
    context::<CodeHost>(cx).clone()
}

fn required(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| panic!("{name} is not set"))
}
