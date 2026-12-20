use database::{
    Comment, Delivery, Issue, IssueKind, StateChange, Status, Step, Thread, ThreadState,
};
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

fn shown(thread: &Thread, filter: &str) -> bool {
    match filter {
        "all" => true,
        "active" => matches!(thread.state, ThreadState::Queued | ThreadState::Running),
        name => thread.state.name() == name,
    }
}

fn label(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::Issue => "Issue",
        IssueKind::PullRequest => "Pull request",
    }
}

#[page("/issues")]
async fn issues(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let filter = parse_query_params::<Query>(cx)
        .ok()
        .and_then(|query| query.filter)
        .filter(|filter| FILTERS.contains(&filter.as_str()))
        .unwrap_or_else(|| "all".to_owned());
    let mut all = Issue::all().exec(&mut db).await?;
    all.sort_by_key(|issue| std::cmp::Reverse(issue.updated_at));
    let mut comments = Comment::all().exec(&mut db).await?;
    comments.sort_by_key(|comment| comment.created_at);
    let statuses: std::collections::HashSet<String> = Status::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|status| status.comment_id)
        .collect();
    let threads = Thread::all().exec(&mut db).await?;
    let visible: std::collections::HashSet<String> = all
        .iter()
        .filter(|issue| {
            filter == "all"
                || threads
                    .iter()
                    .any(|thread| thread.issue_id == issue.id && shown(thread, &filter))
        })
        .map(|issue| issue.id.clone())
        .collect();
    let mut changes = StateChange::all().exec(&mut db).await?;
    changes.sort_by_key(|change| change.id);
    let mut steps = Step::all().exec(&mut db).await?;
    steps.sort_by_key(|step| step.id);
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Issues"</h1>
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
                        href=(format!("/issues?filter={name}"))
                    >
                        (name.replace('_', " "))
                    </a>
                }
            </nav>
            if visible.is_empty() {
                <p class="mt-4 text-stone-600">"No issue or pull request seen yet."</p>
            }
            <ul class="mt-6 space-y-6">
                for issue in all.iter().filter(|issue| visible.contains(&issue.id)) {
                    <li data-issue=(&issue.id)>
                        <div class="flex items-baseline gap-3">
                            <span class="text-xs uppercase text-stone-500">
                                (label(issue.kind))
                            </span>
                            <a class="font-medium" href=(&issue.url)>(&issue.title)</a>
                            <span class="text-sm text-stone-500">(&issue.id)</span>
                            if issue.open {
                                <span class="text-sm text-green-700">"Open"</span>
                            } else {
                                <span class="text-sm text-stone-500">"Closed"</span>
                            }
                        </div>
                        <ul class="mt-2 flex gap-2 text-xs">
                            for thread in threads
                                .iter()
                                .filter(|thread| thread.issue_id == issue.id) {
                                <li
                                    class="flex items-center gap-2 rounded bg-stone-100 px-2 py-0.5"
                                    data-thread=(thread.id)
                                    data-state=(thread.state.name())
                                    data-stage=(&thread.stage)
                                    data-steps=(steps
                                        .iter()
                                        .filter(|step| step.thread_id == thread.id)
                                        .count())
                                    title=(thread.error.as_deref().unwrap_or_default())
                                >
                                    <span>(thread.state.label())</span>
                                    <span class="text-stone-500">(&thread.stage)</span>
                                    <a
                                        class="underline"
                                        data-timeline=(thread.id)
                                        href=(format!("/threads/{}", thread.id))
                                    >
                                        "timeline"
                                    </a>
                                    if let Some(pull) = thread.pull {
                                        if let Some(pull) = all
                                            .iter()
                                            .find(
                                                |other| other.repo == issue.repo && other.number == pull,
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
                                    for action in crate::admin::actions(thread.state) {
                                        <form
                                            method="post"
                                            action=(format!("/threads/{}/{action}", thread.id))
                                        >
                                            <button class="underline capitalize">(action)</button>
                                        </form>
                                    }
                                </li>
                            }
                        </ul>
                        for thread in threads
                            .iter()
                            .filter(|thread| thread.issue_id == issue.id) {
                            <ol
                                class="mt-1 flex flex-wrap gap-1 text-xs text-stone-500"
                            >
                                for (at, change) in changes
                                    .iter()
                                    .filter(|change| change.thread_id == thread.id)
                                    .enumerate()
                                    .filter(
                                        |(at, change)| {
                                            *at == 0
                                                || !matches!(
                                                    change.state,
                                                    ThreadState::Queued | ThreadState::Running,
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
                                    .filter(|step| step.thread_id == thread.id) {
                                    <li
                                        data-step=(&step.agent)
                                        title=(step.outcome.as_deref().unwrap_or("running"))
                                        data-summary=(step.summary.as_deref().unwrap_or(""))
                                    >
                                        (&step.agent)
                                    </li>
                                }
                            </ol>
                            <ol class="mt-1 list-decimal pl-8 text-sm">
                                for (at, part) in agents::plan_of(thread)
                                    .into_iter()
                                    .enumerate() {
                                    <li
                                        data-part=(at + 1)
                                        data-merged=(if thread.state == ThreadState::Done
                                            || (at as i64) < thread.part {
                                            "true"
                                        } else {
                                            "false"
                                        })
                                        class=(if (at as i64) == thread.part
                                            && thread.state != ThreadState::Done {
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
                                .filter(|comment| comment.issue_id == issue.id) {
                                <li
                                    data-comment=(&comment.id)
                                    data-status=(statuses.contains(&comment.id).to_string())
                                >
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

#[page("/deliveries")]
async fn deliveries(cx: &Cx) -> Result<impl View> {
    let mut deliveries = Delivery::all().exec(&mut crate::db(cx)).await?;
    deliveries.sort_by_key(|delivery| std::cmp::Reverse(delivery.received_at));
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Deliveries"</h1>
            <ul class="mt-6 divide-y divide-stone-200 text-sm">
                for delivery in &deliveries {
                    <li
                        class="flex justify-between py-2"
                        data-delivery=(&delivery.delivery_id)
                    >
                        <span>(&delivery.kind)</span>
                        <span class="text-stone-500">(&delivery.delivery_id)</span>
                    </li>
                }
            </ul>
        </main>
    })
}
