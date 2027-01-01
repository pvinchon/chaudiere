use codehost::{Fake, FakeDelivery, FakePull, Outage, Past, Repo};
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, try_context},
    router::{content::Json, error::RouterErrorExt, page, parse_query_params, route},
    view::{View, view},
};

use crate::sign_in::Public;

#[derive(Deserialize)]
struct SeedRepo {
    owner: String,
    name: String,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    private: bool,
}

fn fake(cx: &Cx) -> Result<&Fake> {
    Ok(try_context::<Fake>(cx).ok_or_not_found()?)
}

#[route(POST "/_fake/repos", with(Public))]
async fn seed_repo(cx: &Cx, Json(seed): Json<SeedRepo>) -> Result<&'static str> {
    let repo = Repo {
        owner: seed.owner,
        name: seed.name,
    };
    fake(cx)?
        .seed_repo(repo, seed.paths, seed.description, seed.private)
        .map_err(topcoat::Error::from_anyhow)?;
    Ok("seeded")
}

#[derive(Deserialize)]
struct Visibility {
    owner: String,
    name: String,
    private: bool,
}

#[route(POST "/_fake/visibility", with(Public))]
async fn set_private(cx: &Cx, Json(set): Json<Visibility>) -> Result<&'static str> {
    let repo = Repo {
        owner: set.owner,
        name: set.name,
    };
    fake(cx)?.set_private(&repo, set.private);
    Ok("set")
}

#[route(GET "/_fake/pulls", with(Public))]
async fn pulls(cx: &Cx) -> Result<Json<Vec<FakePull>>> {
    Ok(Json(fake(cx)?.pulls()))
}

#[derive(Deserialize)]
struct SeedPull {
    owner: String,
    name: String,
    head: String,
    title: String,
    files: std::collections::BTreeMap<String, String>,
}

#[route(POST "/_fake/pulls", with(Public))]
async fn seed_pull(cx: &Cx, Json(seed): Json<SeedPull>) -> Result<Json<u64>> {
    let repo = Repo {
        owner: seed.owner,
        name: seed.name,
    };
    let files: Vec<(String, String)> = seed.files.into_iter().collect();
    let pull = fake(cx)?
        .seed_pull(&repo, &seed.head, &seed.title, &files)
        .map_err(topcoat::Error::from_anyhow)?;
    Ok(Json(pull.number))
}

#[derive(Deserialize)]
struct Push {
    owner: String,
    name: String,
    branch: String,
    files: std::collections::BTreeMap<String, String>,
}

#[route(POST "/_fake/push", with(Public))]
async fn push(cx: &Cx, Json(push): Json<Push>) -> Result<&'static str> {
    let repo = Repo {
        owner: push.owner,
        name: push.name,
    };
    let files: Vec<(String, String)> = push.files.into_iter().collect();
    fake(cx)?
        .push(&repo, &push.branch, &files)
        .map_err(topcoat::Error::from_anyhow)?;
    Ok("pushed")
}

#[derive(Deserialize)]
struct Merge {
    owner: String,
    name: String,
    number: u64,
}

#[route(POST "/_fake/merge", with(Public))]
async fn merge(cx: &Cx, Json(merge): Json<Merge>) -> Result<&'static str> {
    let repo = Repo {
        owner: merge.owner,
        name: merge.name,
    };
    fake(cx)?
        .merge(&repo, merge.number)
        .map_err(topcoat::Error::from_anyhow)?;
    Ok("merged")
}

#[route(GET "/_fake/labels", with(Public))]
async fn labels(cx: &Cx) -> Result<Json<Vec<String>>> {
    Ok(Json(fake(cx)?.labels()))
}

#[route(GET "/_fake/webhook", with(Public))]
async fn webhook(cx: &Cx) -> Result<Json<Option<String>>> {
    Ok(Json(fake(cx)?.webhook()))
}

#[route(POST "/_fake/deliveries", with(Public))]
async fn log_delivery(cx: &Cx, Json(delivery): Json<FakeDelivery>) -> Result<&'static str> {
    fake(cx)?.log_delivery(delivery);
    Ok("logged")
}

#[route(GET "/_fake/deliveries", with(Public))]
async fn deliveries(cx: &Cx) -> Result<Json<Vec<FakeDelivery>>> {
    Ok(Json(fake(cx)?.deliveries()))
}

#[route(GET "/_fake/reactions", with(Public))]
async fn reactions(cx: &Cx) -> Result<Json<Vec<String>>> {
    Ok(Json(fake(cx)?.reactions()))
}

#[route(GET "/_fake/closed", with(Public))]
async fn closed(cx: &Cx) -> Result<Json<Vec<String>>> {
    Ok(Json(fake(cx)?.closed()))
}

#[derive(Deserialize)]
struct FailCi {
    owner: String,
    name: String,
    branch: String,
    log: String,
}

#[route(POST "/_fake/ci", with(Public))]
async fn fail_ci(cx: &Cx, Json(fail): Json<FailCi>) -> Result<&'static str> {
    let repo = Repo {
        owner: fail.owner,
        name: fail.name,
    };
    fake(cx)?.fail_ci(&repo, &fail.branch, &fail.log);
    Ok("failed")
}

#[derive(Deserialize)]
struct Written {
    owner: String,
    name: String,
    past: Past,
}

#[route(POST "/_fake/past", with(Public))]
async fn write(cx: &Cx, Json(written): Json<Written>) -> Result<&'static str> {
    let repo = Repo {
        owner: written.owner,
        name: written.name,
    };
    fake(cx)?.write(repo, written.past);
    Ok("written")
}

#[derive(Deserialize)]
struct Deleted {
    comment: String,
}

#[route(POST "/_fake/delete", with(Public))]
async fn delete(cx: &Cx, Json(deleted): Json<Deleted>) -> Result<&'static str> {
    fake(cx)?.delete_comment(&deleted.comment);
    Ok("deleted")
}

#[derive(Deserialize)]
struct Failing {
    failing: bool,
}

#[route(POST "/_fake/fail-history", with(Public))]
async fn fail_history(cx: &Cx, Json(set): Json<Failing>) -> Result<&'static str> {
    fake(cx)?.fail_history(set.failing);
    Ok("set")
}

#[route(POST "/_fake/outage", with(Public))]
async fn break_call(cx: &Cx, Json(outage): Json<Outage>) -> Result<&'static str> {
    fake(cx)?.break_call(outage);
    Ok("set")
}

#[derive(Deserialize)]
struct Asked {
    state: String,
}

#[page("/_fake/sign-in", with(Public))]
async fn sign_in(cx: &Cx) -> Result<impl View> {
    fake(cx)?;
    let state = parse_query_params::<Asked>(cx)?.state;
    Ok(view! {
        <main class="mx-auto flex max-w-sm flex-col gap-3 px-4 pt-24">
            <h1 class="text-2xl font-semibold tracking-tight">"Fake sign-in"</h1>
            for who in ["writer", "reader"] {
                <a
                    class="text-[#0066ff] hover:underline"
                    href=(format!("/sign-in/fake/callback?code={who}&state={state}"))
                >
                    (format!("Continue as a {who}"))
                </a>
            }
        </main>
    })
}
