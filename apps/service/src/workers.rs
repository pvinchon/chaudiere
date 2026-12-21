use database::{Instance, Issue, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::page,
    view::{View, view},
};

use crate::{agents::Agents, dashboard::heading};

struct Busy {
    thread: i64,
    issue: String,
    issue_url: String,
    pull_url: String,
    lease: String,
}

#[page("/workers")]
async fn workers(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let lease = context::<Agents>(cx).pool.lease;
    let now = Timestamp::now();
    let alive_since = now - lease;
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
                        lease: thread.lease_until.map_or_else(String::new, |until| {
                            format!("{}s left", (until - now).get_seconds().max(0))
                        }),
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
    let head = "px-4 py-3 font-semibold";
    Ok(view! {
        <main class="px-4 pb-16 pt-8">
            heading(title: "Workers", count: Some(rows.len()))
            for (instance, workers, running) in rows {
                <section class="mb-10" data-instance=(&instance)>
                    <h2 class="mb-2 font-mono text-xs text-[#6b7280]">(&instance)</h2>
                    <table class="w-full border-collapse text-left">
                        <thead>
                            <tr class="text-xs uppercase tracking-wider text-[#6b7280]">
                                <th class=(head)>"Slot"</th>
                                <th class=(head)>"Working on"</th>
                                <th class=(head)>"Lease"</th>
                            </tr>
                        </thead>
                        <tbody>
                            for busy in &running {
                                <tr
                                    class="h-12 hover:bg-[#f9fafb]"
                                    data-worker=(busy.thread)
                                    data-issue=(&busy.issue)
                                >
                                    <td class="px-4 py-3">"Busy"</td>
                                    <td class="px-4 py-3">
                                        <a
                                            class="text-[#0066ff] hover:underline"
                                            href=(&busy.issue_url)
                                        >
                                            (&busy.issue)
                                        </a>
                                        if !busy.pull_url.is_empty() {
                                            " "
                                            <a
                                                class="text-[#0066ff] hover:underline"
                                                href=(&busy.pull_url)
                                            >
                                                "PR"
                                            </a>
                                        }
                                    </td>
                                    <td class="px-4 py-3 text-[#6b7280]">(&busy.lease)</td>
                                </tr>
                            }
                            for _ in running.len()..(workers as usize) {
                                <tr class="h-12 text-[#6b7280]" data-idle="true">
                                    <td class="px-4 py-3">"Idle"</td>
                                    <td class="px-4 py-3"></td>
                                    <td class="px-4 py-3"></td>
                                </tr>
                            }
                        </tbody>
                    </table>
                </section>
            }
            <h2 class="mb-2 text-lg font-semibold">"Queued"</h2>
            <table class="w-full border-collapse text-left">
                <tbody>
                    for (thread, issue, issue_url) in &queued {
                        <tr
                            class="h-12 hover:bg-[#f9fafb]"
                            data-queued=(*thread)
                            data-issue=(issue)
                        >
                            <td class="px-4 py-3">
                                <a class="text-[#0066ff] hover:underline" href=(issue_url)>
                                    (issue)
                                </a>
                            </td>
                        </tr>
                    }
                </tbody>
            </table>
            if queued.is_empty() {
                <p class="py-4 text-[#6b7280]">"Nothing queued."</p>
            }
        </main>
    })
}
