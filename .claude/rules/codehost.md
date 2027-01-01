---
paths:
  - "platform/codehost/**"
  - "apps/service/src/fake.rs"
---

# Issues and code

- Issues and code are two sources with an interface each: `Tracker` for what happens on an issue (comment, react, label, close, who may steer the work), `CodeHost` for repos, git, CI and PRs, including the comments, reactions and labels on a PR. The `IssueKind` of what is acted on decides which one is used. GitHub implements both with one client.
- The core speaks of repos, paths and checks, never of GitHub. Each interface is an enum with one variant per vendor plus `Fake`, so another vendor is one more variant, not a rewrite.
- `CODE_HOST` picks the variant of both: `fake` for development and tier 2, `github` for tier 3 and production.
- The GitHub variant acts as the App: it lists every installation, and every repo each installation can see. It never uses a personal token.
- The fake keeps its world in memory, one per service process, except its repos, its pull requests, its webhook delivery log and the history a sync reads, kept in JSON files beside its git remotes so that instances sharing the remotes, as one code host would, see the same ones. Tests seed it through `/_fake/*` routes, which answer 404 unless the fake is the code host. `/_fake/outage` makes the next comment, PR, close or permission check answer with an error, before or after it took effect. `/_fake/deliveries` logs a webhook the service missed; asked to resend it, the fake posts it to the service's own port. Fakes grow with each feature that needs them, not ahead of it.
- Repo health is a pure function of a repo's file paths (`checks`), so it is unit tested without any host. A repo with no commits has no paths and misses everything.
- Live tests create files that GitHub guards behind the Workflows permission (`.github/workflows/*`) with the App's installation token, because the test user's token does not carry it.
