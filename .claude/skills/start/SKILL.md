---
name: start
description: Run Chaudiere locally, run its test tiers, and get past a port or database that is already taken. Use when asked to start, run or open the dashboard, to run the service in Docker, to run the e2e or live tests, or when `make dev`, `make postgres-up` or `make docker-up` fails because a port or Docker network is taken.
---

# Starting Chaudiere

Docker must be running, and mise must have installed the tools in `mise.toml`. Everything runs through mise, from the repository root:

```sh
mise exec -- make dev
```

This starts the shared Postgres container, creates this checkout's database if it is missing, then runs `topcoat dev`, which serves the dashboard at http://localhost:3000 and rebuilds on every change. Sign in with the fake provider as a writer. If 3000 is taken, `topcoat dev` moves to the next free port and prints it.

## Code host

`CODE_HOST` is `fake` by default: the dashboard starts with an empty, in-memory code host that the e2e tests seed through `/_fake/*`. For real GitHub and Claude, run the demo below.

## Worktrees

Every checkout shares one Postgres container (Compose project `chaudiere`, port `DATABASE_PORT`, 5600 by default). The main checkout uses the database `chaudiere`; a worktree under `.claude/worktrees/<name>` uses `chaudiere_<name>`, created by `make database`. Nothing needs configuring per worktree: secrets come from the main checkout's `mise.local.toml` through mise's parent-folder lookup.

If 5600 is taken by something else, set another port in `mise.local.toml`:

```toml
[env]
DATABASE_PORT = "5601"
```

## In Docker, as people deploy it

```sh
make docker-up
```

This builds the image and runs it on real GitHub and Claude, with its own Postgres and a Cloudflare tunnel, as the Compose project `chaudiere-deploy`, apart from `make dev`. Its bot is not the test one: its keys are in the main checkout's `deploy.local.toml`. The first run needs a person at a terminal, to paste a Claude key, say who owns the repos and confirm two GitHub pages; `make docker-init` does only that part. It stays on the service's logs until Ctrl+C, which stops the service; `make docker-up DETACH=1` returns once it is healthy and leaves it running, so use that without a terminal. `make docker-down` stops it and keeps the data. `make docker-destroy` deletes the bot and the data, so run it only when asked to.

If Docker says "all predefined address pools have been fully subnetted" to `make postgres-up`, other projects hold every network. `docker network ls` lists them; ask before removing any. `make docker-up` has its own range; if Docker says it overlaps, pass another, as in `make docker-up SUBNET=10.99.0.0/28`.

## Tests

Run the fastest tier first and stop at the first failure:

```sh
mise exec -- make check
mise exec -- make e2e
mise exec -- make live
```

`make e2e ARGS="tests/<file>.ts"` runs one spec. Each e2e test starts its own copy of the service on a free port with its own database, and drops it afterwards. Videos and traces land in `e2e/test-results/`.

`make live` needs the settings listed in `mise.live.toml`, and fails straight away if one is missing. `mise exec -- make demo-init` asks for them, tests them and saves them in the main checkout's `mise.local.toml`. It needs a person at a terminal, to paste two tokens and confirm GitHub pages, so ask the user to run it, and never to paste a token in the chat.

## Demo

To use Chaudiere like a GitHub user, on real GitHub and real Claude with seeded data:

```sh
mise exec -- make demo
```

It runs `make demo-init` first, which asks for nothing once everything is set up. It creates a demo repo in the test org with a small app and four open issues, prints the repo and dashboard addresses (sign in with GitHub, as someone who can write to the test org), and runs until Ctrl-C. Mention the bot on an issue to start. The repo and the dev database stay between runs; `mise exec -- make demo-reset` starts over. `make demo-destroy` deletes the test bot, so run it only when asked to. The demo cannot run while `make live` does, since they share the App's webhook.

## Stop it

```sh
mise exec -- make postgres-down
```
