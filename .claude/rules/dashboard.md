---
paths:
  - "apps/service/src/dashboard.rs"
  - "apps/service/src/threads.rs"
  - "apps/service/src/issues.rs"
  - "apps/service/src/workers.rs"
  - "apps/service/src/metrics.rs"
  - "apps/service/src/settings.rs"
  - "e2e/tests/lists.spec.ts"
---

# Dashboard

- The dashboard is behind sign-in (see `sign-in.md`); the top bar shows only with a session.
- The logo is one file, `apps/service/src/logo.svg`, used by the top bar, the sign-in page and the browser tab. `brand/bot.svg` is the same flame with eyes; `brand/bot.png` is made from it and uploaded by hand when `make demo-init` or `make docker-init` asks.
- One layout in `dashboard.rs` (56px bar, nav Threads, Issues, PRs, Metrics, Workers, Settings, content almost edge to edge) and shared pieces: the status pill, the filters panel, the pager and the heading. Pages use them; white page, hairlines, no shadows, one accent `#0066ff`. Borders are kept to the top bar and form inputs; cards and buttons use light fills. Colour appears elsewhere only in status pills, charts and the thread page's map and sections, which use the pill's colours. Blue text is a link, never an action: an action is a light grey button, or in a list row small grey underlined text by the pill.
- The settings page shows a repo's sync with the same pill: synced as done, syncing as working, failed as stuck, waiting as queued. Its sync action is left out while a sync is running or due.
- A thread's status is its GitHub state label (`state_label`, or cancelled), with the label colours. The threads list is `/`; filters are a GET form (status and repo selects), so pages stay plain server-rendered HTML. Issues and PRs without a thread have the status `not picked up`; `/issues` defaults to that status, which there leaves closed issues out, and `/pulls` to open PRs (`status=all` shows everything). A row's details show the last five messages, ellipsed. Lists show 24 items per page, with `?page=` and Previous and Next links that keep the filters.
- Rows carry `data-*` attributes the e2e tests read: `data-issue`, `data-thread` (only on the issue's own thread), `data-pill`, `data-filters`, `data-pager`, `data-metrics`, `data-metric`.
- Metrics charts are inline SVG and CSS, built from the same derivations as the metrics rule; the legend of the time-split bars toggles steps on and off (`apps/service/src/metrics.js`), and the bars rescale to what is shown. Trends are weekly averages by the week a thread started.
