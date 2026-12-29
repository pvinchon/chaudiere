---
paths:
  - "mise*.toml"
  - "deploy/*.ts"
---

# Configuration

- `mise.toml`: tools and plain development defaults. It needs no secret, so CI and tiers 1 and 2 run anywhere.
- `mise.live.toml`: declares every secret as required. It applies only with `MISE_ENV=live`, so tier 3 fails at once when one is missing, and says to run `make demo-init`.
- `mise.local.toml`: the secret values, gitignored, in the main checkout only. Worktrees under `.claude/worktrees/` read it through mise's parent-folder lookup, so nothing is copied.
- `deploy.local.toml`: the answers and bot keys of `make docker-up`, gitignored, in the main checkout. It is apart from `mise.local.toml` because an App has one webhook URL, which a deployment and the live tests would take from each other. `SETTINGS_FILE` tells `deploy/github-app.ts` which file to use.
- Two GitHub orgs: `chaudiere` for real work, `chaudiere-test` for tests. A token that creates and deletes repos cannot be limited by name prefix, the test App would see real issues, and live runs repoint the App's webhook URL; separate orgs make those mistakes impossible.
- `make demo-init` fills `mise.local.toml` and `make docker-init` fills `deploy.local.toml`. `make demo` and `make docker-up` run them first, so starting stays one command; `make live` does not, because tests must not wait for a person. `deploy/wizard.ts` explains, asks, tests and saves one value at a time, so an interrupted setup resumes. Saved values are tested on every run, and only a refused one is asked for again. Without a terminal it stops and says what to set. No window opens unexplained: `open` comes after the text that says what the page is for, and waits for Enter in a terminal.
- A Claude key is tested by listing models: it is free, and answers 401 to a bad key or token, where a message can answer 429 to a good one. A new `TEST_ORG_TOKEN` is tested by creating, using and deleting a public temporary repo, because GitHub does not tell what a fine-grained token may do. The org is saved with it as `TEST_ORG`, so the live tests and the demo use the org the bot is on.
- `deploy/github-app.ts up`, the last step of both, creates the GitHub App from its manifest, saves its keys with a new `SESSION_SECRET`, and waits until it is installed; run again, it resumes. `down`, behind `make demo-destroy` and `make docker-destroy`, removes the settings only once GitHub answers 404 for the App, so its key is never lost while the App exists. GitHub has no API to create, install or delete an App, or to give an existing one callback URLs or a client secret, nor to set its logo, so those stay clicks (`up` offers the logo's page once, when it creates the bot, and later only prints a reminder while the bot's public avatar is not its own) and an old App is replaced, not changed. Callback URLs are the local ones (ports 3000 and 3100), or `DASHBOARD_URL`. Test and production each get their own App.
- The test token is a fine-grained token limited to `chaudiere-test`, never a personal CLI token.
