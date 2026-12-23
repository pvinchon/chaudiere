use std::collections::BTreeMap;

use database::{StateChange, Step, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    asset::asset,
    context::Cx,
    router::page,
    view::{View, component, view},
};

use crate::{
    agents::{
        CI_FIXER, IMPLEMENTATION_REVIEWER, IMPLEMENTER, INTERVIEWER, PLANNER, REBASER,
        TEST_REVIEWER, TESTER,
    },
    dashboard::{heading, status_of},
};

#[derive(Default)]
struct Split {
    queued: i64,
    waiting: i64,
    working: BTreeMap<String, i64>,
    retries: i64,
    retry_ms: i64,
}

impl Split {
    fn add(&mut self, other: &Split) {
        self.queued += other.queued;
        self.waiting += other.waiting;
        for (agent, ms) in &other.working {
            *self.working.entry(agent.clone()).or_default() += ms;
        }
        self.retries += other.retries;
        self.retry_ms += other.retry_ms;
    }
}

pub fn ms(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_millisecond() - from.as_millisecond()).max(0)
}

fn split(changes: &[&StateChange], steps: &[&Step], now: Timestamp) -> Split {
    let mut split = Split::default();
    for (at, change) in changes.iter().enumerate() {
        let end = changes.get(at + 1).map_or(now, |next| next.at);
        let spent = ms(change.at, end);
        match change.state {
            ThreadState::Queued => split.queued += spent,
            ThreadState::WaitingOnUser | ThreadState::Blocked => split.waiting += spent,
            _ => {}
        }
    }
    let mut runs: BTreeMap<&str, i64> = BTreeMap::new();
    for step in steps {
        let spent = ms(step.started_at, step.finished_at.unwrap_or(now));
        *split.working.entry(step.agent.clone()).or_default() += spent;
        let run = runs.entry(step.agent.as_str()).or_default();
        *run += 1;
        if *run > 1 && matches!(step.agent.as_str(), TESTER | IMPLEMENTER | CI_FIXER) {
            split.retries += 1;
            split.retry_ms += spent;
        }
    }
    split
}

pub fn shown(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{}.{}s", seconds, (ms % 1000) / 100)
    }
}

const ORDER: [(&str, &str, &str); 8] = [
    (INTERVIEWER, "interviewer", "#1d76db"),
    (TESTER, "tester", "#0e8a16"),
    (TEST_REVIEWER, "test reviewer", "#fbca04"),
    (IMPLEMENTER, "implementer", "#f9a03f"),
    (
        IMPLEMENTATION_REVIEWER,
        "implementation reviewer",
        "#b60205",
    ),
    (CI_FIXER, "CI fixer", "#6366f1"),
    (REBASER, "rebaser", "#8b5cf6"),
    (PLANNER, "planner", "#ec4899"),
];
const WAITING: &str = "#9ca3af";
const OTHER: &str = "#d1d5db";
const WEEK: i64 = 7 * 86_400;
const WEEKS: usize = 12;

struct Bar {
    scope: String,
    split: Split,
    total: i64,
}

struct Series {
    title: &'static str,
    unit: &'static str,
    dots: Vec<(f64, f64, String)>,
    line: String,
}

struct Weekly {
    threads: f64,
    working: f64,
    waiting: f64,
    retries: f64,
    fixes: f64,
}

fn series(title: &'static str, unit: &'static str, points: Vec<(String, f64)>) -> Series {
    let top = points
        .iter()
        .map(|(_, value)| *value)
        .fold(0.0, f64::max)
        .max(f64::MIN_POSITIVE);
    let dots: Vec<(f64, f64, String)> = points
        .iter()
        .enumerate()
        .map(|(at, (label, value))| {
            let x = if points.len() == 1 {
                150.0
            } else {
                at as f64 * 300.0 / (points.len() - 1) as f64
            };
            (
                x,
                90.0 - value / top * 80.0,
                format!("{label}: {value:.1} {unit}"),
            )
        })
        .collect();
    let line = dots
        .iter()
        .map(|(x, y, _)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    Series {
        title,
        unit,
        dots,
        line,
    }
}

fn segments(split: &Split) -> Vec<(String, &'static str, &'static str, i64)> {
    let mut parts = Vec::new();
    for (agent, label, color) in ORDER {
        if let Some(spent) = split.working.get(agent) {
            parts.push((format!("working:{agent}"), label, color, *spent));
        }
    }
    for (agent, spent) in &split.working {
        if !ORDER.iter().any(|(known, _, _)| known == agent) {
            parts.push((format!("working:{agent}"), "other", OTHER, *spent));
        }
    }
    parts.push((
        "waiting".to_owned(),
        "waiting on people",
        WAITING,
        split.waiting,
    ));
    parts
}

#[component]
async fn trend(cx: &Cx, series: &Series) -> Result<impl View> {
    Ok(view! {
        <div class="rounded-lg bg-[#f9fafb] p-5" data-trend=(series.title)>
            <div class="mb-4 flex items-center justify-between">
                <span class="font-medium">(series.title)</span>
                <span class="text-xs text-[#6b7280]">(series.unit)</span>
            </div>
            if series.dots.is_empty() {
                <p class="py-10 text-[#6b7280]">"No thread yet."</p>
            } else {
                <svg viewBox="0 0 300 100" class="h-36 w-full overflow-visible">
                    <line
                        x1="0"
                        y1="90"
                        x2="300"
                        y2="90"
                        stroke="#e5e7eb"
                        stroke-width="1"
                    ></line>
                    <polyline
                        points=(&series.line)
                        fill="none"
                        stroke="#0066ff"
                        stroke-width="2"
                    ></polyline>
                    for (x, y, label) in &series.dots {
                        <circle
                            cx=(format!("{x:.1}"))
                            cy=(format!("{y:.1}"))
                            r="3"
                            fill="#ffffff"
                            stroke="#0066ff"
                            stroke-width="2"
                        >
                            <title>(label)</title>
                        </circle>
                    }
                </svg>
            }
        </div>
    })
}

#[component]
async fn tile(cx: &Cx, label: &str, value: &str) -> Result<impl View> {
    Ok(view! {
        <div class="rounded-lg bg-[#f9fafb] p-5">
            <div
                class="mb-1 text-xs font-medium uppercase tracking-wider text-[#6b7280]"
            >
                (label)
            </div>
            <div class="text-2xl font-semibold">(value)</div>
        </div>
    })
}

#[component]
async fn bar(cx: &Cx, row: &Bar, scale: i64, group: &str) -> Result<impl View> {
    let parts = segments(&row.split);
    Ok(view! {
        <div class="flex items-center gap-4" data-metrics=(&row.scope)>
            <span class="w-48 shrink-0 truncate font-mono text-xs text-[#6b7280]">
                (&row.scope)
            </span>
            <div
                class="flex h-6 flex-1 overflow-hidden rounded bg-[#f3f4f6]"
                data-bar=(group)
            >
                for (name, label, color, spent) in &parts {
                    <div
                        data-metric=(name)
                        data-seg=(name.strip_prefix("working:").unwrap_or(name))
                        data-ms=(*spent)
                        title=(format!("{label}: {}", shown(*spent)))
                        style=(format!(
                            "width:{:.2}%;background:{color}",
                            *spent as f64 * 100.0 / scale.max(1) as f64,
                        ))
                    ></div>
                }
            </div>
            <span class="w-64 shrink-0 text-xs text-[#6b7280]">
                "queued "
                <span data-metric="queued" data-ms=(row.split.queued)>
                    (shown(row.split.queued))
                </span>
                ", retries "
                <span
                    data-metric="retries"
                    data-count=(row.split.retries)
                    data-ms=(row.split.retry_ms)
                >
                    (format!("{} ({})", row.split.retries, shown(row.split.retry_ms)))
                </span>
            </span>
        </div>
    })
}

#[page("/metrics")]
async fn metrics(cx: &Cx) -> Result<impl View> {
    let mut db = crate::db(cx);
    let threads = Thread::all().exec(&mut db).await?;
    let mut changes = StateChange::all().exec(&mut db).await?;
    changes.sort_by_key(|change| change.id);
    let mut steps = Step::all().exec(&mut db).await?;
    steps.sort_by_key(|step| step.id);
    let now = Timestamp::now();
    let mut overall = Split::default();
    let mut rows = Vec::new();
    let mut weeks: BTreeMap<i64, Weekly> = BTreeMap::new();
    for thread in &threads {
        let mine: Vec<&StateChange> = changes
            .iter()
            .filter(|c| c.thread_id == thread.id)
            .collect();
        let ran: Vec<&Step> = steps.iter().filter(|s| s.thread_id == thread.id).collect();
        let split = split(&mine, &ran, now);
        overall.add(&split);
        let week = weeks
            .entry(thread.created_at.as_second().div_euclid(WEEK))
            .or_insert(Weekly {
                threads: 0.0,
                working: 0.0,
                waiting: 0.0,
                retries: 0.0,
                fixes: 0.0,
            });
        week.threads += 1.0;
        week.working += split.working.values().sum::<i64>() as f64 / 60_000.0;
        week.waiting += split.waiting as f64 / 60_000.0;
        week.retries += split.retries as f64;
        week.fixes += ran.iter().filter(|step| step.agent == CI_FIXER).count() as f64;
        let total = split.working.values().sum::<i64>() + split.waiting;
        rows.push(Bar {
            scope: thread.issue_id.clone(),
            split,
            total,
        });
    }
    let count = threads.len().max(1) as f64;
    let admin = threads
        .iter()
        .filter(|thread| status_of(thread, now) == "needs admin")
        .count();
    let tiles = [
        ("Threads", threads.len().to_string()),
        (
            "Agent time per thread",
            shown((overall.working.values().sum::<i64>() as f64 / count) as i64),
        ),
        (
            "Waiting on people per thread",
            shown((overall.waiting as f64 / count) as i64),
        ),
        (
            "Retries per thread",
            format!("{:.1}", overall.retries as f64 / count),
        ),
        (
            "Threads needing an admin",
            format!("{:.0}%", admin as f64 * 100.0 / count),
        ),
    ];
    let recent: Vec<(&i64, &Weekly)> = weeks.iter().rev().take(WEEKS).collect::<Vec<_>>();
    let recent: Vec<(&i64, &Weekly)> = recent.into_iter().rev().collect();
    let per_week = |pick: fn(&Weekly) -> f64| -> Vec<(String, f64)> {
        recent
            .iter()
            .map(|(week, data)| {
                let start = Timestamp::from_second(**week * WEEK).unwrap_or(now);
                (
                    format!("week of {}", start.strftime("%Y-%m-%d")),
                    pick(data) / data.threads,
                )
            })
            .collect()
    };
    let trends = [
        series(
            "Agent working time per thread",
            "min",
            per_week(|w| w.working),
        ),
        series(
            "Waiting on people per thread",
            "min",
            per_week(|w| w.waiting),
        ),
        series("Retries per thread", "runs", per_week(|w| w.retries)),
        series("CI fix attempts per thread", "runs", per_week(|w| w.fixes)),
    ];
    let scale = rows.iter().map(|row| row.total).max().unwrap_or(0);
    let overall_total = overall.working.values().sum::<i64>() + overall.waiting;
    let overall_bar = Bar {
        scope: "overall".to_owned(),
        split: overall,
        total: overall_total,
    };
    Ok(view! {
        <main class="px-4 pb-16 pt-8">
            <script type="module" src=(asset!("src/metrics.js"))></script>
            heading(title: "Metrics", count: None)
            <div class="mb-12 grid grid-cols-2 gap-4 md:grid-cols-5">
                for (label, value) in &tiles {
                    tile(label: label, value: value)
                }
            </div>
            <h2 class="text-lg font-semibold">"Are things getting better?"</h2>
            <p class="mb-4 text-[#6b7280]">
                "Weekly averages per thread, by the week it started."
            </p>
            <div class="mb-12 grid grid-cols-1 gap-6 md:grid-cols-2">
                for series in &trends {
                    trend(series: series)
                }
            </div>
            <h2 class="text-lg font-semibold">"Where does the time go?"</h2>
            <p class="mb-4 text-[#6b7280]">
                "Agent working time per step and waiting on people. Threads share one scale; the overall bar shows the mix. Click a step in the legend to hide it and compare the rest."
            </p>
            <div class="mb-6 flex flex-wrap gap-x-6 gap-y-2 text-xs">
                for (agent, label, color) in ORDER {
                    <button
                        type="button"
                        data-toggle=(agent)
                        aria-pressed="true"
                        class="flex items-center gap-2 rounded px-1.5 py-0.5 hover:bg-[#f3f4f6]"
                    >
                        <span
                            class="h-3 w-3 rounded-sm"
                            style=(format!("background:{color}"))
                        ></span>
                        (label)
                    </button>
                }
                <button
                    type="button"
                    data-toggle="waiting"
                    aria-pressed="true"
                    class="flex items-center gap-2 rounded px-1.5 py-0.5 hover:bg-[#f3f4f6]"
                >
                    <span
                        class="h-3 w-3 rounded-sm"
                        style=(format!("background:{WAITING}"))
                    ></span>
                    "waiting on people"
                </button>
            </div>
            <div class="space-y-4 rounded-lg bg-[#f9fafb] p-6">
                bar(row: &overall_bar, scale: overall_bar.total, group: "overall")
                for row in &rows {
                    bar(row: row, scale: scale, group: "threads")
                }
            </div>
        </main>
    })
}
