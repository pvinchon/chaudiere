use database::{Comment, Event, StateChange, Step, Task, TaskState, Thread, ThreadKind};
use serde::Deserialize;
use topcoat::{
    Result,
    context::Cx,
    router::{page, parse_query_params},
    view::{View, view},
};

use crate::agents;

const FILTERS: [&str; 9] = [
    "all",
    "active",
    "waiting_on_user",
    "blocked",
    "blocked_by_screener",
    "crashed",
    "out_of_tokens",
    "cancelled",
    "done",
];

#[derive(Deserialize)]
struct Query {
    filter: Option<String>,
}

fn shown(task: &Task, filter: &str) -> bool {
    match filter {
        "all" => true,
        "active" => matches!(task.state, TaskState::Queued | TaskState::Running),
        name => task.state.name() == name,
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
    let filter = parse_query_params::<Query>(cx)
        .ok()
        .and_then(|query| query.filter)
        .filter(|filter| FILTERS.contains(&filter.as_str()))
        .unwrap_or_else(|| "all".to_owned());
    let mut all = Thread::all().exec(&mut db).await?;
    all.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    let mut comments = Comment::all().exec(&mut db).await?;
    comments.sort_by_key(|comment| comment.created_at);
    let tasks = Task::all().exec(&mut db).await?;
    let visible: std::collections::HashSet<String> = all
        .iter()
        .filter(|thread| {
            filter == "all"
                || tasks
                    .iter()
                    .any(|task| task.thread_id == thread.id && shown(task, &filter))
        })
        .map(|thread| thread.id.clone())
        .collect();
    let mut changes = StateChange::all().exec(&mut db).await?;
    changes.sort_by_key(|change| change.id);
    let mut steps = Step::all().exec(&mut db).await?;
    steps.sort_by_key(|step| step.id);
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Threads"</h1>
            <nav class="mt-4 flex flex-wrap gap-3 text-sm">
                for name in FILTERS {
                    <a
                        data-filter=(name)
                        aria-current=(if name == filter { "page" } else { "false" })
                        class=(if name == filter {
                            "font-medium"
                        } else {
                            "text-stone-500 underline"
                        })
                        href=(format!("/threads?filter={name}"))
                    >
                        (name.replace('_', " "))
                    </a>
                }
            </nav>
            if visible.is_empty() {
                <p class="mt-4 text-stone-600">"No issue or pull request seen yet."</p>
            }
            <ul class="mt-6 space-y-6">
                for thread in all.iter().filter(|thread| visible.contains(&thread.id)) {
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
                                    class="flex items-center gap-2 rounded bg-stone-100 px-2 py-0.5"
                                    data-task=(task.id)
                                    data-state=(task.state.name())
                                    data-stage=(&task.stage)
                                    data-steps=(steps
                                        .iter()
                                        .filter(|step| step.task_id == task.id)
                                        .count())
                                    title=(task.error.as_deref().unwrap_or_default())
                                >
                                    <span>(task.state.label())</span>
                                    <span class="text-stone-500">(&task.stage)</span>
                                    if let Some(pull) = task.pull {
                                        if let Some(pull) = all
                                            .iter()
                                            .find(
                                                |other| other.repo == thread.repo && other.number == pull,
                                            ) {
                                            <a
                                                class="underline"
                                                data-pull=(pull.number)
                                                href=(&pull.url)
                                            >
                                                (format!("PR #{}", pull.number))
                                            </a>
                                        }
                                    }
                                    for action in crate::admin::actions(task.state) {
                                        <form
                                            method="post"
                                            action=(format!("/tasks/{}/{action}", task.id))
                                        >
                                            <button class="underline capitalize">(action)</button>
                                        </form>
                                    }
                                </li>
                            }
                        </ul>
                        for task in tasks
                            .iter()
                            .filter(|task| task.thread_id == thread.id) {
                            <ol
                                class="mt-1 flex flex-wrap gap-1 text-xs text-stone-500"
                            >
                                for (at, change) in changes
                                    .iter()
                                    .filter(|change| change.task_id == task.id)
                                    .enumerate()
                                    .filter(
                                        |(at, change)| {
                                            *at == 0
                                                || !matches!(
                                                    change.state,
                                                    TaskState::Queued | TaskState::Running,
                                                )
                                        },
                                    ) {
                                    <li data-history=(change.state.name()) data-at=(at)>
                                        (format!(
                                            "{} at {}",
                                            change.state.label(),
                                            change.at.strftime("%H:%M:%S"),
                                        ))
                                    </li>
                                }
                            </ol>
                            <ol
                                class="mt-1 flex flex-wrap gap-1 text-xs text-stone-500"
                            >
                                for step in steps
                                    .iter()
                                    .filter(|step| step.task_id == task.id) {
                                    <li
                                        data-step=(&step.agent)
                                        title=(step.outcome.as_deref().unwrap_or("running"))
                                    >
                                        (&step.agent)
                                    </li>
                                }
                            </ol>
                            <ol class="mt-1 list-decimal pl-8 text-sm">
                                for (at, part) in agents::plan_of(task)
                                    .into_iter()
                                    .enumerate() {
                                    <li
                                        data-part=(at + 1)
                                        data-merged=(if task.state == TaskState::Done
                                            || (at as i64) < task.part {
                                            "true"
                                        } else {
                                            "false"
                                        })
                                        class=(if (at as i64) == task.part
                                            && task.state != TaskState::Done {
                                            "font-medium"
                                        } else {
                                            "text-stone-500"
                                        })
                                    >
                                        (part)
                                    </li>
                                }
                            </ol>
                        }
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
