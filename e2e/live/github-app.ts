import { execFile, execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { dirname, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { appJwt } from "./app.ts";

type App = { slug: string; name: string; owner: { login: string; type: string } };
type Installation = { repository_selection: "all" | "selected"; html_url: string };

const API = process.env.GITHUB_API_URL || "https://api.github.com";
const TEST_ORG = process.env.TEST_ORG;
const KEYS = [
  "GITHUB_APP_ID",
  "GITHUB_APP_SLUG",
  "GITHUB_APP_CLIENT_ID",
  "GITHUB_APP_CLIENT_SECRET",
  "GITHUB_APP_PRIVATE_KEY",
  "GITHUB_WEBHOOK_SECRET",
  "SESSION_SECRET",
];

const LOGO = resolve(import.meta.dirname, "../../brand/bot.png");

const gitDir = execFileSync("git", ["rev-parse", "--git-common-dir"], { encoding: "utf8" }).trim();
const file = join(dirname(resolve(gitDir)), "mise.local.toml");

const pattern = (key: string) => new RegExp(`^${key}[ \\t]*=[ \\t]*('''[^]*?'''|"""[^]*?"""|"[^"\\n]*"|'[^'\\n]*')[^\\n]*(\\n|$)`, "m");
const contents = () => (existsSync(file) ? readFileSync(file, "utf8") : "");

function setting(key: string) {
  const quoted = contents().match(pattern(key))?.[1];
  return quoted?.replace(/^('''|"""|"|')\n?([^]*)\1$/, "$2");
}

function save(settings: Record<string, string>) {
  const lines = Object.entries(settings).map(([key, value]) => `${key} = ${value.includes("\n") ? `'''\n${value.trimEnd()}\n'''` : `"${value}"`}\n`);
  const before = contents() || "[env]\n";
  writeFileSync(file, `${before.replace(/\n?$/, "\n")}${lines.join("")}`, { mode: 0o600 });
}

function removeSettings() {
  writeFileSync(file, KEYS.reduce((text, key) => text.replace(pattern(key), ""), contents()));
}

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

function open(url: string) {
  console.log(`  ${url}`);
  execFile(process.platform === "darwin" ? "open" : "xdg-open", [url], () => {});
}

async function ask(path: string) {
  const jwt = appJwt(setting("GITHUB_APP_ID"), setting("GITHUB_APP_PRIVATE_KEY"));
  const response = await fetch(`${API}${path}`, {
    headers: { authorization: `Bearer ${jwt}`, accept: "application/vnd.github+json" },
  });
  return { status: response.status, body: response.ok ? await response.json() : await response.text() };
}

async function find<T>(path: string): Promise<T | undefined> {
  for (let tries = 0; ; tries++) {
    const { status, body } = await ask(path).catch((error) => ({ status: 503, body: String(error) }));
    if (status === 200) return body as T;
    if (status === 404) return undefined;
    if (status < 500) fail(`GitHub answered ${status} to ${path}: ${body}`);
    if (tries === 0) console.log("GitHub is not answering properly. Trying again until it does.");
    await sleep(2_000);
  }
}

const saved = () => Boolean(setting("GITHUB_APP_ID") && setting("GITHUB_APP_PRIVATE_KEY"));

async function up() {
  let app = saved() ? await find<App>("/app") : undefined;
  const set = KEYS.filter((key) => setting(key));
  if (app) {
    if (set.length < KEYS.length) {
      const missing = KEYS.filter((key) => !set.includes(key));
      fail(`${app.slug} exists, but ${file} has no ${missing.join(", ")}. Run make github-app-down, then make github-app-up.`);
    }
  } else {
    if (saved()) {
      console.log("The App in mise.local.toml no longer exists, so its settings are replaced.");
      removeSettings();
    } else if (set.length) {
      fail(`${file} sets ${set.join(", ")} but no App. Remove them, then run make github-app-up again.`);
    }
    await create();
    app = await find<App>("/app");
    if (!app) fail("GitHub does not know the new App yet. Run make github-app-up again in a minute.");
  }
  await installed(app);
  console.log(`${app.slug} is ready on ${app.owner.login}.`);
  await logo(app);
}

async function logo(app: App) {
  const bot = await fetch(`${API}/users/${app.slug}%5Bbot%5D`).catch(() => undefined);
  if (!bot?.ok || new URL((await bot.json()).avatar_url).pathname.startsWith("/in/")) return;
  console.log(`It has no logo yet, and GitHub takes one only by hand. Drag this file onto "Display information", and set the badge background color to #0066ff:\n  ${LOGO}`);
  if (process.platform === "darwin") execFile("open", ["-R", LOGO], () => {});
  open(settingsPage(app));
}

function settingsPage(app: App) {
  const owner = app.owner.type === "Organization" ? `organizations/${app.owner.login}/` : "";
  return `https://github.com/${owner}settings/apps/${app.slug}`;
}

async function create() {
  const org = process.env.ORG || TEST_ORG;
  const name = process.env.NAME || process.env.GITHUB_APP_SLUG;
  if (!org || !name) fail("Say which org and name to use: make github-app-up ORG=my-org NAME=my-bot");
  const found = await fetch(`${API}/orgs/${org}`);
  if (!found.ok) fail(`The org ${org} was not found (${found.status}).`);

  const code = await manifestCode(org, name);
  const response = await fetch(`${API}/app-manifests/${code}/conversions`, {
    method: "POST",
    headers: { accept: "application/vnd.github+json" },
  });
  if (!response.ok) fail(`GitHub refused to finish creating the App: ${response.status} ${await response.text()}`);
  const app = await response.json();
  save({
    GITHUB_APP_ID: String(app.id),
    GITHUB_APP_SLUG: app.slug,
    GITHUB_APP_CLIENT_ID: app.client_id,
    GITHUB_APP_CLIENT_SECRET: app.client_secret,
    GITHUB_APP_PRIVATE_KEY: app.pem,
    GITHUB_WEBHOOK_SECRET: app.webhook_secret,
    SESSION_SECRET: randomBytes(32).toString("hex"),
  });
  console.log(`Created ${app.slug} and saved its keys to ${file}.`);
}

async function installed(app: App) {
  const org = app.owner.login;
  const enough = (installation?: Installation) => installation && (org !== TEST_ORG || installation.repository_selection === "all");
  let shown = "";
  for (;;) {
    const installation = await find<Installation>(`/orgs/${org}/installation`);
    if (enough(installation)) return;
    const page = installation?.html_url ?? `https://github.com/apps/${app.slug}/installations/new`;
    if (page !== shown) {
      console.log(installation ? 'It covers only some repositories. Choose "All repositories" and save:' : `Install it on ${org}, on all repositories:`);
      open(page);
      console.log("Waiting for GitHub to say it is installed...");
      shown = page;
    }
    await sleep(2_000);
  }
}

async function down() {
  if (!saved()) return console.log(`${file} has no App, so there is nothing to delete.`);
  const app = await find<App>("/app");
  if (app) {
    if (process.platform === "darwin") execFile("pbcopy", () => {}).stdin?.end(app.name);
    console.log(`Click "Delete GitHub App" and confirm with its name, ${app.name}${process.platform === "darwin" ? " (copied, so you can paste it)" : ""}:`);
    open(`${settingsPage(app)}/advanced`);
    console.log("Waiting for GitHub to say it is gone...");
    while (await find("/app")) await sleep(2_000);
  }
  removeSettings();
  console.log(`The App is gone, and its settings are removed from ${file}.`);
}

function manifestCode(org: string, name: string): Promise<string> {
  const state = randomBytes(16).toString("hex");
  return new Promise((done) => {
    const server = createServer((request, response) => {
      const { port } = server.address() as AddressInfo;
      const url = new URL(request.url ?? "/", "http://127.0.0.1");
      if (url.pathname === "/callback") {
        const code = url.searchParams.get("code");
        const valid = url.searchParams.get("state") === state && code;
        response.end(valid ? "App created. The install page opens next." : "State mismatch.");
        if (!valid) return;
        server.close();
        server.closeAllConnections();
        done(code);
        return;
      }
      if (url.pathname !== "/") {
        response.statusCode = 404;
        response.end();
        return;
      }
      const manifest = JSON.stringify(appManifest(org, name, `http://127.0.0.1:${port}/callback`));
      const escaped = manifest.replaceAll("&", "&amp;").replaceAll('"', "&quot;");
      response.setHeader("content-type", "text/html");
      response.end(
        `<form id=f method=post action="https://github.com/organizations/${org}/settings/apps/new?state=${state}">` +
          `<input type=hidden name=manifest value="${escaped}"></form><script>f.submit()</script>`,
      );
    });
    server.listen(0, "127.0.0.1", () => {
      console.log('Click "Create GitHub App" on the page GitHub shows:');
      open(`http://127.0.0.1:${(server.address() as AddressInfo).port}/`);
    });
  });
}

function appManifest(org: string, name: string, redirectUrl: string) {
  const dashboard = process.env.DASHBOARD_URL?.replace(/\/+$/, "");
  const dashboards = dashboard ? [dashboard] : ["http://localhost:3000", "http://localhost:3100"];
  return {
    name,
    url: `https://github.com/${org}`,
    public: false,
    redirect_url: redirectUrl,
    callback_urls: dashboards.map((url) => `${url}/sign-in/github/callback`),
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

if (process.argv[2] === "up") await up();
else if (process.argv[2] === "down") await down();
else fail("Run make github-app-up or make github-app-down.");
