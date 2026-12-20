use std::collections::BTreeMap;

use database::{StateChange, Step, Thread, ThreadState};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, view},
};

use crate::agents::{CI_FIXER, IMPLEMENTER, TESTER};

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

fn ms(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_millisecond() - from.as_millisecond()).max(0)
}

fn split(changes: &[&StateChange], steps: &[&Step], now: Timestamp) -> Split {
    let mut split = Split::default();
    for (at, change) in changes.iter().enumerate() {
        let end = changes.get(at + 1).map_or(now, |next| next.at);
        let spent = ms(change.at, end);
        match change.state {
            ThreadState::Queued => split.queued += spent,
            ThreadState::WaitingOnUser | ThreadState::Blocked | ThreadState::BlockedByScreener => {
                split.waiting += spent
            }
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

fn shown(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{}.{}s", seconds, (ms % 1000) / 100)
    }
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
    for thread in &threads {
        let mine: Vec<&StateChange> = changes
            .iter()
            .filter(|c| c.thread_id == thread.id)
            .collect();
        let ran: Vec<&Step> = steps.iter().filter(|s| s.thread_id == thread.id).collect();
        let split = split(&mine, &ran, now);
        overall.add(&split);
        rows.push((thread.issue_id.clone(), split));
    }
    rows.insert(0, ("overall".to_owned(), overall));
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Metrics"</h1>
            for (name, split) in &rows {
                <section class="mt-6" data-metrics=(name)>
                    <h2 class="font-medium">(name)</h2>
                    <dl class="mt-2 grid grid-cols-2 gap-x-6 text-sm">
                        <dt>"Queued"</dt>
                        <dd data-metric="queued" data-ms=(split.queued)>
                            (shown(split.queued))
                        </dd>
                        <dt>"Waiting on a human"</dt>
                        <dd data-metric="waiting" data-ms=(split.waiting)>
                            (shown(split.waiting))
                        </dd>
                        for (agent, spent) in &split.working {
                            <dt>(format!("Agent working: {agent}"))</dt>
                            <dd
                                data-metric=(format!("working:{agent}"))
                                data-ms=(*spent)
                            >
                                (shown(*spent))
                            </dd>
                        }
                        <dt>"Retries"</dt>
                        <dd
                            data-metric="retries"
                            data-count=(split.retries)
                            data-ms=(split.retry_ms)
                        >
                            (format!("{} ({})", split.retries, shown(split.retry_ms)))
                        </dd>
                    </dl>
                </section>
            }
        </main>
    })
}
