---
paths:
  - "apps/service/src/agents.rs"
  - "apps/service/src/proxy.rs"
  - "apps/service/src/inbox.rs"
  - "apps/service/src/threads.rs"
  - "prompts/**"
  - "e2e/support/fake-agent.mjs"
  - "e2e/support/tasks.ts"
  - "apps/service/src/workers.rs"
  - "apps/service/src/admin.rs"
  - "e2e/tests/admin.spec.ts"
  - "e2e/tests/failures.spec.ts"
  - "e2e/tests/filters.spec.ts"
  - "e2e/tests/workers.spec.ts"
---

# Agents and tasks

- One task per thread, created by a new post (an opened issue or pull request, a created comment) that mentions `@$GITHUB_APP_SLUG` outside quotes and code, by someone with write access. An author association of OWNER, MEMBER or COLLABORATOR settles it; otherwise the code host is asked for the author's permission on the repo, because GitHub shows a private org member to the App as a CONTRIBUTOR. Edits and the bot's own posts never start work.
- A task has a state (the glossary's, in `TaskState`) and a stage: the agent it runs next. A writer's post on a task waiting on the user queues it again, except once its PR waits to be merged: then only a mention does, and it runs the interviewer to steer the work on the same PR. A mention on a done or cancelled task restarts it at the interview.
- A post on the bot's PR belongs to its issue's task (found by the task's `pull`). Agents see the issue's and the PR's comments together, each marked with where it was written, and the interviewer answers on the thread where it was last asked.
- The task is queued in the same transaction as the event that asked for it, so a redelivered webhook never queues it twice. Each instance runs a pool of `WORKERS` slots: it polls every `POLL_MS` (or sooner when kicked) and claims a queued task, or a running one whose lease has expired, with one conditional `UPDATE` that sets it running, leases it to the instance for `LEASE_SECONDS` and rotates its token. The heartbeat renews the leases of its running tasks and records the instance for the workers page. A step runs only on a task leased to this instance; after it, the next stage is claimed again. On SIGTERM an instance releases its tasks back to the queue so another picks them up at once; a killed instance's tasks wait for their leases to expire. Sessions in Postgres and the pushed branch are all another instance needs to resume.
- Every step starts by screening what nobody has screened yet: the thread's body and comments are marked screened only once the screener passes them, and a change to their text unmarks them. Nothing unscreened reaches another agent. A flag posts the screener's general reason and blocks the task until an admin unblocks it on the threads page, which marks everything screened and posts a comment.
- Admins act on a task from the threads page: pause, kill (cancelled), retry (queued at the same stage, attempts reset) and unblock, each offered only in the states it applies to and each posting a comment on the task's thread. A worker whose task is paused, killed or leased to someone else aborts its step, killing the agent.
- Agents answer with a JSON object that the runner acts on: the screener with `flagged` and `reason`, the interviewer with `action` (`ask` waits on the user, `start` moves to the tester) and `comment`.
- An agent is a Claude Code compatible CLI (`AGENT_COMMAND`), run in a folder of its own with a cleared environment: `PATH`, `HOME`, `ANTHROPIC_BASE_URL`, `ANTHROPIC_API_KEY` holding the task's token, and `GH_TOKEN` scoped to the one repo. No service secret ever reaches it.
- The agent reaches Claude only through the proxy at `/proxy/anthropic`, which accepts a task's token while that task is running and swaps in the real credential: `CLAUDE_CODE_OAUTH_TOKEN` (a Claude subscription, used for live tests) when set, otherwise `ANTHROPIC_API_KEY`. The token changes at every step. Agents keep Claude Code's own system prompt and get theirs appended, which subscription requests need.
- Each agent's prompt is `prompts/<agent>.md`, with its model in the frontmatter, so prompt and model change together.
- One session per thread and agent, stored in Postgres after each run and resumed with only the messages that arrived since. The screener never resumes: it judges each batch fresh.
- Every agent run is a step, recorded with its outcome. A run that fails crashes the task, with the error as the task's tooltip, and posts the (truncated) error on the thread. A Claude usage-limit or credit error instead marks the task out of tokens, after saving the session, so a retry carries on in it.
- The threads page keeps every thread, with quick filters (`?filter=`): all, active (queued or running), and one per state of the brief's list. Each task shows its state history from `state_changes`, without the queued and running churn between steps.
- Closing the issue or PR (without merging) cancels its task with the reason as its error; the worker drops it on its next tick. Nothing is deleted.
- Tier 2 runs the same code with `e2e/support/fake-agent.mjs` as the CLI and a local stand-in for the Anthropic API. Tests script it from the issue body with a fenced `fake-agent` JSON block (answers per agent and turn); the fake screener flags any message containing `fake-attack`.
