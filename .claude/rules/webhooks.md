---
paths:
  - "apps/service/src/webhooks.rs"
  - "apps/service/src/inbox.rs"
  - "apps/service/src/issues.rs"
  - "platform/codehost/src/github_webhook.rs"
  - "platform/codehost/src/change.rs"
  - "platform/database/**"
  - "e2e/live/tunnel.ts"
---

# Webhooks and GitHub state

- Webhooks arrive on their own listener (`WEBHOOK_PORT`, random when unset), apart from the dashboard. Only that port is ever exposed to the internet, so the dashboard never is.
- A delivery is accepted only with a valid `X-Hub-Signature-256` for `GITHUB_WEBHOOK_SECRET`; anything else gets 401 and stores nothing.
- The vendor adapter turns a payload into a vendor-neutral `Change` (an issue, or a comment on an issue). The core stores changes, never payloads.
- Every delivery id is stored in `deliveries` in the same transaction as its change. A redelivery hits the primary key, is answered `duplicate` and changes nothing.
- An issue's id is `owner/repo#number`, so issues and pull requests share one numbering, as on GitHub. A comment's id is the vendor's, prefixed (`github:<id>`, and `github:review:<id>` for a review comment on a PR's code, which GitHub reacts to elsewhere).
- Schema changes are Toasty migrations in `platform/database/toasty`, generated with `make database-migration NAME=<what>` and applied by `make database` and by every test service.
- Live runs share one cloudflared quick tunnel that outlives them: the first run starts it detached on a free port and records its pid, ports and URL in `chaudiere-tunnel.json` in the git common dir; later runs reuse it while cloudflared's local `/ready` says it is connected (never by fetching the new hostname, which this machine's DNS may not resolve yet), and point the App's single webhook URL at it. trycloudflare rate-limits new tunnels, so tests never open their own. A lock file next to it lets only one live run on the machine hold the URL at a time. `make live-tunnel-stop` closes it.
