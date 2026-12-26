---
paths:
  - "mise*.toml"
  - "deploy/*.ts"
---

# Configuration

- `mise.toml`: tools and plain development defaults. It needs no secret, so CI and tiers 1 and 2 run anywhere.
- `mise.live.toml`: declares every secret `{ required = true }`. It applies only with `MISE_ENV=live`, so tier 3 and the demo fail at once when one is missing.
- `mise.local.toml`: the secret values, gitignored, in the main checkout only. Worktrees under `.claude/worktrees/` read it through mise's parent-folder lookup, so nothing is copied.
- `deploy.local.toml`: the answers and bot keys of `make docker-up`, gitignored, in the main checkout. It is apart from `mise.local.toml` because an App has one webhook URL, which a deployment and the live tests would take from each other. `SETTINGS_FILE` tells `deploy/github-app.ts` which file to use.
- Two GitHub orgs: `chaudiere` for real work, `chaudiere-test` for tests. A token that creates and deletes repos cannot be limited by name prefix, the test App would see real issues, and live runs repoint the App's webhook URL; separate orgs make those mistakes impossible.
- `make github-app-up` creates the GitHub App from its manifest, saves its keys with a new `SESSION_SECRET` (and `ORG` as `TEST_ORG`, so the live tests and the demo use the org the bot is on; never for a deployment), and waits until it is installed; run again, it resumes. `make github-app-down` removes the settings only once GitHub answers 404 for the App, so its key is never lost while the App exists. GitHub has no API to create, install or delete an App, or to give an existing one callback URLs or a client secret, nor to set its logo, so those stay clicks (`github-app-up` asks for the logo while the bot's public avatar is not its own, and does not wait for it) and an old App is replaced, not changed. Callback URLs are the local ones (ports 3000 and 3100), or `DASHBOARD_URL`. Test and production each get their own App.
- The test token is a fine-grained token limited to `chaudiere-test`, never a personal CLI token.
