---
paths:
  - "apps/service/src/agents.rs"
  - "apps/service/src/proxy.rs"
  - "apps/service/src/inbox.rs"
  - "prompts/**"
  - "e2e/support/fake-agent.mjs"
---

# Agents

- Work starts only from a new post (an opened issue or pull request, a created comment) that mentions `@$GITHUB_APP_SLUG` outside quotes and code, by someone with write access. An author association of OWNER, MEMBER or COLLABORATOR settles it; otherwise the code host is asked for the author's permission on the repo, because GitHub shows a private org member to the App as a CONTRIBUTOR. Edits never start work. The bot's own posts never start work.
- The task is created in the same transaction as the event that asked for it, so a redelivered webhook never creates a second one.
- An agent is a Claude Code compatible CLI (`AGENT_COMMAND`), run in a folder of its own with a cleared environment: `PATH`, `HOME`, `ANTHROPIC_BASE_URL`, `ANTHROPIC_API_KEY` holding the task's own token, and `GH_TOKEN` scoped to the one repo. No service secret ever reaches it.
- The agent reaches Claude only through the service's proxy at `/proxy/anthropic`, which accepts a task token while that task is running and swaps in the real credential: `CLAUDE_CODE_OAUTH_TOKEN` (a Claude subscription, used for live tests) when set, otherwise `ANTHROPIC_API_KEY`. Agents keep Claude Code's own system prompt and get theirs appended, which subscription requests need.
- Each agent's prompt is `prompts/<agent>.md`, and its model sits in that file's frontmatter, so prompt and model change together.
- One session per thread and agent. Its transcript is stored in Postgres after each run and written back before the next, which resumes it with `--resume`.
- Tier 2 runs the same code with `e2e/support/fake-agent.mjs` as the CLI and a local stand-in for the Anthropic API, so the environment, the proxy and session resume are all exercised without Claude.
- A run that fails marks its task crashed with the error, shown as the task's tooltip on the threads page.
