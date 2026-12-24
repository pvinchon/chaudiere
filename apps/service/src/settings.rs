use database::Repo;
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{error::see_other, page, path_param_segment, route},
    view::{View, view},
};

use crate::{
    agents::Agents,
    dashboard::{ago, clock, heading, pill},
};

struct Row {
    repo: Repo,
    state: &'static str,
    shown: String,
}

fn row(repo: Repo, now: Timestamp) -> Row {
    let (state, shown) = if repo.is_syncing(now) {
        ("syncing", String::new())
    } else if let Some(error) = &repo.error {
        ("failed", format!("Trying again soon: {error}"))
    } else if repo.is_due() {
        ("waiting", String::new())
    } else {
        let at = repo.synced_at.map_or_else(String::new, |at| ago(at, now));
        ("synced", at)
    };
    Row { repo, state, shown }
}

#[page("/settings")]
async fn settings(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let now = Timestamp::now();
    let mut repos = Repo::all().exec(&mut db).await?;
    repos.sort_by(|a, b| a.name.cmp(&b.name));
    let rows: Vec<Row> = repos.into_iter().map(|repo| row(repo, now)).collect();
    let head = "px-4 py-3 font-semibold";
    Ok(view! {
        <main class="px-4 pb-16 pt-8">
            heading(title: "Repos", count: Some(rows.len()))
            <table class="w-full border-collapse text-left">
                <thead>
                    <tr class="text-xs uppercase tracking-wider text-[#6b7280]">
                        <th class=(head)>"Repo"</th>
                        <th class=(head)>"Status"</th>
                        <th class=(head)>"Issues and PRs"</th>
                    </tr>
                </thead>
                <tbody>
                    for Row { repo, state, shown } in &rows {
                        <tr
                            class="h-12 hover:bg-[#f9fafb]"
                            data-repo=(&repo.name)
                            data-sync=(*state)
                        >
                            <td class="px-4 py-3">(&repo.name)</td>
                            <td class="px-4 py-3">
                                <div class="flex items-center gap-3">
                                    pill(status: state)
                                    if matches!(*state, "synced" | "failed") {
                                        <form
                                            method="post"
                                            action=(format!("/settings/repos/{}/sync", repo.name))
                                        >
                                            <button
                                                aria-label=(format!("Sync {}", repo.name))
                                                class="text-xs text-[#6b7280] underline hover:text-[#0066ff]"
                                            >
                                                "sync"
                                            </button>
                                        </form>
                                    }
                                </div>
                            </td>
                            <td
                                class="px-4 py-3 text-[#6b7280]"
                                title=(repo.synced_at.map_or_else(String::new, clock))
                            >
                                (shown)
                                if repo.synced_from.is_none() {
                                    <span class="block text-xs">
                                        "Agents start on this repo once its first sync is done."
                                    </span>
                                }
                            </td>
                        </tr>
                    }
                </tbody>
            </table>
            if rows.is_empty() {
                <p class="py-4 text-[#6b7280]">
                    "The bot is not on any repo yet. Install its GitHub App on one."
                </p>
            }
        </main>
    })
}

#[route(POST "/settings/repos/{owner}/{name}/sync")]
async fn sync(cx: &Cx) -> Result<()> {
    let agents = context::<Agents>(cx);
    let repo = format!(
        "{}/{}",
        path_param_segment(cx, "owner"),
        path_param_segment(cx, "name")
    );
    database::request_sync(&agents.db, &repo).await?;
    agents.kick();
    Err(see_other("/settings").into())
}
