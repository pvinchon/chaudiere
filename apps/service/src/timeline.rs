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
    agents::{
        Agents, CI_FIXER, DESCRIBER, IMPLEMENTATION_REVIEWER, IMPLEMENTER, INTERVIEWER, MERGE,
        PLANNER, REBASER, TEST_REVIEWER, TESTER, plan_of,
    },
    dashboard::{pill, pill_style, status_of},
    metrics::{ms, shown},
    sign_in::Session,
};

pub enum Kind {
    Person,
    Bot,
    Run,
    Housekeeping,
}

pub struct Run {
    pub step: i64,
    pub outcome: Option<String>,
    pub ms: i64,
    pub events: Vec<RunEvent>,
}

pub struct Item {
    pub kind: Kind,
    pub key: String,
    pub at: Timestamp,
    pub who: String,
    pub what: String,
    pub detail: Option<String>,
    pub summary: Option<String>,
    pub run: Option<Run>,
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

pub async fn items(db: &Db, thread: &Thread, bot: &str) -> anyhow::Result<Vec<Item>> {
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
        kind: Kind::Housekeeping,
        key: "started".to_owned(),
        at: thread.created_at,
        who: "Chaudiere".to_owned(),
        what: format!("started this thread on #{}", number(&thread.issue_id)),
        detail: None,
        summary: None,
        run: None,
    }];
    let mut comments = Comment::filter_by_issue_id(thread.issue_id.clone())
        .exec(&mut db)
        .await?;
    if let Some(pull) = pull.filter(|pull| *pull != thread.issue_id) {
        comments.extend(Comment::filter_by_issue_id(pull).exec(&mut db).await?);
    }
    for comment in comments {
        if statuses.contains(&comment.id) || comment.stored_at < thread.created_at {
            continue;
        }
        items.push(Item {
            kind: if comment.author == bot {
                Kind::Bot
            } else {
                Kind::Person
            },
            key: key("comment", &comment.id),
            at: comment.stored_at,
            who: comment.author,
            what: format!("commented on #{}", number(&comment.issue_id)),
            detail: Some(comment.body),
            summary: None,
            run: None,
        });
    }
    for step in Step::filter_by_thread_id(thread.id).exec(&mut db).await? {
        let outcome = step.outcome.clone().unwrap_or("running".to_owned());
        let took = step
            .finished_at
            .map(|finished| format!(" in {}s", (finished - step.started_at).get_seconds()))
            .unwrap_or_default();
        let mut events = RunEvent::filter_by_step_id(step.id).exec(&mut db).await?;
        events.sort_by_key(|event| event.id);
        items.push(Item {
            kind: Kind::Run,
            key: key("step", step.id),
            at: step.started_at,
            who: step.agent,
            what: format!("ran: {outcome}{took}"),
            detail: None,
            summary: step.summary,
            run: Some(Run {
                step: step.id,
                ms: step
                    .finished_at
                    .map_or(0, |finished| ms(step.started_at, finished)),
                outcome: step.outcome,
                events,
            }),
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
            kind: Kind::Housekeeping,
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
            kind: Kind::Housekeeping,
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

const GOOD_PATH: [&str; 8] = [
    INTERVIEWER,
    TESTER,
    TEST_REVIEWER,
    IMPLEMENTER,
    IMPLEMENTATION_REVIEWER,
    DESCRIBER,
    MERGE,
    PLANNER,
];

fn stage_name(stage: &str) -> &str {
    match stage {
        INTERVIEWER => "Interview",
        TESTER => "Tests",
        TEST_REVIEWER => "Test review",
        IMPLEMENTER => "Implementation",
        IMPLEMENTATION_REVIEWER => "Implementation review",
        DESCRIBER => "Description",
        MERGE => "Merge",
        CI_FIXER => "CI fix",
        REBASER => "Rebase",
        PLANNER => "Plan",
        other => other,
    }
}

struct Now {
    status: &'static str,
    stage: String,
    borrowed_pull: bool,
    parts: usize,
    part: usize,
}

impl Now {
    fn of(thread: &Thread) -> Now {
        Now {
            status: status_of(thread, Timestamp::now()),
            stage: thread.stage.clone(),
            borrowed_pull: thread
                .pull
                .is_some_and(|pull| pull.to_string() == number(&thread.issue_id)),
            parts: plan_of(thread).len(),
            part: thread.part as usize + 1,
        }
    }
}

struct Section {
    key: String,
    agent: Option<String>,
    tone: &'static str,
    note: String,
    items: Vec<Item>,
}

impl Section {
    fn name(&self) -> &str {
        self.agent.as_deref().map_or("Start", stage_name)
    }

    fn gist(&self) -> &str {
        let summary = self.items[0].summary.as_deref().unwrap_or("");
        let gist = summary.split_once("**: ").map_or(summary, |(_, gist)| gist);
        gist.lines().next().unwrap_or("")
    }
}

fn sections(items: Vec<Item>, now: &Now) -> Vec<Section> {
    let mut groups: Vec<Vec<Item>> = Vec::new();
    for item in items {
        match groups.last_mut() {
            Some(group) if item.run.is_none() => group.push(item),
            _ => groups.push(vec![item]),
        }
    }
    let last = groups.len().saturating_sub(1);
    groups
        .into_iter()
        .enumerate()
        .map(|(at, items)| {
            let first = &items[0];
            let Some(run) = &first.run else {
                return Section {
                    key: "at-start".to_owned(),
                    agent: None,
                    tone: "done",
                    note: String::new(),
                    items,
                };
            };
            let summary = first.summary.as_deref().unwrap_or("");
            let sent_back = summary.contains("**: changes requested")
                || summary.starts_with("**Implementation refused**");
            let working = at == last && now.status == "working" && now.stage == first.who;
            let (tone, note) = match run.outcome.as_deref() {
                Some("ok") if sent_back => ("done", "sent back".to_owned()),
                Some("ok") => ("done", shown(run.ms)),
                Some(_) => ("stuck", "failed".to_owned()),
                None if working => ("working", "running".to_owned()),
                None => ("queued", "interrupted".to_owned()),
            };
            Section {
                key: format!("at-step-{}", run.step),
                agent: Some(first.who.clone()),
                tone,
                note,
                items,
            }
        })
        .collect()
}

struct Node {
    name: String,
    tone: &'static str,
    note: String,
    target: Option<String>,
}

fn flow(sections: &[Section], now: &Now) -> Vec<Node> {
    let node = |name: &str, tone: &'static str, note: &str, target: Option<&str>| Node {
        name: name.to_owned(),
        tone,
        note: note.to_owned(),
        target: target.map(str::to_owned),
    };
    let mut nodes = Vec::new();
    let mut previous: Option<&Section> = None;
    for section in sections {
        if let Some(before) = previous
            && section.agent.as_deref() == Some(PLANNER)
            && before.agent.as_deref() != Some(PLANNER)
        {
            nodes.push(node(stage_name(MERGE), "done", "", Some(&before.key)));
        }
        nodes.push(node(
            section.name(),
            section.tone,
            &section.note,
            Some(&section.key),
        ));
        previous = Some(section);
    }
    let last = previous.map(|section| section.key.as_str());
    match now.status {
        "done" => {
            if now.stage == MERGE {
                nodes.push(node(stage_name(MERGE), "done", "", last));
            }
            nodes.push(node("End", "done", "", last));
            return nodes;
        }
        "cancelled" => {
            nodes.push(node("End", "cancelled", "cancelled", last));
            return nodes;
        }
        _ => {}
    }
    if previous.is_none_or(|section| section.tone != "working") {
        nodes.push(node(stage_name(&now.stage), now.status, now.status, last));
    }
    let after = GOOD_PATH
        .iter()
        .position(|stage| *stage == now.stage)
        .map_or(GOOD_PATH.len() - 2, |at| at + 1);
    for stage in &GOOD_PATH[after..] {
        if *stage != PLANNER || !now.borrowed_pull {
            nodes.push(node(stage_name(stage), AHEAD, "", None));
        }
    }
    for part in now.part + 1..=now.parts {
        nodes.push(node(&format!("Part {part}"), AHEAD, "", None));
    }
    nodes.push(node("End", AHEAD, "", None));
    nodes
}

const AHEAD: &str = "ahead";

#[component]
async fn map(cx: &Cx, nodes: &[Node]) -> Result<impl View> {
    let last = nodes.len() - 1;
    Ok(view! {
        <ol id="flow">
            for (at, node) in nodes.iter().enumerate() {
                <li class="relative">
                    <a
                        id=(format!("node-{at}"))
                        href=(node.target.as_ref().map(|target| format!("#{target}")))
                        data-node=(&node.name)
                        data-tone=(node.tone)
                        data-preserve-attr="aria-current"
                        class="flex items-center gap-3 rounded px-2 py-1.5 text-[#111827] hover:bg-[#f3f4f6] aria-[current=location]:bg-[#f3f4f6] aria-[current=location]:font-semibold data-[tone=ahead]:text-[#6b7280] data-[tone=ahead]:hover:bg-transparent"
                    >
                        <span
                            class=(if node.tone == AHEAD {
                                "h-3 w-3 shrink-0 rounded-full border-2 border-[#c4c4c4] bg-white".to_owned(

                                )
                            } else {
                                format!(
                                    "h-3 w-3 shrink-0 rounded-full {}",
                                    pill_style(node.tone).1,
                                )
                            })
                        ></span>
                        <span>(&node.name)</span>
                        " "
                        if node.tone == AHEAD {
                            <span class="sr-only">"to come"</span>
                        } else {
                            <span
                                class="ml-auto whitespace-nowrap text-xs text-[#6b7280]"
                            >
                                (&node.note)
                            </span>
                        }
                    </a>
                    if at < last {
                        <span
                            class=(if nodes[at + 1].tone == AHEAD {
                                "absolute -bottom-2 left-[13px] h-4 border-l-2 border-dashed border-[#c4c4c4]"
                            } else {
                                "absolute -bottom-2 left-[13px] h-4 border-l-2 border-[#9ca3af]"
                            })
                        ></span>
                    }
                </li>
            }
        </ol>
    })
}

#[component]
async fn standing(cx: &Cx, now: &Now) -> Result<impl View> {
    Ok(view! {
        <span id="standing" class="flex items-center gap-3">
            pill(status: now.status)
            <span class="text-xs">(&now.stage)</span>
        </span>
    })
}

#[component]
async fn title(cx: &Cx, section: &Section) -> Result<impl View> {
    let (_, dot) = pill_style(section.tone);
    Ok(view! {
        <span
            id=(format!("{}-title", section.key))
            data-tone=(section.tone)
            class="flex items-center gap-3"
        >
            <span class=(format!("h-2 w-2 shrink-0 rounded-full {dot}"))></span>
            <span class="whitespace-nowrap font-semibold">(section.name())</span>
            " "
            <span class="min-w-0 flex-1 truncate text-[#6b7280]">
                <span class="group-open/section:hidden">(section.gist())</span>
            </span>
            " "
            <span class="whitespace-nowrap text-xs text-[#6b7280]">
                (&section.note)
            </span>
        </span>
    })
}

#[component]
async fn block(cx: &Cx, section: &Section, open: bool) -> Result<impl View> {
    Ok(view! {
        <li
            id=(&section.key)
            data-section=(section.name())
            class="scroll-mt-20 rounded-lg border-l-4 border-[#d4d4d4] bg-[#f9fafb] has-[[data-tone=done]]:border-[#0e8a16] has-[[data-tone=done]]:bg-[#0e8a16]/5 has-[[data-tone=working]]:border-[#1d76db] has-[[data-tone=working]]:bg-[#1d76db]/5 has-[[data-tone=stuck]]:border-[#f9a03f] has-[[data-tone=stuck]]:bg-[#f9a03f]/10"
        >
            <details
                class="group/section"
                open=(open.then_some("open"))
                data-preserve-attr="open"
            >
                <summary class="cursor-pointer list-none px-4 py-2.5">
                    title(section: section)
                </summary>
                <ol id=(format!("{}-log", section.key)) class="space-y-2 px-4 pb-3">
                    for item in &section.items {
                        entry(item: item)
                    }
                </ol>
            </details>
        </li>
    })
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
        <li
            id=(&item.key)
            data-activity=(&item.key)
            class=(match item.kind {
                Kind::Person => "rounded-lg bg-[#0066ff]/10 px-3 py-2",
                Kind::Bot => "rounded-lg bg-[#e5e7eb]/60 px-3 py-2",
                Kind::Run => "",
                Kind::Housekeeping => "opacity-70 group-has-[#housekeeping:checked]/thread:hidden",
            })
        >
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
            if let Some(run) = &item.run {
                <details class="mt-1" data-preserve-attr="open">
                    <summary class="cursor-pointer text-sm text-[#6b7280]">
                        "the run"
                    </summary>
                    <ol id=(format!("run-{}", run.step)) class="mt-1 space-y-2">
                        for run_event in &run.events {
                            event(event: run_event)
                        }
                    </ol>
                </details>
            }
        </li>
    })
}

#[component]
async fn list(cx: &Cx, sections: &[Section]) -> Result<impl View> {
    Ok(view! {
        <ol id="timeline" class="space-y-2">
            for (at, section) in sections.iter().enumerate() {
                block(section: section, open: at + 1 == sections.len())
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
    let items = items(&db, &thread, &context::<Agents>(cx).bot_login())
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let now = Now::of(&thread);
    let sections = sections(items, &now);
    let nodes = flow(&sections, &now);
    let button = "h-8 cursor-pointer rounded bg-[#f3f4f6] px-3 font-medium hover:bg-[#e5e7eb]";
    Ok(view! {
        <script
            type="module"
            src=(asset!(
                "https://cdn.jsdelivr.net/gh/starfederation/datastar@1.0.2/bundles/datastar.js"
            ))
        ></script>
        <script type="module" src=(asset!("src/timeline.js"))></script>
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
                        standing(now: &now)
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
            <div
                class="group/thread mt-8 grid grid-cols-[minmax(0,1fr)] gap-8 md:grid-cols-[240px_minmax(0,1fr)]"
            >
                <nav
                    aria-label="Flow"
                    class="self-start overflow-y-auto md:sticky md:top-20 md:max-h-[calc(100vh-6rem)]"
                >
                    map(nodes: &nodes)
                </nav>
                <div class="pb-[60vh]">
                    <div class="mb-3 flex flex-wrap justify-end gap-2">
                        <button type="button" data-fold="open" class=(button)>
                            "Expand all"
                        </button>
                        <button type="button" data-fold="closed" class=(button)>
                            "Collapse all"
                        </button>
                        <label
                            class=(format!(
                                "{button} flex items-center has-[:checked]:bg-[#0066ff] has-[:checked]:text-white has-[:focus-visible]:outline-2",
                            ))
                        >
                            <input id="housekeeping" type="checkbox" class="sr-only">
                            "Hide housekeeping"
                        </label>
                    </div>
                    list(sections: &sections)
                </div>
            </div>
        </main>
    })
}

async fn render_entry(cx: &Cx, item: &Item) -> Result<String> {
    Ok(view! { entry(item: item) }.single().await?.render(cx))
}

async fn render_head(cx: &Cx, item: &Item) -> Result<String> {
    Ok(view! { head(item: item) }.single().await?.render(cx))
}

async fn render_event(cx: &Cx, run_event: &RunEvent) -> Result<String> {
    Ok(view! { event(event: run_event) }.single().await?.render(cx))
}

async fn render_title(cx: &Cx, section: &Section) -> Result<String> {
    Ok(view! { title(section: section) }.single().await?.render(cx))
}

async fn render_block(cx: &Cx, section: &Section) -> Result<String> {
    Ok(view! { block(section: section, open: true) }
        .single()
        .await?
        .render(cx))
}

async fn render_list(cx: &Cx, sections: &[Section]) -> Result<String> {
    Ok(view! { list(sections: sections) }
        .single()
        .await?
        .render(cx))
}

async fn render_map(cx: &Cx, nodes: &[Node]) -> Result<String> {
    Ok(view! { map(nodes: nodes) }.single().await?.render(cx))
}

async fn render_standing(cx: &Cx, now: &Now) -> Result<String> {
    Ok(view! { standing(now: now) }.single().await?.render(cx))
}

struct Sent {
    heads: HashMap<String, String>,
    events: std::collections::HashSet<i64>,
}

impl Sent {
    fn changed(&mut self, key: &str, html: &str) -> bool {
        self.heads
            .insert(key.to_owned(), html.to_owned())
            .is_none_or(|previous| previous != html)
    }
}

async fn changes(cx: &Cx, id: i64, sent: &mut Sent, first: bool) -> Result<Vec<PatchElements>> {
    let db = context::<Agents>(cx).db.clone();
    let thread = Thread::get_by_id(&mut db.clone(), id)
        .await
        .map_err(|error| topcoat::Error::from_anyhow(error.into()))?;
    let items = items(&db, &thread, &context::<Agents>(cx).bot_login())
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let now = Now::of(&thread);
    let sections = sections(items, &now);
    let nodes = flow(&sections, &now);
    let mut patches = Vec::new();
    let map = render_map(cx, &nodes).await?;
    let standing = render_standing(cx, &now).await?;
    for (key, html) in [("flow", map), ("standing", standing)] {
        if sent.changed(key, &html) {
            patches.push(PatchElements::new(html));
        }
    }
    if first {
        patches.push(PatchElements::new(render_list(cx, &sections).await?));
    }
    for section in &sections {
        let title = render_title(cx, section).await?;
        let known = sent.heads.contains_key(&section.key);
        if sent.changed(&section.key, &title) && known {
            patches.push(PatchElements::new(title));
        }
        if !known && !first {
            patches.push(
                PatchElements::new(render_block(cx, section).await?)
                    .selector("#timeline")
                    .mode(ElementPatchMode::Append),
            );
        }
        for item in &section.items {
            let head = render_head(cx, item).await?;
            let listed = sent.heads.contains_key(&item.key);
            if sent.changed(&item.key, &head) && known {
                patches.push(if listed {
                    PatchElements::new(head)
                } else {
                    PatchElements::new(render_entry(cx, item).await?)
                        .selector(format!("#{}-log", section.key))
                        .mode(ElementPatchMode::Append)
                });
            }
            let Some(run) = &item.run else { continue };
            for run_event in &run.events {
                if sent.events.insert(run_event.id) && listed {
                    patches.push(
                        PatchElements::new(render_event(cx, run_event).await?)
                            .selector(format!("#run-{}", run.step))
                            .mode(ElementPatchMode::Append),
                    );
                }
            }
        }
    }
    Ok(patches)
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
            let events: Vec<Result<Event>> = match changes(&cx, id, &mut sent, first).await {
                Ok(patches) => patches.into_iter().map(|patch| Ok(patch.into())).collect(),
                Err(error) => vec![Err(error)],
            };
            Some((futures_util::stream::iter(events), (cx, sent, false)))
        });
    let events = events
        .flatten()
        .take_until(expired)
        .chain(futures_util::stream::once(sign_in_again));
    Ok(Sse::new(events).keep_alive(KeepAlive::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(step: i64, agent: &str, outcome: Option<&str>, summary: &str) -> Item {
        Item {
            kind: Kind::Run,
            key: key("step", step),
            at: Timestamp::UNIX_EPOCH,
            who: agent.to_owned(),
            what: String::new(),
            detail: None,
            summary: Some(summary.to_owned()),
            run: Some(Run {
                step,
                outcome: outcome.map(str::to_owned),
                ms: 61_000,
                events: Vec::new(),
            }),
        }
    }

    fn now(status: &'static str, stage: &str) -> Now {
        Now {
            status,
            stage: stage.to_owned(),
            borrowed_pull: false,
            parts: 0,
            part: 1,
        }
    }

    fn drawn(items: Vec<Item>, now: &Now) -> Vec<String> {
        flow(&sections(items, now), now)
            .iter()
            .map(|node| {
                format!("{} {} {}", node.name, node.tone, node.note)
                    .trim()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn a_running_step_is_the_current_node_and_the_good_path_follows() {
        let items = vec![
            run(1, TESTER, Some("ok"), "**Tests**: added."),
            run(
                2,
                TEST_REVIEWER,
                Some("ok"),
                "**Test review**: changes requested. No.",
            ),
            run(3, TESTER, None, ""),
        ];
        assert_eq!(
            drawn(items, &now("working", TESTER)),
            [
                "Tests done 1m 1s",
                "Test review done sent back",
                "Tests working running",
                "Test review ahead",
                "Implementation ahead",
                "Implementation review ahead",
                "Description ahead",
                "Merge ahead",
                "Plan ahead",
                "End ahead",
            ]
        );
    }

    #[test]
    fn a_thread_between_runs_has_a_node_for_what_it_waits_on() {
        let failed = vec![run(1, TESTER, Some("failed: no"), "")];
        assert_eq!(
            drawn(failed, &now("stuck", TESTER))[..2],
            ["Tests stuck failed", "Tests stuck stuck"]
        );
        let interrupted = vec![run(1, TESTER, None, "")];
        assert_eq!(
            drawn(interrupted, &now("queued", TESTER))[..2],
            ["Tests queued interrupted", "Tests queued queued"]
        );
        let fixed = vec![run(1, CI_FIXER, Some("ok"), "")];
        assert_eq!(
            drawn(fixed, &now("queued", CI_FIXER))[1..],
            [
                "CI fix queued queued",
                "Merge ahead",
                "Plan ahead",
                "End ahead"
            ]
        );
    }

    #[test]
    fn the_end_follows_the_plan_the_pull_request_and_the_outcome() {
        let described = || vec![run(1, DESCRIBER, Some("ok"), "")];
        let planned = Now {
            parts: 3,
            ..now("needs review", MERGE)
        };
        assert_eq!(
            drawn(described(), &planned)[1..],
            [
                "Merge needs review needs review",
                "Plan ahead",
                "Part 2 ahead",
                "Part 3 ahead",
                "End ahead"
            ]
        );
        let borrowed = Now {
            borrowed_pull: true,
            ..now("needs review", MERGE)
        };
        assert_eq!(
            drawn(described(), &borrowed)[1..],
            ["Merge needs review needs review", "End ahead"]
        );
        assert_eq!(
            drawn(described(), &now("done", MERGE))[1..],
            ["Merge done", "End done"]
        );
        assert_eq!(
            drawn(described(), &now("cancelled", MERGE))[1..],
            ["End cancelled cancelled"]
        );
        let finished = vec![
            run(1, DESCRIBER, Some("ok"), ""),
            run(2, PLANNER, Some("ok"), ""),
        ];
        assert_eq!(
            drawn(finished, &now("done", PLANNER)),
            [
                "Description done 1m 1s",
                "Merge done",
                "Plan done 1m 1s",
                "End done"
            ]
        );
    }
}
