---
paths:
  - "Dockerfile"
  - ".dockerignore"
  - "deploy/**"
  - "e2e/support/compose.yaml"
  - "e2e/tests/docker.spec.ts"
---

# Deploying

- `make docker-up` is the whole installation. It asks only for what has no sensible default (who owns the repos, a Claude key), remembers the answers, and is run again to update or resume. It needs only mise and Docker: `mise exec node` fetches Node alone, and Rust stays in the image build.
- One image holds the service, its migrations and prompts, git, mise, a C compiler and a pinned Claude CLI. A repo's own languages come from its mise config and are kept with the checkouts in the `data` volume. It has no Docker, so agents cannot run tests that need it.
- It runs as a user, not root, because Claude refuses to skip permission prompts as root.
- Webhooks, dashboard and agents are one container on one port, because the service starts the agents itself. A repo's code can therefore read the service's environment until agents are sandboxed.
- The build keeps `target` between builds and touches our own sources first: Cargo compares dates, so a file edited before the last build ended, or in another checkout, would otherwise be left out.
- The dashboard is published on `127.0.0.1` only. The tunnel, or a reverse proxy for `DASHBOARD_URL`, is what makes it public.
- With a tunnel the dashboard is opened at `localhost`, because GitHub matches the sign-in callback exactly and a quick tunnel's address changes.
