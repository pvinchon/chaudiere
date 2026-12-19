import { createServer } from "node:http";
import { randomBytes } from "node:crypto";
import { execFileSync, execFile } from "node:child_process";
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const [org, name] = process.argv.slice(2);
if (!org || !name) fail("Usage: node scripts/create-github-app.mjs <org> <app-name>");

const gitCommonDir = execFileSync("git", ["rev-parse", "--git-common-dir"], { encoding: "utf8" }).trim();
const localConfig = join(dirname(resolve(gitCommonDir)), "mise.local.toml");
const keys = ["GITHUB_APP_ID", "GITHUB_APP_SLUG", "GITHUB_APP_PRIVATE_KEY", "GITHUB_WEBHOOK_SECRET"];
const existing = existsSync(localConfig) ? readFileSync(localConfig, "utf8") : "";
const alreadySet = keys.filter((key) => new RegExp(`^${key} =`, "m").test(existing));
if (alreadySet.length) fail(`${localConfig} already sets ${alreadySet.join(", ")}. Remove them to create a new App.`);

const orgResponse = await fetch(`https://api.github.com/orgs/${org}`);
if (!orgResponse.ok) fail(`The org ${org} was not found (${orgResponse.status}).`);

const state = randomBytes(16).toString("hex");
const code = await manifestCode();
const conversion = await fetch(`https://api.github.com/app-manifests/${code}/conversions`, {
  method: "POST",
  headers: { accept: "application/vnd.github+json" },
});
if (!conversion.ok) fail(`GitHub refused to finish creating the App: ${conversion.status} ${await conversion.text()}`);
const app = await conversion.json();

if (!existing) writeFileSync(localConfig, "[env]\n", { mode: 0o600 });
appendFileSync(localConfig, [
  `GITHUB_APP_ID = "${app.id}"`,
  `GITHUB_APP_SLUG = "${app.slug}"`,
  `GITHUB_APP_PRIVATE_KEY = '''\n${app.pem.trimEnd()}\n'''`,
  `GITHUB_WEBHOOK_SECRET = "${app.webhook_secret}"`,
  "",
].join("\n"));

console.log(`Created ${app.slug} (id ${app.id}) and saved its keys to ${localConfig}.`);
console.log(`Install it on ${org}, all repositories: https://github.com/apps/${app.slug}/installations/new`);
execFile("open", [`https://github.com/apps/${app.slug}/installations/new`]);

function manifestCode() {
  return new Promise((done) => {
    let port;
    const server = createServer((request, response) => {
      const url = new URL(request.url, "http://127.0.0.1");
      if (url.pathname === "/callback") {
        const valid = url.searchParams.get("state") === state;
        response.end(valid ? "App created. Go back to the terminal." : "State mismatch.");
        if (!valid) return;
        server.close();
        server.closeAllConnections();
        done(url.searchParams.get("code"));
        return;
      }
      if (url.pathname !== "/") {
        response.statusCode = 404;
        response.end();
        return;
      }
      const manifest = JSON.stringify(appManifest(`http://127.0.0.1:${port}/callback`));
      const escaped = manifest.replaceAll("&", "&amp;").replaceAll('"', "&quot;");
      response.setHeader("content-type", "text/html");
      response.end(
        `<form id=f method=post action="https://github.com/organizations/${org}/settings/apps/new?state=${state}">` +
          `<input type=hidden name=manifest value="${escaped}"></form><script>f.submit()</script>`,
      );
    });
    server.listen(0, "127.0.0.1", () => {
      port = server.address().port;
      const start = `http://127.0.0.1:${port}/`;
      console.log(`Opening ${start}. Click "Create GitHub App" on the page GitHub shows.`);
      execFile("open", [start]);
    });
  });
}

function appManifest(redirectUrl) {
  return {
    name,
    url: `https://github.com/${org}`,
    public: false,
    redirect_url: redirectUrl,
    hook_attributes: { url: "https://example.com/webhook-not-set-yet", active: true },
    default_permissions: {
      contents: "write",
      issues: "write",
      pull_requests: "write",
      workflows: "write",
      checks: "read",
      statuses: "read",
      actions: "read",
      metadata: "read",
    },
    default_events: [
      "issues",
      "issue_comment",
      "pull_request",
      "pull_request_review",
      "pull_request_review_comment",
      "check_suite",
      "check_run",
      "status",
    ],
  };
}

function fail(message) {
  console.error(message);
  process.exit(1);
}
