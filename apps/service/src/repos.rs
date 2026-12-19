use codehost::{Check, Repo, checks};
use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, view},
};

struct RepoHealth {
    repo: Repo,
    missing: Vec<Check>,
}

async fn health(cx: &Cx) -> anyhow::Result<Vec<RepoHealth>> {
    let code_host = crate::code_host(cx);
    let mut report = Vec::new();
    for repo in code_host.repos().await? {
        let paths = code_host.paths(&repo).await?;
        let missing = checks(&paths)
            .into_iter()
            .filter(|check| !check.present)
            .collect();
        report.push(RepoHealth { repo, missing });
    }
    Ok(report)
}

#[page("/repos")]
async fn repos(cx: &Cx) -> Result<impl View> {
    let report = health(cx).await.map_err(topcoat::Error::from_anyhow)?;
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Repo health"</h1>
            if report.is_empty() {
                <p class="mt-4 text-stone-600">"The app cannot see any repo yet."</p>
            }
            <ul class="mt-6 divide-y divide-stone-200">
                for entry in &report {
                    <li class="py-4" data-repo=(entry.repo.full_name())>
                        <div class="flex items-center justify-between">
                            <span class="font-medium">(entry.repo.full_name())</span>
                            if entry.missing.is_empty() {
                                <span class="text-green-700">"Ready"</span>
                            } else {
                                <span class="text-amber-700">"Not ready"</span>
                            }
                        </div>
                        <ul class="mt-2 text-sm text-stone-600">
                            for check in &entry.missing {
                                <li>
                                    "Missing "
                                    (check.name)
                                    ": "
                                    (check.expected)
                                </li>
                            }
                        </ul>
                    </li>
                }
            </ul>
        </main>
    })
}
