use codehost::{Fake, FakePull, Repo};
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
        .seed_repo(repo, seed.paths)
        .map_err(topcoat::Error::from_anyhow)?;
    Ok("seeded")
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
