use database::{Instance, Issue, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::page,
    view::{View, view},
};

use crate::agents::Agents;

struct Busy {
    thread: i64,
    issue: String,
    issue_url: String,
    pull_url: String,
}

#[page("/workers")]
async fn workers(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let lease = context::<Agents>(cx).pool.lease;
    let alive_since = Timestamp::now() - lease;
    let mut instances: Vec<Instance> = Instance::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .filter(|instance| instance.seen_at > alive_since)
        .collect();
    instances.sort_by(|a, b| a.id.cmp(&b.id));
    let mut threads = Thread::all().exec(&mut db).await?;
    threads.sort_by_key(|thread| thread.updated_at);
    let issues = Issue::all().exec(&mut db).await?;
    let url = |id: &str| {
        issues
            .iter()
            .find(|issue| issue.id == id)
            .map(|issue| issue.url.clone())
            .unwrap_or_default()
    };
    let rows: Vec<(String, i64, Vec<Busy>)> = instances
        .iter()
        .map(|instance| {
            let running = threads
                .iter()
                .filter(|thread| {
                    thread.state == ThreadState::Running
                        && thread.lease_owner.as_deref() == Some(instance.id.as_str())
                })
                .map(|thread| {
                    let pull = thread
                        .pull
                        .and_then(|pull| {
                            let repo = thread.issue_id.rsplit_once('#')?.0;
                            Some(url(&format!("{repo}#{pull}")))
                        })
                        .unwrap_or_default();
                    Busy {
                        thread: thread.id,
                        issue: thread.issue_id.clone(),
                        issue_url: url(&thread.issue_id),
                        pull_url: pull,
                    }
                })
                .collect();
            (instance.id.clone(), instance.workers, running)
        })
        .collect();
    let queued: Vec<(i64, String, String)> = threads
        .iter()
        .filter(|thread| thread.state == ThreadState::Queued)
        .map(|thread| (thread.id, thread.issue_id.clone(), url(&thread.issue_id)))
        .collect();
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Workers"</h1>
            for (instance, workers, running) in rows {
                <section class="mt-6" data-instance=(&instance)>
                    <h2 class="font-medium">(&instance)</h2>
                    <ul class="mt-2 space-y-1 text-sm">
                        for busy in &running {
                            <li data-worker=(busy.thread) data-issue=(&busy.issue)>
                                <a class="underline" href=(&busy.issue_url)>
                                    (&busy.issue)
                                </a>
                                if !busy.pull_url.is_empty() {
                                    ", "
                                    <a class="underline" href=(&busy.pull_url)>"PR"</a>
                                }
                            </li>
                        }
                        for _ in running.len()..(workers as usize) {
                            <li class="text-stone-500" data-idle="true">"Idle"</li>
                        }
                    </ul>
                </section>
            }
            <section class="mt-6">
                <h2 class="font-medium">"Queued"</h2>
                <ul class="mt-2 space-y-1 text-sm">
                    for (thread, issue, issue_url) in &queued {
                        <li data-queued=(*thread) data-issue=(issue)>
                            <a class="underline" href=(issue_url)>(issue)</a>
                        </li>
                    }
                </ul>
            </section>
        </main>
    })
}
