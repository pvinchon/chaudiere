use database::{Thread, ThreadState};
use jiff::Timestamp;
use serde::Deserialize;
use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt, asset},
    context::{Cx, try_context},
    router::{Router, RouterBuilder, RouterBuilderDiscoverExt, Slot, layout, request::uri, route},
    tailwind,
    view::{View, component, view},
};

use crate::sign_in::{Public, Session};

pub const NOT_PICKED_UP: &str = "not picked up";

pub const STATUSES: [&str; 8] = [
    "queued",
    "working",
    "needs interview",
    "needs review",
    "stuck",
    "needs admin",
    "done",
    "cancelled",
];

const NAV: [(&str, &str); 6] = [
    ("/", "Threads"),
    ("/issues", "Issues"),
    ("/pulls", "PRs"),
    ("/metrics", "Metrics"),
    ("/workers", "Workers"),
    ("/settings", "Settings"),
];

pub fn router() -> RouterBuilder {
    Router::builder()
        .discover()
        .assets(AssetBundle::load().unwrap())
}

pub fn status_of(thread: &Thread, now: Timestamp) -> &'static str {
    crate::agents::state_label(thread, now).unwrap_or(if thread.state == ThreadState::Cancelled {
        "cancelled"
    } else {
        "queued"
    })
}

pub fn pill_style(status: &str) -> (&'static str, &'static str) {
    match status {
        "working" | "syncing" => ("bg-[#1d76db]/10 text-[#1d76db]", "bg-[#1d76db]"),
        "needs interview" | "needs review" => ("bg-[#fbca04]/20 text-[#946c00]", "bg-[#fbca04]"),
        "stuck" | "failed" => ("bg-[#f9a03f]/15 text-[#b35900]", "bg-[#f9a03f]"),
        "needs admin" => ("bg-[#b60205]/10 text-[#b60205]", "bg-[#b60205]"),
        "done" | "synced" => ("bg-[#0e8a16]/10 text-[#0e8a16]", "bg-[#0e8a16]"),
        "cancelled" => ("border border-[#9ca3af] text-[#6b7280]", "bg-[#9ca3af]"),
        "queued" | "waiting" => ("bg-[#d4d4d4]/30 text-[#4b5563]", "bg-[#d4d4d4]"),
        NOT_PICKED_UP => (
            "bg-[#f3f4f6] text-[#6b7280]",
            "border border-[#9ca3af] bg-white",
        ),
        _ => ("border border-[#e5e7eb] text-[#6b7280]", "bg-[#e5e7eb]"),
    }
}

#[component]
pub async fn pill(cx: &Cx, status: &str) -> Result<impl View> {
    let (tone, dot) = pill_style(status);
    Ok(view! {
        <span
            data-pill=(status)
            class=(format!(
                "inline-flex items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-medium {tone}",
            ))
        >
            <span class=(format!("h-1.5 w-1.5 rounded-full {dot}"))></span>
            (status)
        </span>
    })
}

pub const PAGE: usize = 24;

pub struct Panel {
    pub action: String,
    pub statuses: Vec<(&'static str, usize)>,
    pub repos: Vec<String>,
    pub status: String,
    pub repo: String,
}

#[component]
pub async fn filters(cx: &Cx, panel: &Panel) -> Result<impl View> {
    let active = usize::from(!panel.status.is_empty()) + usize::from(!panel.repo.is_empty());
    let label = "flex flex-col gap-1 text-xs font-medium uppercase tracking-wider text-[#6b7280]";
    let select = "h-9 rounded border border-[#e5e7eb] bg-white px-2 text-sm normal-case tracking-normal text-[#111827]";
    Ok(view! {
        <div class="mb-6 flex items-center gap-3">
            <a
                href="#filters"
                data-filters-open="true"
                class="inline-flex h-8 items-center gap-2 rounded bg-[#f3f4f6] px-3 font-medium hover:bg-[#e5e7eb]"
            >
                "Filters"
                if active > 0 {
                    <span
                        class="rounded-full bg-[#0066ff] px-1.5 text-xs text-white"
                        data-active-filters=(active)
                    >
                        (active)
                    </span>
                }
            </a>
            if !panel.status.is_empty() {
                <span class="text-[#6b7280]">
                    (format!("status: {}", panel.status))
                </span>
            }
            if !panel.repo.is_empty() {
                <span class="text-[#6b7280]">(format!("repo: {}", panel.repo))</span>
            }
        </div>
        <div
            id="filters"
            class="group pointer-events-none fixed inset-0 z-20 target:pointer-events-auto"
        >
            <a
                href="#"
                aria-label="Close filters"
                class="absolute inset-0 bg-black/20 opacity-0 transition-opacity group-target:opacity-100"
            ></a>
            <form
                method="get"
                action=(&panel.action)
                data-filters="true"
                class="absolute right-0 top-0 flex h-full w-80 translate-x-full flex-col gap-5 bg-white p-6 transition-transform group-target:translate-x-0"
            >
                <div class="flex items-center justify-between">
                    <h2 class="text-base font-semibold">"Filters"</h2>
                    <a href="#" class="text-[#6b7280] hover:text-[#111827]">"Close"</a>
                </div>
                <label class=(label)>
                    "Status"
                    <select name="status" class=(select)>
                        <option value="all">"All statuses"</option>
                        for (status, count) in &panel.statuses {
                            <option
                                value=(*status)
                                selected=((panel.status == *status).then_some("selected"))
                            >
                                (format!("{status} ({count})"))
                            </option>
                        }
                    </select>
                </label>
                <label class=(label)>
                    "Repo"
                    <select name="repo" class=(select)>
                        <option value="">"All repos"</option>
                        for repo in &panel.repos {
                            <option
                                value=(repo)
                                selected=((panel.repo == *repo).then_some("selected"))
                            >
                                (repo)
                            </option>
                        }
                    </select>
                </label>
                <div class="flex items-center gap-4">
                    <button
                        type="submit"
                        class="h-9 rounded bg-[#0066ff] px-4 text-sm font-medium text-white hover:opacity-90"
                    >
                        "Apply"
                    </button>
                    if active > 0 {
                        <a
                            href=(&panel.action)
                            data-reset="true"
                            class="text-sm text-[#6b7280] hover:text-[#111827]"
                        >
                            "Reset"
                        </a>
                    }
                </div>
            </form>
        </div>
    })
}

pub struct Pager {
    pub page: usize,
    pub total: usize,
    pub from: usize,
    pub to: usize,
    pub prev: Option<String>,
    pub next: Option<String>,
}

#[component]
pub async fn pager(cx: &Cx, pager: &Pager) -> Result<impl View> {
    Ok(view! {
        if pager.total > 0 {
            <div
                class="mt-6 flex items-center justify-between pt-4 text-[#6b7280]"
                data-pager=(pager.page)
            >
                <span>
                    (format!("Showing {}-{} of {}", pager.from, pager.to, pager.total))
                </span>
                <span class="flex gap-2">
                    if let Some(prev) = &pager.prev {
                        <a
                            href=(prev)
                            data-prev="true"
                            class="rounded bg-[#f3f4f6] px-3 py-1.5 font-medium text-[#111827] hover:bg-[#e5e7eb]"
                        >
                            "Previous"
                        </a>
                    }
                    if let Some(next) = &pager.next {
                        <a
                            href=(next)
                            data-next="true"
                            class="rounded bg-[#f3f4f6] px-3 py-1.5 font-medium text-[#111827] hover:bg-[#e5e7eb]"
                        >
                            "Next"
                        </a>
                    }
                </span>
            </div>
        }
    })
}

#[component]
pub async fn heading(cx: &Cx, title: &str, count: Option<usize>) -> Result<impl View> {
    Ok(view! {
        <div class="mb-6 flex items-baseline gap-3">
            <h1 class="text-2xl font-semibold tracking-tight">(title)</h1>
            if let Some(count) = count {
                <span class="text-sm text-[#6b7280]">(count)</span>
            }
        </div>
    })
}

#[derive(Deserialize, Default)]
pub struct Filter {
    pub status: Option<String>,
    pub repo: Option<String>,
    pub page: Option<usize>,
    #[serde(skip)]
    default: &'static str,
}

impl Filter {
    pub fn read(cx: &Cx) -> Filter {
        topcoat::router::parse_query_params::<Filter>(cx).unwrap_or_default()
    }

    pub fn defaulting(mut self, status: &'static str) -> Filter {
        self.default = status;
        self
    }

    pub fn status(&self) -> &str {
        match self.status.as_deref() {
            None => self.default,
            Some("all") => "",
            Some(status) => status,
        }
    }

    pub fn repo(&self) -> &str {
        self.repo.as_deref().unwrap_or("")
    }

    fn href(&self, base: &str, page: usize) -> String {
        let mut query = Vec::new();
        if !self.status().is_empty() {
            query.push(format!("status={}", self.status().replace(' ', "+")));
        } else if !self.default.is_empty() {
            query.push("status=all".to_owned());
        }
        if !self.repo().is_empty() {
            query.push(format!("repo={}", self.repo().replace('/', "%2F")));
        }
        if page > 1 {
            query.push(format!("page={page}"));
        }
        if query.is_empty() {
            base.to_owned()
        } else {
            format!("{base}?{}", query.join("&"))
        }
    }

    pub fn panel(
        &self,
        base: &str,
        statuses: Vec<(&'static str, usize)>,
        repos: Vec<String>,
    ) -> Panel {
        Panel {
            action: base.to_owned(),
            statuses,
            repos,
            status: self.status().to_owned(),
            repo: self.repo().to_owned(),
        }
    }

    pub fn window(&self, base: &str, total: usize) -> (std::ops::Range<usize>, Pager) {
        let pages = total.div_ceil(PAGE).max(1);
        let page = self.page.unwrap_or(1).clamp(1, pages);
        let start = (page - 1) * PAGE;
        let end = (start + PAGE).min(total);
        (
            start..end,
            Pager {
                page,
                total,
                from: start + 1,
                to: end,
                prev: (page > 1).then(|| self.href(base, page - 1)),
                next: (page < pages).then(|| self.href(base, page + 1)),
            },
        )
    }
}

pub fn repo_of(id: &str) -> &str {
    id.rsplit_once('#').map_or(id, |(repo, _)| repo)
}

pub fn ago(at: Timestamp, now: Timestamp) -> String {
    let seconds = (now - at).get_seconds().max(0);
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

pub fn clock(at: Timestamp) -> String {
    at.strftime("%Y-%m-%d %H:%M").to_string()
}

#[layout("/")]
async fn shell(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let path = uri(cx).path().to_owned();
    let session = try_context::<Session>(cx);
    let items: Vec<(&str, &str, bool)> = NAV
        .iter()
        .map(|(href, label)| {
            let current = if *href == "/" {
                path == "/" || path.starts_with("/threads")
            } else {
                path == *href || path.starts_with(&format!("{href}/"))
            };
            (*href, *label, current)
        })
        .collect();
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <title>"Chaudiere"</title>
                <link rel="icon" type="image/svg+xml" href=(asset!("src/logo.svg"))>
                <link rel="preconnect" href="https://fonts.googleapis.com">
                <link
                    rel="stylesheet"
                    href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&display=swap"
                >
                <link rel="stylesheet" href=(tailwind::stylesheet!())>
                topcoat::dev::script()
            </head>
            <body
                class="bg-white font-[Inter,ui-sans-serif,system-ui,sans-serif] text-sm text-[#111827] antialiased"
            >
                if let Some(session) = session {
                    <header
                        class="sticky top-0 z-10 border-b border-[#e5e7eb] bg-white"
                    >
                        <div class="flex h-14 items-center gap-8 px-4">
                            <a
                                href="/"
                                class="flex items-center gap-2 text-base font-semibold"
                            >
                                <img src=(asset!("src/logo.svg")) alt="" class="h-5">
                                "Chaudiere"
                            </a>
                            <nav class="flex h-full items-center gap-6 font-semibold">
                                for (href, label, current) in items {
                                    <a
                                        href=(href)
                                        aria-current=(if current { "page" } else { "false" })
                                        class=(if current {
                                            "flex h-full items-center border-b-2 border-[#0066ff] pt-0.5 text-[#0066ff]"
                                        } else {
                                            "flex h-full items-center border-b-2 border-transparent pt-0.5 text-[#6b7280] hover:text-[#111827]"
                                        })
                                    >
                                        (label)
                                    </a>
                                }
                            </nav>
                            <form
                                method="post"
                                action="/sign-out"
                                class="ml-auto flex items-center gap-4 text-[#6b7280]"
                            >
                                <span data-login=(&session.login)>(&session.login)</span>
                                <button class="font-medium hover:text-[#111827]">
                                    "Sign out"
                                </button>
                            </form>
                        </div>
                    </header>
                }
                (slot)
            </body>
        </html>
    })
}

#[route(GET "/health", with(Public))]
async fn health(cx: &Cx) -> Result<&'static str> {
    database::ping(&crate::db(cx)).await?;
    Ok("ok")
}
