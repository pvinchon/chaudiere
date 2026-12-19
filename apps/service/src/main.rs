mod dashboard;
mod fake;
mod inbox;
mod repos;
mod threads;
mod webhooks;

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
    let secret = webhooks::WebhookSecret(required("GITHUB_WEBHOOK_SECRET"));
    tokio::spawn(topcoat::serve(
        webhook_listener,
        webhooks::router(db.clone(), secret),
    ));
    let router = dashboard::router().with(db);
    let router = match required("CODE_HOST").as_str() {
        "github" => router.with(CodeHost::GitHub(github())),
        "fake" => {
            let fake = Fake::default();
            router.with(CodeHost::Fake(fake.clone())).with(fake)
        }
        other => panic!("CODE_HOST must be github or fake, not {other}"),
    };
    topcoat::start(router.build()).await.unwrap();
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
