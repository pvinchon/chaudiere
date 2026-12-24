use std::collections::{HashMap, HashSet};

use database::{Comment, Issue, IssueKind, StateChange, Status, Step, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, component, view},
};

use crate::{
    agents,
    dashboard::{
        Filter, NOT_PICKED_UP, Pager, Panel, STATUSES, ago, clock, filters, heading, pager, pill,
        status_of,
    },
};

pub struct Board {
    issues: Vec<Issue>,
    comments: HashMap<String, Vec<Comment>>,
    statuses: HashSet<String>,
    threads: Vec<Thread>,
    changes: Vec<StateChange>,
    steps: Vec<Step>,
    now: Timestamp,
}

pub struct Row<'a> {
    issue: &'a Issue,
    thread: Option<&'a Thread>,
    status: &'static str,
    comments: Vec<&'a Comment>,
    created: Option<Timestamp>,
    last: Timestamp,
    history: Vec<&'a StateChange>,
    steps: Vec<&'a Step>,
    pull: Option<&'a Issue>,
    board: &'a Board,
}

async fn load(cx: &Cx) -> Result<Board> {
    let mut db = crate::db(cx);
    let mut issues = Issue::all().exec(&mut db).await?;
    issues.sort_by_key(|issue| std::cmp::Reverse(issue.updated_at));
    let mut all = Comment::all().exec(&mut db).await?;
    all.sort_by_key(|comment| comment.created_at);
    let mut comments: HashMap<String, Vec<Comment>> = HashMap::new();
    for comment in all {
        comments
            .entry(comment.issue_id.clone())
            .or_default()
            .push(comment);
    }
    let statuses = Status::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|status| status.comment_id)
        .collect();
    let threads = Thread::all().exec(&mut db).await?;
    let mut changes = StateChange::all().exec(&mut db).await?;
    changes.sort_by_key(|change| change.id);
    let mut steps = Step::all().exec(&mut db).await?;
    steps.sort_by_key(|step| step.id);
    Ok(Board {
        issues,
        comments,
        statuses,
        threads,
        changes,
        steps,
        now: Timestamp::now(),
    })
}

impl Board {
    fn row(&self, at: usize) -> Row<'_> {
        let issue = &self.issues[at];
        let kind = issue.kind;
        {
            {
                let thread = self.threads.iter().find(|thread| {
                    thread.issue_id == issue.id
                        || (kind == IssueKind::PullRequest
                            && thread.pull == Some(issue.number)
                            && thread.issue_id.rsplit_once('#').map(|(repo, _)| repo)
                                == Some(issue.repo.as_str()))
                });
                let comments: Vec<&Comment> =
                    self.comments.get(&issue.id).into_iter().flatten().collect();
                let last = comments
                    .iter()
                    .map(|comment| comment.created_at)
                    .chain([issue.updated_at])
                    .chain(thread.map(|thread| thread.updated_at))
                    .max()
                    .unwrap_or(issue.updated_at);
                let own = self.threads.iter().find(|other| other.issue_id == issue.id);
                Row {
                    issue,
                    thread,
                    status: thread.map_or(NOT_PICKED_UP, |thread| status_of(thread, self.now)),
                    created: comments
                        .first()
                        .map(|comment| comment.created_at)
                        .into_iter()
                        .chain(thread.map(|thread| thread.created_at))
                        .min(),
                    last,
                    history: thread.map_or_else(Vec::new, |thread| {
                        self.changes
                            .iter()
                            .filter(|change| change.thread_id == thread.id)
                            .collect()
                    }),
                    steps: own.map_or_else(Vec::new, |thread| {
                        self.steps
                            .iter()
                            .filter(|step| step.thread_id == thread.id)
                            .collect()
                    }),
                    pull: own.and_then(|thread| thread.pull).and_then(|number| {
                        self.issues
                            .iter()
                            .find(|other| other.repo == issue.repo && other.number == number)
                    }),
                    comments,
                    board: self,
                }
            }
        }
    }

    fn select(&self, kind: IssueKind, filter: &Filter, base: &str) -> (Vec<usize>, Panel) {
        let rows: Vec<(usize, Row<'_>)> = (0..self.issues.len())
            .filter(|at| self.issues[*at].kind == kind)
            .map(|at| (at, self.row(at)))
            .collect();
        let mut repos: Vec<String> = rows.iter().map(|(_, row)| row.issue.repo.clone()).collect();
        repos.sort();
        repos.dedup();
        let in_repo: Vec<&(usize, Row<'_>)> = rows
            .iter()
            .filter(|(_, row)| filter.repo().is_empty() || row.issue.repo == filter.repo())
            .collect();
        let matches = |row: &Row<'_>, status: &str| {
            if status == "open" {
                row.issue.open
            } else {
                row.status == status
                    && (status != NOT_PICKED_UP || row.issue.open || kind == IssueKind::PullRequest)
            }
        };
        let mut names: Vec<&'static str> = Vec::new();
        if kind == IssueKind::PullRequest {
            names.push("open");
        }
        names.push(NOT_PICKED_UP);
        names.extend(STATUSES);
        let counts: Vec<(&'static str, usize)> = names
            .into_iter()
            .map(|status| {
                (
                    status,
                    in_repo
                        .iter()
                        .filter(|(_, row)| matches(row, status))
                        .count(),
                )
            })
            .collect();
        let shown = in_repo
            .into_iter()
            .filter(|(_, row)| filter.status().is_empty() || matches(row, filter.status()))
            .map(|(at, _)| *at)
            .collect();
        (shown, filter.panel(base, counts, repos))
    }
}

fn checks(row: &Row<'_>) -> &'static str {
    match row.thread {
        None => "none",
        Some(thread) => match thread.ci_passed {
            Some(true) => "passing",
            Some(false) => "failing",
            None => "pending",
        },
    }
}

#[component]
async fn actions(cx: &Cx, thread: &Thread) -> Result<impl View> {
    Ok(view! {
        <span class="inline-flex gap-2 text-xs">
            for action in crate::admin::actions(thread.state) {
                <form method="post" action=(format!("/threads/{}/{action}", thread.id))>
                    <button class="text-[#6b7280] underline hover:text-[#0066ff]">
                        (action)
                    </button>
                </form>
            }
        </span>
    })
}

#[component]
async fn detail(cx: &Cx, row: &Row<'_>) -> Result<impl View> {
    Ok(view! {
        <tr>
            <td
                colspan="6"
                class="max-w-0 overflow-hidden px-4 pb-3 pt-0 text-xs text-[#6b7280]"
            >
                if let Some(thread) = row.thread {
                    <ol class="flex flex-wrap gap-x-3">
                        for (at, change) in row
                            .history
                            .iter()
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
                    <ol class="flex flex-wrap gap-x-3">
                        for step in row.steps.iter() {
                            <li
                                data-step=(&step.agent)
                                title=(step.outcome.as_deref().unwrap_or("running"))
                                data-summary=(step.summary.as_deref().unwrap_or(""))
                            >
                                (&step.agent)
                            </li>
                        }
                    </ol>
                    <ol class="list-decimal pl-5">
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
                                    "font-medium text-[#111827]"
                                } else {
                                    ""
                                })
                            >
                                (part)
                            </li>
                        }
                    </ol>
                }
                <ul class="mt-1 space-y-0.5 pl-3">
                    for comment in row
                        .comments
                        .iter()
                        .skip(row.comments.len().saturating_sub(5)) {
                        <li
                            class="truncate"
                            data-comment=(&comment.id)
                            data-status=(row
                                .board
                                .statuses
                                .contains(&comment.id)
                                .to_string())
                        >
                            <span class="font-medium text-[#111827]">
                                (&comment.author)
                            </span>
                            ": "
                            (&comment.body)
                        </li>
                    }
                </ul>
            </td>
        </tr>
    })
}

#[component]
async fn entry(cx: &Cx, board: &Board, at: usize, pull: bool) -> Result<impl View> {
    let row = board.row(at);
    let issue = row.issue;
    let now = row.board.now;
    let own = row.thread.is_some_and(|thread| thread.issue_id == issue.id);
    let described = issue
        .body
        .lines()
        .find(|line| !line.trim().is_empty())
        .is_some();
    let counted = row
        .comments
        .iter()
        .filter(|comment| !row.board.statuses.contains(&comment.id))
        .count();
    Ok(view! {
        <tbody data-issue=(&issue.id) class="hover:bg-[#f9fafb]">
            <tr class="align-top">
                <td class="px-4 py-3">
                    <div class="flex items-baseline gap-2">
                        <span class="text-xs uppercase text-[#6b7280]">
                            (if pull { "Pull request" } else { "Issue" })
                        </span>
                        <span class="font-medium">(&issue.title)</span>
                        if !issue.open {
                            <span class="text-xs text-[#6b7280]">"closed"</span>
                        }
                    </div>
                    <div class="mt-0.5 font-mono text-xs text-[#6b7280]">
                        (&issue.id)
                    </div>
                    if described {
                        <p
                            class="mt-1 line-clamp-3 whitespace-pre-line text-[#6b7280]"
                            data-description="true"
                        >
                            (issue.body.lines().take(3).collect::<Vec<_>>().join("\n"))
                        </p>
                    }
                </td>
                <td class="px-4 py-3 text-[#6b7280]" data-comment-count=(counted)>
                    (counted)
                </td>
                if pull {
                    <td class="px-4 py-3" data-checks=(checks(&row))>(checks(&row))</td>
                } else {
                    <td class="px-4 py-3 text-[#6b7280]">
                        if let Some(created) = row.created {
                            <span title=(clock(created))>(ago(created, now))</span>
                        } else {
                            "-"
                        }
                    </td>
                    <td class="px-4 py-3" title=(clock(row.last))>
                        (ago(row.last, now))
                    </td>
                }
                <td class="px-4 py-3">
                    <div class="flex flex-col gap-0.5">
                        <a class="text-[#0066ff] hover:underline" href=(&issue.url)>
                            (if pull { "GitHub PR" } else { "GitHub issue" })
                        </a>
                    </div>
                </td>
                <td class="px-4 py-3">
                    if let Some(thread) = row.thread {
                        <div
                            class="flex flex-col items-start gap-1"
                            data-thread=(own.then_some(thread.id))
                            data-state=(own.then_some(thread.state.name()))
                            data-stage=(own.then_some(&thread.stage))
                            data-steps=(own.then_some(row.steps.len()))
                            title=(thread.error.as_deref().unwrap_or_default())
                        >
                            pill(status: row.status)
                            <span class="text-xs text-[#6b7280]">
                                (format!("{}, {}", thread.state.label(), thread.stage))
                            </span>
                            <a
                                class="text-xs text-[#0066ff] hover:underline"
                                data-timeline=(thread.id)
                                href=(format!("/threads/{}", thread.id))
                            >
                                "thread"
                            </a>
                            if let Some(pull) = row.pull {
                                <a
                                    class="text-xs text-[#0066ff] hover:underline"
                                    data-pull=(pull.number)
                                    href=(&pull.url)
                                >
                                    (format!("PR #{}", pull.number))
                                </a>
                            }
                            actions(thread: thread)
                        </div>
                    } else {
                        pill(status: NOT_PICKED_UP)
                    }
                </td>
            </tr>
            detail(row: &row)
        </tbody>
    })
}

#[component]
async fn listing(
    cx: &Cx,
    board: &Board,
    shown: &[usize],
    panel: &Panel,
    range: std::ops::Range<usize>,
    paging: &Pager,
    pull: bool,
) -> Result<impl View> {
    Ok(view! {
        <main class="px-4 pb-16 pt-8">
            heading(
                title: if pull { "PRs" } else { "Issues" },
                count: Some(shown.len())
            )
            filters(panel: panel)
            <table class="w-full border-collapse text-left">
                <thead>
                    <tr class="text-xs uppercase tracking-wider text-[#6b7280]">
                        <th class="px-4 py-3 font-semibold">"Title"</th>
                        <th class="px-4 py-3 font-semibold">"Comments"</th>
                        if pull {
                            <th class="px-4 py-3 font-semibold">"GitHub checks"</th>
                        } else {
                            <th class="px-4 py-3 font-semibold">"Created at"</th>
                            <th class="px-4 py-3 font-semibold">"Last activity at"</th>
                        }
                        <th class="px-4 py-3 font-semibold">"Links"</th>
                        <th class="px-4 py-3 font-semibold">"Status"</th>
                    </tr>
                </thead>
                for at in &shown[range.clone()] {
                    entry(board: board, at: *at, pull: pull)
                }
            </table>
            if shown.is_empty() {
                <p class="py-8 text-[#6b7280]">
                    (if pull {
                        "No pull request seen yet."
                    } else {
                        "No issue seen yet."
                    })
                </p>
            }
            pager(pager: paging)
        </main>
    })
}

#[page("/issues")]
async fn issues_page(cx: &Cx) -> Result<impl View> {
    let board = load(cx).await?;
    let filter = Filter::read(cx).defaulting(NOT_PICKED_UP);
    let (shown, panel) = board.select(IssueKind::Issue, &filter, "/issues");
    let (range, paging) = filter.window("/issues", shown.len());
    Ok(view! {
        listing(
            board: &board,
            shown: &shown,
            panel: &panel,
            range: range,
            paging: &paging,
            pull: false
        )
    })
}

#[page("/pulls")]
async fn pulls_page(cx: &Cx) -> Result<impl View> {
    let board = load(cx).await?;
    let filter = Filter::read(cx).defaulting("open");
    let (shown, panel) = board.select(IssueKind::PullRequest, &filter, "/pulls");
    let (range, paging) = filter.window("/pulls", shown.len());
    Ok(view! {
        listing(
            board: &board,
            shown: &shown,
            panel: &panel,
            range: range,
            paging: &paging,
            pull: true
        )
    })
}
