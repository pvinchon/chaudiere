mod admin;
mod agents;
mod dashboard;
mod fake;
mod inbox;
mod issues;
mod metrics;
mod proxy;
mod threads;
mod timeline;
mod webhooks;
mod workers;

use std::path::PathBuf;

use agents::Agents;
use codehost::{CodeHost, Fake, GitHub};
use database::Db;
use topcoat::context::{Cx, context};

#[tokio::main]
async fn main() {
    let db = database::connect(&required("DATABASE_URL"))
        .await
        .expect("cannot connect to DATABASE_URL");
    let webhook_port: u16 = std::env::var("WEBHOOK_PORT")
        .unwrap_or_else(|_| "0".to_owned())
        .parse()
        .expect("WEBHOOK_PORT is a port number");
    let webhook_listener = tokio::net::TcpListener::bind(("127.0.0.1", webhook_port))
        .await
        .expect("cannot bind the webhook port");
    println!(
        "webhooks on http://{}",
        webhook_listener.local_addr().unwrap()
    );
    let data = std::env::var("DATA_DIR").map_or_else(
        |_| std::env::temp_dir().join(format!("chaudiere-{}", std::process::id())),
        PathBuf::from,
    );
    let (code_host, fake) = match required("CODE_HOST").as_str() {
        "github" => (CodeHost::GitHub(github()), None),
        "fake" => {
            let remotes = std::env::var("FAKE_REMOTES")
                .map_or_else(|_| data.join("fake-remotes"), PathBuf::from);
            let fake = Fake::new(remotes);
            (CodeHost::Fake(fake.clone()), Some(fake))
        }
        other => panic!("CODE_HOST must be github or fake, not {other}"),
    };
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_owned());
    let agents = Agents {
        db: db.clone(),
        code_host: code_host.clone(),
        bot: required("GITHUB_APP_SLUG"),
        command: std::env::var("AGENT_COMMAND").unwrap_or_else(|_| "claude".to_owned()),
        proxy_url: format!("http://127.0.0.1:{port}{}", proxy::PREFIX),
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
    let secret = webhooks::WebhookSecret(required("GITHUB_WEBHOOK_SECRET"));
    tokio::spawn(topcoat::serve(
        webhook_listener,
        webhooks::router(agents.clone(), secret),
    ));
    let upstream = proxy::Upstream {
        url: std::env::var("ANTHROPIC_UPSTREAM")
            .unwrap_or_else(|_| "https://api.anthropic.com".to_owned()),
        credential: proxy::Credential::from_env(),
        client: reqwest::Client::new(),
    };
    let router = dashboard::router()
        .with(db)
        .with(code_host)
        .with(upstream)
        .with(agents.clone());
    let router = match fake {
        Some(fake) => router.with(fake),
        None => router,
    };
    let worker = tokio::spawn(agents.clone().work());
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("cannot listen for SIGTERM");
    tokio::select! {
        served = topcoat::start(router.build()) => served.unwrap(),
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    worker.abort();
    let _ = worker.await;
    agents.shut_down().await;
}

fn github() -> GitHub {
    let app_id = required("GITHUB_APP_ID")
        .parse()
        .expect("GITHUB_APP_ID is a number");
    GitHub::new(app_id, &required("GITHUB_APP_PRIVATE_KEY")).expect("the GitHub App key is valid")
}

pub fn db(cx: &Cx) -> Db {
    context::<Db>(cx).clone()
}

pub fn code_host(cx: &Cx) -> CodeHost {
    context::<CodeHost>(cx).clone()
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}
