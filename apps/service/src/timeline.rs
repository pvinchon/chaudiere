use std::{collections::HashMap, time::Duration};

use database::{
    Activity, Comment, Db, Issue, RunEvent, StateChange, Status, Step, Thread, ThreadState,
};
use futures_util::{Stream, StreamExt};
use jiff::Timestamp;
use topcoat::{
    Result,
    asset::asset,
    context::{Cx, context},
    datastar::{ElementPatchMode, ExecuteScript, PatchElements},
    router::{
        content::sse::{Event, KeepAlive, Sse},
        error::not_found,
        page, path_param_segment, route,
    },
    view::{View, ViewExt, component, view},
};

use crate::{
    agents::Agents,
    dashboard::{pill, status_of},
    sign_in::Session,
};

pub struct Item {
    pub key: String,
    pub at: Timestamp,
    pub who: String,
    pub what: String,
    pub detail: Option<String>,
    pub summary: Option<String>,
    pub run: Option<(i64, Vec<RunEvent>)>,
}

const SHOWN_LINES: usize = 50;

fn key(kind: &str, id: impl std::fmt::Display) -> String {
    let id: String = id
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{kind}-{id}")
}

fn number(id: &str) -> &str {
    id.rsplit_once('#').map_or(id, |(_, number)| number)
}

pub async fn items(db: &Db, thread: &Thread) -> anyhow::Result<Vec<Item>> {
    let mut db = db.clone();
    let pull = thread.pull.and_then(|pull| {
        thread
            .issue_id
            .rsplit_once('#')
            .map(|(repo, _)| format!("{repo}#{pull}"))
    });
    let statuses: Vec<String> = Status::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|status| status.comment_id)
        .collect();
    let mut items = vec![Item {
        key: "started".to_owned(),
        at: thread.created_at,
        who: "Chaudiere".to_owned(),
        what: format!("started this thread on #{}", number(&thread.issue_id)),
        detail: None,
        summary: None,
        run: None,
    }];
    for comment in Comment::all().exec(&mut db).await? {
        let here = comment.issue_id == thread.issue_id || Some(&comment.issue_id) == pull.as_ref();
        if !here || statuses.contains(&comment.id) || comment.created_at < thread.created_at {
            continue;
        }
        items.push(Item {
            key: key("comment", &comment.id),
            at: comment.created_at,
            who: comment.author,
            what: format!("commented on #{}", number(&comment.issue_id)),
            detail: Some(comment.body),
            summary: None,
            run: None,
        });
    }
    for step in Step::filter_by_thread_id(thread.id).exec(&mut db).await? {
        let outcome = step.outcome.as_deref().unwrap_or("running");
        let took = step
            .finished_at
            .map(|finished| format!(" in {}s", (finished - step.started_at).get_seconds()))
            .unwrap_or_default();
        let mut events = RunEvent::filter_by_step_id(step.id).exec(&mut db).await?;
        events.sort_by_key(|event| event.id);
        items.push(Item {
            key: key("step", step.id),
            at: step.started_at,
            who: step.agent,
            what: format!("ran: {outcome}{took}"),
            detail: None,
            summary: step.summary,
            run: Some((step.id, events)),
        });
    }
    for change in StateChange::filter_by_thread_id(thread.id)
        .exec(&mut db)
        .await?
    {
        if matches!(change.state, ThreadState::Queued | ThreadState::Running) {
            continue;
        }
        items.push(Item {
            key: key("state", change.id),
            at: change.at,
            who: "Chaudiere".to_owned(),
            what: format!("is now {}", change.state.label().to_lowercase()),
            detail: None,
            summary: None,
            run: None,
        });
    }
    for activity in Activity::filter_by_thread_id(thread.id)
        .exec(&mut db)
        .await?
    {
        items.push(Item {
            key: key("activity", activity.id),
            at: activity.at,
            who: activity.who,
            what: activity.what,
            detail: activity.detail,
            summary: None,
            run: None,
        });
    }
    items.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
    Ok(items)
}

#[component]
async fn head(cx: &Cx, item: &Item) -> Result<impl View> {
    Ok(view! {
        <div id=(format!("{}-head", item.key)) class="flex flex-wrap gap-x-3 text-sm">
            <time
                class="font-mono text-xs leading-5 text-[#6b7280]"
                datetime=(item.at.to_string())
            >
                (item.at.strftime("%H:%M:%S").to_string())
            </time>
            " "
            <span class="font-medium text-[#111827]">(&item.who)</span>
            " "
            <span>(&item.what)</span>
            if let Some(summary) = &item.summary {
                " "
                <span data-summary=(summary) class="text-[#6b7280]">(summary)</span>
            }
        </div>
    })
}

#[component]
async fn event(cx: &Cx, event: &RunEvent) -> Result<impl View> {
    let lines: Vec<&str> = event.body.lines().collect();
    let shown = lines[..lines.len().min(SHOWN_LINES)].join("\n");
    let rest = lines.get(SHOWN_LINES..).map(|rest| rest.join("\n"));
    Ok(view! {
        <li id=(key("event", event.id)) data-event=(&event.kind) class="text-sm">
            if let Some(name) = &event.name {
                <span class="font-mono font-medium">(name)</span>
            }
            <pre class="whitespace-pre-wrap text-[#111827]">(shown)</pre>
            if let Some(rest) = rest {
                <details data-preserve-attr="open">
                    <summary class="cursor-pointer text-[#6b7280]">
                        (format!("{} more lines", lines.len() - SHOWN_LINES))
                    </summary>
                    <pre class="whitespace-pre-wrap text-[#111827]">(rest)</pre>
                </details>
            }
        </li>
    })
}

#[component]
async fn entry(cx: &Cx, item: &Item) -> Result<impl View> {
    Ok(view! {
        <li id=(&item.key) data-activity=(&item.key) class="pl-4">
            head(item: item)
            if let Some(detail) = &item.detail {
                <details class="mt-1 text-sm" data-preserve-attr="open">
                    <summary class="cursor-pointer text-[#6b7280]">
                        (detail
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(120)
                            .collect::<String>())
                    </summary>
                    <pre class="mt-1 whitespace-pre-wrap text-[#111827]">(detail)</pre>
                </details>
            }
            if let Some((step, events)) = &item.run {
                <details class="mt-1" data-preserve-attr="open">
                    <summary class="cursor-pointer text-sm text-[#6b7280]">
                        "the run"
                    </summary>
                    <ol id=(format!("run-{step}")) class="mt-1 space-y-2">
                        for run_event in events {
                            event(event: run_event)
                        }
                    </ol>
                </details>
            }
        </li>
    })
}

#[component]
async fn list(cx: &Cx, items: &[Item]) -> Result<impl View> {
    Ok(view! {
        <ol id="timeline" class="mt-8 space-y-3">
            for item in items {
                entry(item: item)
            }
        </ol>
    })
}

fn thread_id(cx: &Cx) -> Result<i64> {
    Ok(path_param_segment(cx, "id")
        .parse()
        .map_err(|_| not_found())?)
}

#[page("/threads/{id}")]
async fn timeline(cx: &Cx) -> Result<impl View> {
    let id = thread_id(cx)?;
    let db = context::<Agents>(cx).db.clone();
    let thread = Thread::get_by_id(&mut db.clone(), id)
        .await
        .map_err(|_| not_found())?;
    let issue = Issue::filter_by_id(thread.issue_id.clone())
        .first()
        .exec(&mut db.clone())
        .await?;
    let items = items(&db, &thread)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    Ok(view! {
        <script
            type="module"
            src=(asset!(
                "https://cdn.jsdelivr.net/gh/starfederation/datastar@1.0.2/bundles/datastar.js"
            ))
        ></script>
        <main
            class="px-4 pb-16 pt-8"
            data-thread=(thread.id)
            data-init=(format!("@get('/threads/{id}/live')"))
        >
            <div class="flex items-start justify-between gap-6">
                <div>
                    <h1 class="text-2xl font-semibold tracking-tight">
                        if let Some(issue) = &issue {
                            (&issue.title)
                        } else {
                            (&thread.issue_id)
                        }
                    </h1>
                    <div class="mt-2 flex items-center gap-3 text-[#6b7280]">
                        <span class="font-mono text-xs">(&thread.issue_id)</span>
                        pill(status: status_of(&thread, Timestamp::now()))
                        <span class="text-xs">(&thread.stage)</span>
                        if let Some(issue) = &issue {
                            <a class="text-[#0066ff] hover:underline" href=(&issue.url)>
                                "GitHub issue"
                            </a>
                        }
                    </div>
                </div>
                <div class="flex gap-2" data-admin=(thread.id)>
                    for action in crate::admin::actions(thread.state) {
                        <form
                            method="post"
                            action=(format!("/threads/{id}/{action}?back=thread"))
                        >
                            <button
                                class="h-8 rounded bg-[#f3f4f6] px-3 font-medium capitalize hover:bg-[#e5e7eb]"
                            >
                                (action)
                            </button>
                        </form>
                    }
                </div>
            </div>
            list(items: &items)
        </main>
    })
}

async fn render(cx: &Cx, item: &Item) -> Result<String> {
    Ok(view! { entry(item: item) }.single().await?.render(cx))
}

async fn render_head(cx: &Cx, item: &Item) -> Result<String> {
    Ok(view! { head(item: item) }.single().await?.render(cx))
}

async fn render_event(cx: &Cx, run_event: &RunEvent) -> Result<String> {
    Ok(view! { event(event: run_event) }.single().await?.render(cx))
}

async fn render_list(cx: &Cx, items: &[Item]) -> Result<String> {
    Ok(view! { list(items: items) }.single().await?.render(cx))
}

struct Sent {
    heads: HashMap<String, String>,
    events: std::collections::HashSet<i64>,
}

fn failed(error: topcoat::Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

#[route(GET "/threads/{id}/live")]
async fn live(cx: &Cx) -> Result<Sse<impl Stream<Item = Result<Event>> + use<>>> {
    let id = thread_id(cx)?;
    let expired = context::<Session>(cx).clone().ended(cx.clone());
    let sign_in_again = async { Ok(ExecuteScript::new("location.reload()").into()) };
    let cx = cx.clone();
    let sent = Sent {
        heads: HashMap::new(),
        events: Default::default(),
    };
    let events =
        futures_util::stream::unfold((cx, sent, true), move |(cx, mut sent, first)| async move {
            if !first {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            let db = context::<Agents>(&cx).db.clone();
            let patches = async {
                let thread = Thread::get_by_id(&mut db.clone(), id).await?;
                let items = items(&db, &thread).await?;
                let mut patches = Vec::new();
                if first {
                    patches.push(PatchElements::new(
                        render_list(&cx, &items).await.map_err(failed)?,
                    ));
                }
                for item in &items {
                    let head = render_head(&cx, item).await.map_err(failed)?;
                    match sent.heads.get(&item.key) {
                        Some(previous) if *previous == head => {}
                        Some(_) => patches.push(PatchElements::new(head.clone())),
                        None if first => {}
                        None => patches.push(
                            PatchElements::new(render(&cx, item).await.map_err(failed)?)
                                .selector("#timeline")
                                .mode(ElementPatchMode::Append),
                        ),
                    }
                    let known = sent.heads.contains_key(&item.key);
                    sent.heads.insert(item.key.clone(), head);
                    if let Some((step, events)) = &item.run {
                        for run_event in events {
                            if sent.events.insert(run_event.id) && known && !first {
                                patches.push(
                                    PatchElements::new(
                                        render_event(&cx, run_event).await.map_err(failed)?,
                                    )
                                    .selector(format!("#run-{step}"))
                                    .mode(ElementPatchMode::Append),
                                );
                            }
                        }
                    }
                }
                anyhow::Ok(patches)
            }
            .await;
            let events: Vec<Result<Event>> = match patches {
                Ok(patches) => patches.into_iter().map(|patch| Ok(patch.into())).collect(),
                Err(error) => vec![Err(topcoat::Error::from_anyhow(error))],
            };
            Some((futures_util::stream::iter(events), (cx, sent, false)))
        });
    let events = events
        .flatten()
        .take_until(expired)
        .chain(futures_util::stream::once(sign_in_again));
    Ok(Sse::new(events).keep_alive(KeepAlive::new()))
}
