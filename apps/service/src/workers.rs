use database::{Instance, Task, TaskState, Thread};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    router::page,
    view::{View, view},
};

use crate::agents::Agents;

struct Busy {
    task: i64,
    thread: String,
    thread_url: String,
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
    let mut tasks = Task::all().exec(&mut db).await?;
    tasks.sort_by_key(|task| task.updated_at);
    let threads = Thread::all().exec(&mut db).await?;
    let url = |id: &str| {
        threads
            .iter()
            .find(|thread| thread.id == id)
            .map(|thread| thread.url.clone())
            .unwrap_or_default()
    };
    let rows: Vec<(String, i64, Vec<Busy>)> = instances
        .iter()
        .map(|instance| {
            let running = tasks
                .iter()
                .filter(|task| {
                    task.state == TaskState::Running
                        && task.lease_owner.as_deref() == Some(instance.id.as_str())
                })
                .map(|task| {
                    let pull = task
                        .pull
                        .and_then(|pull| {
                            let repo = task.thread_id.rsplit_once('#')?.0;
                            Some(url(&format!("{repo}#{pull}")))
                        })
                        .unwrap_or_default();
                    Busy {
                        task: task.id,
                        thread: task.thread_id.clone(),
                        thread_url: url(&task.thread_id),
                        pull_url: pull,
                    }
                })
                .collect();
            (instance.id.clone(), instance.workers, running)
        })
        .collect();
    let queued: Vec<(i64, String, String)> = tasks
        .iter()
        .filter(|task| task.state == TaskState::Queued)
        .map(|task| (task.id, task.thread_id.clone(), url(&task.thread_id)))
        .collect();
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Workers"</h1>
            for (instance, workers, running) in rows {
                <section class="mt-6" data-instance=(&instance)>
                    <h2 class="font-medium">(&instance)</h2>
                    <ul class="mt-2 space-y-1 text-sm">
                        for busy in &running {
                            <li data-worker=(busy.task) data-thread=(&busy.thread)>
                                <a class="underline" href=(&busy.thread_url)>
                                    (&busy.thread)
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
                    for (task, thread, thread_url) in &queued {
                        <li data-queued=(*task) data-thread=(thread)>
                            <a class="underline" href=(thread_url)>(thread)</a>
                        </li>
                    }
                </ul>
            </section>
        </main>
    })
}
