---
paths:
  - "apps/service/src/metrics.rs"
  - "platform/database/src/state_change.rs"
  - "e2e/tests/metrics.spec.ts"
---

# Metrics

- A Postgres trigger records every change of a thread's state in `state_changes`, so no code path can forget to. Agent working time comes from the recorded steps.
- `/metrics` splits each thread's time, and the sum over all threads, into queued, waiting on a human (waiting on the user, blocked, blocked by the screener), agent working time per agent, and retries: builder runs after the first, counted and timed. Time in the current state runs up to now. Nothing is stored that can be derived.
