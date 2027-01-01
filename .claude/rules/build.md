---
paths:
  - "apps/service/src/agents.rs"
  - "apps/service/src/agents/build.rs"
  - "platform/codehost/src/fake.rs"
  - "prompts/tester.md"
  - "prompts/implementer.md"
  - "prompts/test_reviewer.md"
  - "prompts/implementation_reviewer.md"
  - "prompts/describer.md"
  - "prompts/ci_fixer.md"
  - "prompts/planner.md"
  - "prompts/rebaser.md"
  - "e2e/support/fake-host.ts"
  - "e2e/tests/build.spec.ts"
  - "e2e/tests/review.spec.ts"
  - "e2e/tests/describe.spec.ts"
  - "e2e/tests/ci.spec.ts"
  - "e2e/tests/merge.spec.ts"
  - "e2e/tests/steering.spec.ts"
  - "e2e/tests/their-pull.spec.ts"
  - "e2e/tests/rebase.spec.ts"
---

# Building to a PR

- After the interview a thread runs tester, test reviewer, implementer, implementation reviewer, each in the issue's own checkout on branch `chaudiere/<issue number>`, cut from the repo's default branch. The checkout is reused between steps. Its `origin` holds no token: the service fetches and pushes with a new repo-scoped token in the URL of each command, so nothing on disk holds it.
- Before an agent works in the checkout, the service runs `mise trust` and `mise install` when the repo has a mise config, and gives the agent mise's `PATH`, followed by the service's own, because `mise env` drops the tools the service itself got from mise, `claude` among them. Those agents run with permission prompts bypassed; sandboxing comes later.
- Agents never commit, push or call the code host, and hold no token that could. The service commits each build step's changes (`Add tests for #n`, `Implement #n`) as the bot, pushes, opens the PR after the first push, and stores every step's summary or verdict on the step and as the thread's latest, never posting it. A reviewer's checkout is reset after it runs.
- Reviewers get the diff against the default branch and answer `approved` and `reasons`. A rejection sends the work back to its builder with the reasons as feedback; an implementer that touches a file the tester committed is refused the same way, without committing. After `RETRY_CAP` attempts the bot asks the user on the issue and waits; their reply resumes the builder. After the implementation is approved the describer runs, then the thread waits on the user to merge.
- The bot opens its PRs as drafts (falling back to a ready PR where the repo refuses drafts). Every implementation approval, including after steering, runs the describer with the diff, the thread and every step's summary; it answers `description` with four sections (what and why, how to check it, where to look, left out). The service writes it as the bot's section of the PR body, between `<!-- chaudiere:description -->` markers at its end: a rewrite replaces only that section, so whatever anyone wrote outside it stays, on the bot's PRs and on other people's. On its own PR the section starts with `Part of #n`, and the PR is then marked ready for review; the bot never changes the draft status of someone else's PR. CI fixes and rebases leave the body alone.
- CI results arrive as `check_suite` completed webhooks, matched to a thread by its branch. One that was missed is sent again (see `webhooks.md`), and one older than the last is dropped. The latest result and the commit it ran on are stored on the thread whatever its state, and every arrival at waiting-to-merge checks them: CI that already failed on the current commit runs the CI fixer at once, so a result that lands mid-review is never lost. The CI fixer itself first checks that the stored failure ran on the checkout's head, and otherwise goes back to waiting, since a failure on an older commit, such as the tests-only one, can arrive after the PR already waits to be merged. A failure while the thread waits to be merged runs the CI fixer with the failing jobs' logs (the tail of each); it commits `Fix CI for #n`, pushes, and the thread waits again with one more attempt counted. Green CI resets the count. Once the count reaches `RETRY_CAP`, the next failure asks the user instead, and their reply runs the fixer again.
- Work ships as one PR unless the interviewer answers `start` with a `plan` of several parts, stored on the thread and shown on the dashboard. Every agent is told the plan and the current part. PRs say `Part of #n` and are titled `(part k of m)` when there is a plan; part k > 1 works on `chaudiere/<n>-<k>`, cut from the default branch after the previous part merged.
- A merged PR (any `pull_request` webhook showing `merged`, since another can arrive before the closed one) runs the planner on its thread. `done` closes the issue and finishes the thread; otherwise the next part starts at the tester, appending the planner's `next` to the plan when it goes past the end.
- Asked on someone else's PR, the thread belongs to that PR: its first step takes the PR's head branch as the thread's branch and the PR as its pull, so the agents' commits go on top of the author's, pushed without force, and its status comment is the PR's. A checkout always starts from the remote branch when there is one. When that PR is merged the thread is done; the planner only runs for the bot's own PRs. CI on a PR with no thread is never touched.
- A base branch counts as moved when a PR merges in the repo or CI completes on a branch no thread owns (the App gets no push events). Then every thread in that repo waiting to be merged runs the rebaser stage: if its branch still merges cleanly (`git merge-tree`) nothing happens; otherwise the rebaser agent runs `git rebase` on the bot's own PR or `git merge` of the base into someone else's. The service only pushes a finished result that contains the base, and on someone else's PR still contains everything already pushed; its own PR is pushed with `--force-with-lease`, theirs never with force.
- An implementer that changes nothing because the tests already pass goes on to the implementation review. An agent that answers `done: false`, or a tester or CI fixer that changes nothing, blocks the thread with a comment giving the agent's problem, the repo health checks that fail and how to fix them. A mention on a blocked or crashed thread retries its stage.
- Errors from git are stored with any `x-access-token` in them redacted.
- The fake code host keeps real bare git repos under `DATA_DIR/fake-remotes` and records pull requests (`GET /_fake/pulls`) and comments there too, so instances sharing the folder never give two comments the same id. Every e2e test gets a healthy `acme/app` seeded by default; `test.use({ repoPaths })` seeds something else.
