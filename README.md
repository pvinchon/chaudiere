# Chaudiere

Chaudiere turns GitHub issues into reviewed pull requests. Mention the bot on an issue, agree on what to build in the comments, and a team of Claude agents writes the tests, the change and the pull request description. A person reviews and merges.

## How it works

1. **Ask.** Someone with write access mentions `@chaudiere-bot` on an issue or a pull request. That starts a thread, the unit of work, and the bot reacts 👀 on every post it will act on.
2. **Interview.** The interviewer asks one question at a time until the work is clear, then confirms what it will build. Work that must ship in steps becomes a plan of several pull requests, merged one after another.
3. **Build.** In a checkout of the repo, the tester writes failing tests, the test reviewer checks them, the implementer makes them pass, and the implementation reviewer checks the change. A rejection sends the work back with the reasons.
4. **Describe.** The bot's pull request opens as a draft. Once the implementation is approved, the describer writes its description (what and why, how to check it, where to look, what was left out), and the pull request is marked ready for review.
5. **Steer and merge.** Comments on the pull request steer the work on the same branch. The CI fixer fixes failing CI, and the rebaser rebases when the base branch moves. People merge; the bot never does. After a merge the planner starts the next part, or closes the issue.

Each issue and pull request carries one state label (`chaudiere: working`, `needs review`, `stuck`, `needs admin` and so on) and one status comment kept up to date. A dashboard shows every thread, issue, pull request and worker, with metrics on where the time goes and a live timeline of each thread.

## Safety

- **Only writers start work.** Agents never see what people without write access wrote: their posts are replaced by a line saying they are hidden.
- **Agents hold no secrets.** An agent runs with a cleared environment and no code host token. It reaches Claude through the service's proxy with a token that changes at every step. The service does all the git and GitHub work itself: fetching, committing, pushing, opening pull requests and commenting.
- **Only writers see the dashboard.** People sign in with GitHub, and get in when they have write access to a repo the bot is installed on. Everyone let in can pause, stop and retry threads.
- **People merge.** Asked to merge, the bot says that people merge.

- **Public issues only draw on public repos.** See below.

### What the interviewer can see

When a repo leaves a design decision open, because it is new or has no example of what is asked, the interviewer looks at how your other repos do it and suggests the same where it fits. It can read the code, issues and pull requests of the other repos the bot is installed on:

| The issue is in | The interviewer can use |
|---|---|
| a public repo | public repos only |
| a private repo | every repo the bot is installed on, public and private |

The service checks this on GitHub at every look-up, so making a repo public or private counts at once. Only the interviewer sees other repos. What it takes from them is in its comments before anything is built.

Before you install the bot, know what this shares:

- **Private repos are open to each other.** The bot does not compare who can read which repo. Someone who can write to one private repo can learn from the bot what is in any other, and everyone who can read the issue sees the answer.
- **This crosses accounts.** When one bot is installed on several organizations or personal accounts, a private issue in one can draw on private repos of another. To keep accounts apart, run a separate service for each, with its own GitHub App.
- **The dashboard shows everything.** Everyone who can sign in sees every thread, including what the interviewer read, even when the only repo they can write to is public.
- **Comments stay.** When a private repo is made public, the bot's old comments on its issues become public with it.

To keep a repo out of reach, leave it out of the App's installation on GitHub.

## Running it

You need [mise](https://mise.jdx.dev) and Docker, and one command:

```sh
make docker-up
```

It asks for a Claude key, says where to get one and tests it. It asks for the GitHub org or user that owns your repos, then has you create the bot and install it on GitHub: it says what each page is for, and opens it when you press Enter. It builds and starts the service, prints the dashboard's address and the bot's name to mention, then stays on the service's logs. Ctrl+C stops it and keeps the data. The first build takes a few minutes. Run it again to update, or to carry on where it stopped.

`make docker-init` does only the setup, without starting anything. `make docker-destroy` deletes the bot and all the data.

On a server, `make docker-up DETACH=1` leaves it running in the background, and it starts again with Docker. `docker compose -p chaudiere-deploy logs -f` then shows the logs, and `make docker-down` stops it and keeps the data.

Everything else has a default. To choose, add any of these to `make docker-up`, as in `make docker-up ORG=acme`:

| Setting | Default |
|---|---|
| `ORG` | asked once |
| `NAME` | `chaudiere-<org>`; used when the bot is created, and editable on GitHub's page |
| `ANTHROPIC_API_KEY` or `CLAUDE_CODE_OAUTH_TOKEN` | taken from your environment, or asked once |
| `DASHBOARD_URL` | `http://localhost:3000`, or the next free port |
| `SUBNET` | `10.83.71.0/28`, the containers' own network; pass another each time if yours uses that range |

The answers and the bot's keys are kept in `deploy.local.toml`, which git ignores.

GitHub reaches your machine through a free Cloudflare tunnel, which needs no account and is not meant for production. On a server, set `DASHBOARD_URL` to its public https address and have your reverse proxy forward to port 3000 on `127.0.0.1` (or the `PORT` in `deploy.local.toml`). There is then no tunnel, and webhooks arrive at that address.

Two limits for now. Code in a repo runs in the same container as the service and could read its keys, so install the bot only on repos whose writers you trust. And that container has no Docker inside it, so tests that need Docker run only in the repo's CI.

## Developing it

mise installs the tools (Rust, Node, cloudflared, Claude Code) from `mise.toml`.

```sh
mise install
mise exec -- make dev
```

This starts Postgres, creates the database and serves the dashboard at http://localhost:3000, rebuilding on every change. By default the code host is an in-memory fake, so nothing touches GitHub, and the sign-in is a fake too: continue as a writer to get in.

## Tests

Three tiers, each run only once the faster one passes:

```sh
mise exec -- make check
mise exec -- make e2e
mise exec -- make live
```

- `make check`: format, clippy, unit tests, and repository checks such as no comments in code and no secrets.
- `make e2e`: the service against a fake GitHub and a fake agent, driven in a browser by Playwright. Every test records a video in `e2e/test-results/`.
- `make live`: the service against real GitHub and Claude, on throwaway repos in the test org.

CI runs the first two on every push.

## Real GitHub

`make demo` runs the service on the development database against real GitHub and Claude, with a lasting demo repo seeded from `e2e/live/seed.ts`, so you can use the bot on GitHub as a person would:

```sh
mise exec -- make demo
```

The first run is a guided setup. For each thing it needs, it says what it is for and how to get it. You paste it, and it is tested and saved to `mise.local.toml`, which git ignores:

1. A Claude subscription token.
2. A GitHub org kept for tests, because the live tests create and delete repos in it.
3. A GitHub token for that org, tested by creating and deleting a temporary public repo.
4. A bot, apart from the one `make docker-up` creates: an App has one webhook address, so tests and a deployment each need their own. You confirm it on GitHub, install it on all repositories and drop its logo in.

`make demo-init` does only the setup, and `make live` uses the same settings. Run again, it carries on where it stopped, and asks only for what is missing or no longer works.

`make demo-reset` deletes the demo repo and its data. `make demo-destroy` deletes the bot, and keeps the tokens.

To serve the dashboard somewhere else, set `DASHBOARD_URL` to its address and register `<DASHBOARD_URL>/sign-in/github/callback` as a callback URL; `make demo-init` does that for a new App when `DASHBOARD_URL` is set. When the address is https, the service points the App's webhook at it, at `/webhooks/github`.

## Layout

- `apps/service`: webhooks, the worker pool, the agent runner, the Claude proxy, sign-in and the dashboard, built with Topcoat.
- `platform/codehost`: GitHub and the fake code host, behind one enum.
- `platform/database`: the Postgres models and migrations.
- `platform/checks`: the repository checks run by `make check`.
- `deploy/`: the whole installation: the Compose file that runs every app's image, and the scripts behind `make docker-up` and `make demo-init`. Each app's `Dockerfile` is in its own folder.
- `prompts/`: one prompt per agent, with its model in the frontmatter.
- `e2e/`: the Playwright tests: `tests/` against the fakes, `live/` against real GitHub and Claude.
- `.claude/rules/`: what is built and why, one short file per area.

`AGENTS.md` says how work is done in this repo.
