use codehost::{Fake, Repo};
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
    fake(cx)?.seed_repo(repo, seed.paths);
    Ok("seeded")
}
