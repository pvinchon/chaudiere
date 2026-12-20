use codehost::{Fake, FakePull, Repo};
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, try_context},
    router::{content::Json, error::RouterErrorExt, route},
};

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

#[route(POST "/_fake/repos")]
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

#[route(GET "/_fake/pulls")]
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

#[route(POST "/_fake/pulls")]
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

#[route(POST "/_fake/push")]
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

#[route(POST "/_fake/merge")]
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

#[route(GET "/_fake/labels")]
async fn labels(cx: &Cx) -> Result<Json<Vec<String>>> {
    Ok(Json(fake(cx)?.labels()))
}

#[route(GET "/_fake/reactions")]
async fn reactions(cx: &Cx) -> Result<Json<Vec<String>>> {
    Ok(Json(fake(cx)?.reactions()))
}

#[route(GET "/_fake/closed")]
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

#[route(POST "/_fake/ci")]
async fn fail_ci(cx: &Cx, Json(fail): Json<FailCi>) -> Result<&'static str> {
    let repo = Repo {
        owner: fail.owner,
        name: fail.name,
    };
    fake(cx)?.fail_ci(&repo, &fail.branch, &fail.log);
    Ok("failed")
}
