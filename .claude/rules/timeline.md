---
paths:
  - "apps/service/src/timeline.rs"
  - "platform/database/src/activity.rs"
  - "platform/database/src/run_event.rs"
  - "e2e/support/fake-agent.mjs"
  - "e2e/tests/timeline.spec.ts"
---

# Timeline

- A thread is a list of activities, shown in time order on `/threads/{id}` with when, who and what; long text folds in a `<details>`. Posts, steps and state changes keep their own tables and are read into it (state changes without the queued and running churn, status comments without their edits); everything else that happens to a thread (CI results, label and status comment changes, admin actions) is recorded in `activities` with `database::record`.
- The page is read-only and live through Datastar, as Topcoat recommends: it subscribes to `/threads/{id}/live`, a server-sent event stream that first morphs the whole list, then every half second appends new activities and morphs changed lines by id. Every fold carries `data-preserve-attr="open"`, so a fold the reader opened stays open through any morph, including the first, which can land after the reader has already clicked.
- A step is one line: agent, outcome, duration and summary. Its fold holds the run: the CLI runs with `--output-format stream-json --verbose`, and each line it prints is stored in `run_events` as it arrives (Claude's text, each tool call with its input, each tool output), after the run's proxy token is replaced by `***`. Output shows its first 50 lines with the rest one more click away. Live, a step's line is patched on its own and new events are appended into `#run-<step>`, so an open run keeps streaming in.
- Status comments link to it through `DASHBOARD_URL` (default `http://localhost:$PORT`), the address developers reach the dashboard on.
