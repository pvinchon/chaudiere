---
paths:
  - "e2e/**"
  - "platform/checks/**"
  - "Makefile"
---

# Testing

- Three tiers, each run only when the faster one passes: `make check` (format, clippy, unit tests and the repository checks), `make e2e` (the service against fakes, in a browser), `make live` (real GitHub and Claude).
- Repository-wide rules live as tests in `platform/checks`, so CI and the Claude Stop hook enforce them: no comments, no AI typography, no secrets, no co-author lines in commit messages, and no mention of the plan's slices in commit messages or branch names.
- Every e2e test starts its own service on a free port with its own database, and drops it afterwards. Nothing is shared between tests, so they run in parallel.
- Playwright records video of every test; recordings are kept as artifacts for review instead of clicking through by hand.
- Live tests only touch `$TEST_ORG` repos whose names start with this checkout's prefix, `t-` and six hex characters of a hash of the checkout path. Repos without the prefix are never touched, so builders never clean up each other's work.
- Test repos are public, so the recordings can show GitHub pages without signing in.
- Every live test deletes what it created, pass or fail. The `live-setup` project sweeps this checkout's repos older than two hours, left by runs that died.
- Live tests run one at a time (`--workers=1`), because the sweeper and, later, the App's single webhook URL are shared.
