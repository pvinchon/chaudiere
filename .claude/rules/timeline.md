---
paths:
  - "apps/service/src/timeline.rs"
  - "platform/database/src/activity.rs"
  - "e2e/tests/timeline.spec.ts"
---

# Timeline

- A thread is a list of activities, shown in time order on `/threads/{id}` with when, who and what; long text folds in a `<details>`. Posts, steps and state changes keep their own tables and are read into it (state changes without the queued and running churn, status comments without their edits); everything else that happens to a thread (CI results, label and status comment changes, admin actions) is recorded in `activities` with `database::record`.
- The page is read-only and live through Datastar, as Topcoat recommends: it subscribes to `/threads/{id}/live`, a server-sent event stream that first morphs the whole list, then every half second appends new activities and morphs changed ones by id, so folds the reader opened stay open.
- Status comments link to it through `DASHBOARD_URL` (default `http://localhost:$PORT`), the address developers reach the dashboard on.
