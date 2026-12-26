---
paths:
  - "apps/service/src/sign_in.rs"
  - "apps/service/src/sign_in/**"
  - "apps/service/src/main.rs"
  - "apps/service/src/fake.rs"
  - "e2e/support/session.ts"
  - "e2e/tests/sign-in.spec.ts"
  - "e2e/live/sign-in.spec.ts"
---

# Sign-in

- Every route needs a session unless it is marked `with(Public)`: the sign-in routes, `/health`, `/webhooks/github` (guarded by its signature), `/proxy/anthropic`, `/repo-history/*` and `/other-repos/*` (guarded by the running thread's token) and `/_fake/*` (404 without the fake code host). Assets are public too. A new route is therefore closed until someone opens it. Without a session a browser is sent to `/sign-in`, which brings it back to the page it asked for; anything else gets 401.
- `Provider` is an enum with one variant per provider plus `Fake`. A provider answers who the person is and whether they may enter; the service holds a list of them and the sign-in page shows one button each. The code host picks the provider in `main.rs`, so the fake one cannot be combined with real GitHub, and `CODE_HOST=github` does not start without `GITHUB_APP_CLIENT_ID`, `GITHUB_APP_CLIENT_SECRET` and a `SESSION_SECRET` of at least 32 characters.
- GitHub sign-in is the bot's own App's OAuth web flow with a `state` check. Someone may enter when they can push to at least one repo the App is installed on, read from `permissions.push` with their own token, which is forgotten once checked and never stored. There is no list of allowed people and there are no roles: everyone let in sees every thread and has the admin actions. The timeline names who acted; the bot's comment on the issue does not.
- A session is an encrypted cookie, with no table behind it. It lasts 14 days from sign-in and gives access for an hour at a time: on the first request after that, the provider is asked whether the login can still write to the repo that let them in, through the bot's App, so no user token is kept. If so the hour is renewed; if not they are signed out, and signing in looks for another repo. When GitHub cannot answer, the request gets 503 and the session stays. An open live timeline makes the same check and reloads into sign-in when it fails.
- The cookie key comes from `SESSION_SECRET` and not from a provider's secret, so providers can be added or removed without signing anyone out. One session cannot be ended on its own; changing the secret ends them all.
- The callback is `DASHBOARD_URL` plus `/sign-in/github/callback`, and GitHub Apps match it exactly, port included. So the demo and live runs use a fixed port, 3100. It is not 3000, because the live tunnel stays up between runs and would put whatever runs there next, such as `make dev` with its fake sign-in, on the internet. Cookies are `Secure` when `DASHBOARD_URL` is https.
- Topcoat's default origin policy refuses cross-origin POSTs on every route. GitHub's webhooks and agents send no origin headers, so they pass it.
- Tests make their own session cookie with the secret (`e2e/support/session.ts`), since no test can type a GitHub password. `test.use({ signedIn: false })` starts signed out.
