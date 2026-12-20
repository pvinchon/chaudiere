---
paths:
  - "apps/service/src/agents.rs"
  - "apps/service/src/proxy.rs"
  - "apps/service/src/inbox.rs"
  - "apps/service/src/issues.rs"
  - "prompts/**"
  - "e2e/support/fake-agent.mjs"
  - "e2e/support/threads.ts"
  - "apps/service/src/workers.rs"
  - "apps/service/src/admin.rs"
  - "e2e/tests/admin.spec.ts"
  - "e2e/tests/failures.spec.ts"
  - "e2e/tests/filters.spec.ts"
  - "e2e/tests/workers.spec.ts"
---

# Agents and threads

- One thread per issue, created by a new post (an opened issue or pull request, a created comment) that mentions `@$GITHUB_APP_SLUG` outside quotes and code, by someone with write access. An author association of OWNER, MEMBER or COLLABORATOR settles it; otherwise the code host is asked for the author's permission on the repo, because GitHub shows a private org member to the App as a CONTRIBUTOR. Edits and the bot's own posts never start work.
- The bot reacts 👀 on every post it will read, once the delivery is stored and before any agent work: the issue or PR that mentions it, any writer's mention, and any later writer's comment on a thread that is not done or cancelled. Never on posts from people without write access, posts with no thread, its own posts or edits. A failed reaction is logged and never fails the delivery.
- The issue and the thread's current PR carry one state label, `<app>: <label>` where `<app>` is `GITHUB_APP_SLUG` without `-bot`: queued (also a running thread whose lease expired), working, needs interview, needs review, stuck (waiting after retries, blocked, crashed), needs admin (blocked by screener, paused, out of tokens), done; none once cancelled. The worker's tick reconciles them: it compares each with the labels the last issue or PR webhook reported (stored in `labels`; a payload without labels changes nothing) and calls the code host only on a difference, so a label changed by hand is put back and other labels are left alone. A closed PR that is no longer the thread's and still has a state label gets done. Labels are created in the repo with their colour before first use.
- The issue and each of the thread's PRs carry one status comment, posted once and edited in place by the same tick (stored in `statuses`, compared without its heartbeat line so it changes only with the state, step or latest summary): the state label, step, what it waits on (saying when only an admin can help), why it stopped, the PR, the latest summary and the last heartbeat. The dashboard marks it `data-status`. On GitHub the bot otherwise posts only conversation: questions, escalations, crash and cancel notices, admin comments.
- A thread has a state (the glossary's, in `ThreadState`) and a stage: the agent it runs next. A writer's post on a thread waiting on the user queues it again, except once its PR waits to be merged: then only a mention does, and it runs the interviewer to steer the work on the same PR. A mention on a done or cancelled thread restarts it at the interview.
- A post on the bot's PR belongs to its issue's thread (found by the thread's `pull`). Agents see the issue's and the PR's comments together, each marked with where it was written, and the interviewer answers on the issue where it was last asked.
- The thread is queued in the same transaction as the delivery that asked for it, so a redelivered webhook never queues it twice. Each instance runs a pool of `WORKERS` slots: it polls every `POLL_MS` (or sooner when kicked) and claims a queued thread, or a running one whose lease has expired, with one conditional `UPDATE` that sets it running, leases it to the instance for `LEASE_SECONDS` and rotates its token. The heartbeat renews the leases of its running threads and records the instance for the workers page. A step runs only on a thread leased to this instance; after it, the next stage is claimed again. On SIGTERM an instance releases its threads back to the queue so another picks them up at once; a killed instance's threads wait for their leases to expire. Sessions in Postgres and the pushed branch are all another instance needs to resume.
- Every step starts by screening what nobody has screened yet: the issue's body and comments are marked screened only once the screener passes them, and a change to their text unmarks them. Nothing unscreened reaches another agent. A flag posts the screener's general reason and blocks the thread until an admin unblocks it on the issues page, which marks everything screened and posts a comment.
- Admins act on a thread from the issues page: pause, kill (cancelled), retry (queued at the same stage, attempts reset) and unblock, each offered only in the states it applies to and each posting a comment on the thread's issue. A worker whose thread is paused, killed or leased to someone else aborts its step, killing the agent.
- Agents answer with a JSON object that the runner acts on: the screener with `flagged` and `reason`, the interviewer with `action` (`ask` waits on the user, `start` moves to the tester) and `comment`.
- An agent is a Claude Code compatible CLI (`AGENT_COMMAND`), run in a folder of its own with a cleared environment: `PATH`, `HOME`, `ANTHROPIC_BASE_URL`, `ANTHROPIC_API_KEY` holding the thread's token, and `GH_TOKEN` scoped to the one repo. No service secret ever reaches it.
- The agent reaches Claude only through the proxy at `/proxy/anthropic`, which accepts a thread's token while that thread is running and swaps in the real credential: `CLAUDE_CODE_OAUTH_TOKEN` (a Claude subscription, used for live tests) when set, otherwise `ANTHROPIC_API_KEY`. The token changes at every step. Agents keep Claude Code's own system prompt and get theirs appended, which subscription requests need.
- Each agent's prompt is `prompts/<agent>.md`, with its model in the frontmatter, so prompt and model change together.
- One session per issue and agent, stored in Postgres after each run and resumed with only the messages that arrived since. The screener never resumes: it judges each batch fresh.
- Every agent run is a step, recorded with its outcome. A run that fails crashes the thread, with the error as the thread's tooltip, and posts the (truncated) error on the issue. A Claude usage-limit or credit error instead marks the thread out of tokens, after saving the session, so a retry carries on in it.
- The issues page keeps every issue, with quick filters (`?filter=`): all, active (queued or running), and one per state of the brief's list. Each thread shows its state history from `state_changes`, without the queued and running churn between steps.
- Closing the issue or PR (without merging) cancels its thread with the reason as its error; the worker drops it on its next tick. Nothing is deleted.
- Tier 2 runs the same code with `e2e/support/fake-agent.mjs` as the CLI and a local stand-in for the Anthropic API. Tests script it from the issue body with a fenced `fake-agent` JSON block (answers per agent and turn); the fake screener flags any message containing `fake-attack`.
