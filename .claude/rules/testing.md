---
paths:
  - "e2e/**"
  - "platform/checks/**"
  - "Makefile"
  - ".claude/hooks/**"
---

# Testing

- Three tiers, each run only when the faster one passes: `make check` (format, clippy, unit tests and the repository checks), `make e2e` (the service against fakes, in a browser), `make live` (real GitHub and Claude).
- A full run of a tier that passes writes the git tree it ran on to `passed-<tier>` in the git dir; a run with `ARGS` does not. The Claude Stop hook runs `make check` itself, and compares trees to tell whether `make e2e` and `make live` passed on the current code. It sends the agent back with what is missing from "Done" in `AGENTS.md`, once per tree and list, because an agent also stops to ask a question.
- Repository-wide rules live as tests in `platform/checks`, so CI and the Claude Stop hook enforce them: no comments, no AI typography, no secrets, no co-author lines in commit messages, and no mention of the plan's slices in commit messages or branch names.
- Every e2e test starts its own service on a free port with its own database, and drops it afterwards. Nothing is shared between tests, so they run in parallel.
- `docker.spec.ts` runs the real image and Compose file with the fake code host, the fake agent and a stand-in tunnel, so `make e2e` builds the image first. It picks its own subnet, because a machine with many Compose projects has no default network left to give.
- Playwright records video of every test; recordings are kept as artifacts for review instead of clicking through by hand.
- Live tests only touch `$TEST_ORG` repos whose names start with this checkout's prefix, `t-` and six hex characters of a hash of the checkout path. Repos without the prefix are never touched, so builders never clean up each other's work.
- Live tests and the demo share one seed, `e2e/live/seed.ts`: a small app of shell scripts and a backlog of issues. Specs add the bot mention and any case-specific trap on top. The fake e2e tests keep their payloads inline, because there the data is the test.
- `make demo` runs the service on the dev database against real GitHub and Claude, with webhooks through the live tunnel. It creates `$TEST_ORG/demo-<prefix without its dash>` from the seed when missing, with the backlog opened unmentioned, so the sweeper never matches it. `make demo-reset` deletes that repo, the demo's data folder and the dev database. It takes the live lock, so it never runs alongside `make live`.
- What a live test asks of Claude has one sensible answer, unless the test is about asking. Given two that contradict each other, Claude rightly stops to ask, and the test passes only by luck.
- Test repos are public, so the recordings can show GitHub pages without signing in.
- Every live test deletes what it created, pass or fail. The `live-setup` project sweeps this checkout's repos older than two hours, left by runs that died.
- Live tests run one at a time (`--workers=1`), because the sweeper and, later, the App's single webhook URL are shared.
- e2e time budgets are sized for a machine more loaded than CI (2 workers on 4 cores): before trusting a change to timing, leases or the live stream, run `make e2e ARGS="--repeat-each 3 --workers <cores>"`, one worker per core, and it must pass. Short leases in tests are at least 5 seconds, so a starved machine never lapses one by accident.
