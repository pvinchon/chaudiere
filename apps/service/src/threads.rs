use database::{Issue, Thread};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, view},
};

use crate::dashboard::{
    Filter, STATUSES, ago, clock, filters, heading, pager, pill, repo_of, status_of,
};

#[page("/")]
async fn threads(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let filter = Filter::read(cx);
    let now = Timestamp::now();
    let mut all = Thread::all().exec(&mut db).await?;
    all.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    let issues = Issue::all().exec(&mut db).await?;
    let mut repos: Vec<String> = all
        .iter()
        .map(|thread| repo_of(&thread.issue_id).to_owned())
        .collect();
    repos.sort();
    repos.dedup();
    let in_repo: Vec<usize> = (0..all.len())
        .filter(|at| filter.repo().is_empty() || repo_of(&all[*at].issue_id) == filter.repo())
        .collect();
    let counts: Vec<(&'static str, usize)> = STATUSES
        .iter()
        .map(|status| {
            (
                *status,
                in_repo
                    .iter()
                    .filter(|at| status_of(&all[**at], now) == *status)
                    .count(),
            )
        })
        .collect();
    let shown: Vec<usize> = in_repo
        .into_iter()
        .filter(|at| filter.status().is_empty() || status_of(&all[*at], now) == filter.status())
        .collect();
    let panel = filter.panel("/", counts, repos);
    let (range, paging) = filter.window("/", shown.len());
    Ok(view! {
        <main class="px-4 pb-16 pt-8">
            heading(title: "Threads", count: Some(shown.len()))
            filters(panel: &panel)
            <table class="w-full border-collapse text-left">
                <thead>
                    <tr class="text-xs uppercase tracking-wider text-[#6b7280]">
                        <th class="px-4 py-3 font-semibold">"Title"</th>
                        <th class="px-4 py-3 font-semibold">"Created at"</th>
                        <th class="px-4 py-3 font-semibold">"Last activity at"</th>
                        <th class="px-4 py-3 font-semibold">"Status"</th>
                    </tr>
                </thead>
                <tbody>
                    for thread in shown[range.clone()].iter().map(|at| &all[*at]) {
                        <tr
                            class="h-14 hover:bg-[#f9fafb]"
                            data-thread-row=(thread.id)
                            data-state=(thread.state.name())
                        >
                            <td class="px-4 py-3">
                                <a
                                    class="font-medium hover:text-[#0066ff]"
                                    href=(format!("/threads/{}", thread.id))
                                >
                                    (issues
                                        .iter()
                                        .find(|issue| issue.id == thread.issue_id)
                                        .map_or(
                                            thread.issue_id.as_str(),
                                            |issue| issue.title.as_str(),
                                        ))
                                </a>
                                <div class="mt-0.5 font-mono text-xs text-[#6b7280]">
                                    (&thread.issue_id)
                                </div>
                            </td>
                            <td
                                class="px-4 py-3 text-[#6b7280]"
                                title=(clock(thread.created_at))
                            >
                                (ago(thread.created_at, now))
                            </td>
                            <td class="px-4 py-3" title=(clock(thread.updated_at))>
                                (ago(thread.updated_at, now))
                            </td>
                            <td class="px-4 py-3">
                                pill(status: status_of(thread, now))
                            </td>
                        </tr>
                    }
                </tbody>
            </table>
            if shown.is_empty() {
                <p class="py-8 text-[#6b7280]">"No thread yet."</p>
            }
            pager(pager: &paging)
        </main>
    })
}
