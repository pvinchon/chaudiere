use database::{Comment, Event, Task, TaskState, Thread, ThreadKind};
use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, view},
};

fn state(state: TaskState) -> &'static str {
    match state {
        TaskState::Queued => "queued",
        TaskState::Running => "running",
        TaskState::Done => "done",
        TaskState::Crashed => "crashed",
    }
}

fn label(kind: ThreadKind) -> &'static str {
    match kind {
        ThreadKind::Issue => "Issue",
        ThreadKind::PullRequest => "Pull request",
    }
}

#[page("/threads")]
async fn threads(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let mut threads = Thread::all().exec(&mut db).await?;
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    let mut comments = Comment::all().exec(&mut db).await?;
    comments.sort_by_key(|comment| comment.created_at);
    let mut tasks = Task::all().exec(&mut db).await?;
    tasks.sort_by_key(|task| task.created_at);
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Threads"</h1>
            if threads.is_empty() {
                <p class="mt-4 text-stone-600">"No issue or pull request seen yet."</p>
            }
            <ul class="mt-6 space-y-6">
                for thread in &threads {
                    <li data-thread=(&thread.id)>
                        <div class="flex items-baseline gap-3">
                            <span class="text-xs uppercase text-stone-500">
                                (label(thread.kind))
                            </span>
                            <a class="font-medium" href=(&thread.url)>
                                (&thread.title)
                            </a>
                            <span class="text-sm text-stone-500">(&thread.id)</span>
                            if thread.open {
                                <span class="text-sm text-green-700">"Open"</span>
                            } else {
                                <span class="text-sm text-stone-500">"Closed"</span>
                            }
                        </div>
                        <ul class="mt-2 flex gap-2 text-xs">
                            for task in tasks
                                .iter()
                                .filter(|task| task.thread_id == thread.id) {
                                <li
                                    class="rounded bg-stone-100 px-2 py-0.5"
                                    data-task=(task.id)
                                    data-state=(state(task.state))
                                    title=(task.error.as_deref().unwrap_or_default())
                                >
                                    (&task.agent)
                                    " "
                                    (state(task.state))
                                </li>
                            }
                        </ul>
                        <ul
                            class="mt-2 space-y-1 border-l border-stone-200 pl-4 text-sm"
                        >
                            for comment in comments
                                .iter()
                                .filter(|comment| comment.thread_id == thread.id) {
                                <li data-comment=(&comment.id)>
                                    <span class="font-medium">(&comment.author)</span>
                                    ": "
                                    (&comment.body)
                                </li>
                            }
                        </ul>
                    </li>
                }
            </ul>
        </main>
    })
}

#[page("/events")]
async fn events(cx: &Cx) -> Result<impl View> {
    let mut events = Event::all().exec(&mut crate::db(cx)).await?;
    events.sort_by_key(|event| std::cmp::Reverse(event.received_at));
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Events"</h1>
            <ul class="mt-6 divide-y divide-stone-200 text-sm">
                for event in &events {
                    <li
                        class="flex justify-between py-2"
                        data-delivery=(&event.delivery_id)
                    >
                        <span>(&event.kind)</span>
                        <span class="text-stone-500">(&event.delivery_id)</span>
                    </li>
                }
            </ul>
        </main>
    })
}
