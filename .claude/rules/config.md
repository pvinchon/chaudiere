---
paths:
  - "mise*.toml"
  - "scripts/**"
---

# Configuration

- `mise.toml`: tools and plain development defaults. It needs no secret, so CI and tiers 1 and 2 run anywhere.
- `mise.live.toml`: declares every secret `{ required = true }`. It applies only with `MISE_ENV=live`, so tier 3 fails at once when one is missing.
- `mise.local.toml`: the secret values, gitignored, in the main checkout only. Worktrees under `.claude/worktrees/` read it through mise's parent-folder lookup, so nothing is copied.
- Two GitHub orgs: `chaudiere` for real work, `chaudiere-test` for tests. A token that creates and deletes repos cannot be limited by name prefix, the test App would see real issues, and live runs repoint the App's webhook URL; separate orgs make those mistakes impossible.
- `scripts/create-github-app.mjs <org> <name>` creates a GitHub App from its manifest and saves its keys. Test and production each get their own App.
- The test token is a fine-grained token limited to `chaudiere-test`, never a personal CLI token.
