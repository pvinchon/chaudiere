---
paths:
  - "apps/*/Dockerfile*"
  - "deploy/**"
  - "e2e/support/compose.yaml"
  - "e2e/tests/docker.spec.ts"
---

# Deploying

- Each app owns its image: `apps/<app>/Dockerfile` with a `Dockerfile.dockerignore` beside it, built from the repo root by `make docker-build-<app>` and named `chaudiere-<app>`. Nothing for one app sits at the root. `deploy/` is the installation as a whole, so another app is one more entry in its Compose file.
- Postgres is defined once, in `platform/database/compose.yaml`. `deploy/compose.yaml` extends it and says only what differs: it restarts by itself and publishes no port. They stay two projects, so development never touches a deployment's data.
- The deployment names its network range (`SUBNET`), because Docker's own ranges run out at about 30 projects and it then refuses to start another.
- `make docker-up` is the whole installation, `make docker-init` included. It asks only for what has no sensible default (who owns the repos, a Claude key), remembers the answers, and is run again to update or resume. It needs only mise and Docker: `mise exec node` fetches Node alone, and Rust stays in the image build.
- `make docker-up` stays on the service's logs, and Ctrl+C or closing the terminal stops the deployment, as with `make dev`, so nothing runs unseen. `DETACH=1` leaves it in the background, for servers.
- The service's image holds the service, its migrations and prompts, git, mise, a C compiler and the Claude CLI at the version in `mise.toml`, the one the demo and live tests use. A repo's own languages come from its mise config and are kept with the checkouts in the `service` volume. It has no Docker, so agents cannot run tests that need it.
- It runs as a user, not root, because Claude refuses to skip permission prompts as root.
- Webhooks, dashboard and agents are one container on one port, because the service starts the agents itself. A repo's code can therefore read the service's environment until agents are sandboxed.
- The build keeps `target` between builds and touches our own sources first: Cargo compares dates, so a file edited before the last build ended, or in another checkout, would otherwise be left out.
- The dashboard is published on `127.0.0.1` only. The tunnel, or a reverse proxy for `DASHBOARD_URL`, is what makes it public.
- With a tunnel the dashboard is opened at `localhost`, because GitHub matches the sign-in callback exactly and a quick tunnel's address changes.
