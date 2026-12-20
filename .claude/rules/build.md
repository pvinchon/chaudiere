---
paths:
  - "apps/service/src/agents.rs"
  - "platform/codehost/src/fake.rs"
  - "prompts/tester.md"
  - "prompts/implementer.md"
  - "e2e/support/fake-host.ts"
  - "e2e/tests/build.spec.ts"
---

# Building to a PR

- After the interview a task runs the tester, then the implementer, each in the thread's own checkout on branch `chaudiere/<issue number>`, cut from the repo's default branch. The checkout is reused between steps; its remote URL is refreshed with a new repo-scoped token each time.
- Before an agent edits code, the service runs `mise trust` and `mise install` when the repo has a mise config, and gives the agent mise's `PATH`. Agents that edit code run with permission prompts bypassed; sandboxing comes later.
- Agents never commit, push or call the code host. The service commits each step's changes (`Add tests for #n`, `Implement #n`) as the bot, pushes, opens the PR after the first push, links it from the issue and posts each step's summary on the PR. After the implementer the task waits on the user to merge.
- An agent that answers `done: false`, or a step that changes nothing, blocks the task with a comment giving the agent's problem, the repo health checks that fail and how to fix them. A mention on a blocked or crashed task retries its stage.
- Errors from git are stored with any `x-access-token` in them redacted.
- The fake code host keeps real bare git repos under `DATA_DIR/fake-remotes` and records pull requests in memory (`GET /_fake/pulls`). Every e2e test gets a healthy `acme/app` seeded by default; `test.use({ repoPaths })` seeds something else.
