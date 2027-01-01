---
paths:
  - "apps/service/src/webhooks.rs"
  - "apps/service/src/inbox.rs"
  - "apps/service/src/issues.rs"
  - "apps/service/src/sync.rs"
  - "apps/service/src/settings.rs"
  - "apps/service/src/public_address.rs"
  - "apps/service/src/redeliveries.rs"
  - "e2e/tests/sync.spec.ts"
  - "e2e/tests/redeliveries.spec.ts"
  - "platform/codehost/src/github_webhook.rs"
  - "platform/codehost/src/change.rs"
  - "platform/database/**"
  - "e2e/live/tunnel.ts"
---

# Webhooks and GitHub state

- Webhooks arrive at `/webhooks/github` on the same port as the dashboard, which is safe to expose because everything else needs a session (see `sign-in.md`).
- A delivery is accepted only with a valid `X-Hub-Signature-256` for `GITHUB_WEBHOOK_SECRET`; anything else gets 401 and stores nothing.
- The service points the App's webhook at itself: at the cloudflared whose metrics address is in `TUNNEL`, checked every 5 seconds because a quick tunnel gets a new address each time it starts, or else once at an https `DASHBOARD_URL`. With neither it leaves the webhook alone, as in `make dev` and the live runs.
- Missed webhooks are recovered by asking GitHub to send them again, never by a periodic sync. A delivery that cannot be handled stores nothing and is answered with an error, so GitHub's delivery log counts it as failed; GitHub does not resend by itself. The service reads that log when it points the webhook (so at every start and address change) and every 5 minutes (`TIMING_REDELIVER_MS`), and asks for each delivery none of whose attempts arrived, oldest first, for the 3 days GitHub allows (`TIMING_REDELIVER_REACH_SECONDS`). It keeps nothing in the database for this: a start reads the 3 days again. One answered 400 or 401 is asked for only at a start, since only a new version or secret can change the answer. After a stop longer than 3 days, the settings page's sync is the way back, CI results aside.
- Only a service that points the webhook asks, because the log belongs to the App: `make dev` and live runs would otherwise replay what other runs missed, on other repos too. The one live test of it reaches back 3 minutes, to get only its own. Several instances may each ask; the delivery id makes the extra ones duplicates.
- A webhook can therefore be days old. An issue's `updated_at` is GitHub's, and one older than what is stored changes neither the issue nor its labels, starts nothing if the issue has closed since, and cancels nothing if it is open since. A resent `created` never overwrites a comment's text, and a CI result older than the thread's last one (`ci_at`) is dropped.
- The vendor adapter turns a payload into a vendor-neutral `Change` (an issue, or a comment on an issue). The core stores changes, never payloads.
- Every delivery id is stored in `deliveries` in the same transaction as its change. A redelivery hits the primary key, is answered `duplicate` and changes nothing.
- An issue's id is `owner/repo#number`, so issues and pull requests share one numbering, as on GitHub. A thread stores the `repo` its code and PR are in, set from its issue when it is created. A comment's id is the vendor's, prefixed (`github:<id>`, and `github:review:<id>` for a review comment on a PR's code, which GitHub reacts to elsewhere).
- `repos` holds the repos the bot is on, listed from the code host at service start and on GitHub's `installation` and `installation_repositories` webhooks (sent to every App without subscribing); any other webhook adds its repo too. A repo no longer listed is dropped, so if it comes back it starts over.
- Every sync is full (every issue, PR and comment) and runs only for a new repo or from the settings page's button. No agent runs on a repo until its first sync is done; its threads wait in the queue. Later syncs hold nothing back.
- A sync feeds what it finds through `inbox::receive`, as a webhook would, so a missed mention, answer, close or merge acts, but a missed CI result does not. A first sync starts nothing from old posts, and neither does a missed post on a closed issue. A post that starts work is recorded once in `deliveries` as `post:<id>`, so a sync and a late webhook never both act on it.
- A listing never overwrites an issue stored with a newer date. A stored comment missing from a listing is deleted only once the code host answers that it is gone, because one can arrive mid-sync.
- One instance syncs a repo at a time, on a lease renewed by each page. A failed sync shows its error on the settings page and is tried again after a minute, or at once with the button.
- A comment has the code host's date (`created_at`, for order) and ours (`stored_at`, which decides what is new to a resumed session, and when it shows on the timeline). A first sync stores old comments with their own date in both.
- Schema changes are Toasty migrations in `platform/database/toasty`, generated with `make database-migration NAME=<what>` and applied by `make database` and by every test service.
- Live runs share one cloudflared quick tunnel that outlives them: the first run starts it detached, forwarding to port 3100, and records its pid, ports and URL in `chaudiere-tunnel.json` in the git common dir; later runs reuse it while cloudflared's local `/ready` says it is connected (never by fetching the new hostname, which this machine's DNS may not resolve yet), and point the App's single webhook URL at it. trycloudflare rate-limits new tunnels, so tests never open their own. A lock file next to it lets only one live run on the machine hold the URL at a time. `make live-tunnel-stop` closes it.
