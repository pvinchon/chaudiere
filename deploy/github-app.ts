import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { basename, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { appJwt } from "../e2e/live/app.ts";
import { APP_KEYS as KEYS, fail, file, remove, save, setting } from "./settings.ts";
import { GITHUB as API, open } from "./wizard.ts";

type Owner = { login: string; type: string };
type App = { slug: string; name: string; owner: Owner };
type Installation = { repository_selection: "all" | "selected"; html_url: string };

const forTests = !process.env.SETTINGS_FILE;

const remake = forTests ? "make demo-init" : "make docker-init";
const undo = forTests ? "make demo-destroy" : `SETTINGS_FILE=${process.env.SETTINGS_FILE} node deploy/github-app.ts down`;
const LOGO = resolve(import.meta.dirname, "../brand/bot.png");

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
  let created = false;
  const set = KEYS.filter((key) => setting(key));
  if (app) {
    if (set.length < KEYS.length) {
      const missing = KEYS.filter((key) => !set.includes(key));
      fail(`${app.slug} exists, but ${file} has no ${missing.join(", ")}. Run ${undo}, then ${remake}.`);
    }
  } else {
    if (saved()) {
      console.log(`The App in ${basename(file)} no longer exists, so its settings are replaced.`);
      remove(KEYS);
    } else if (set.length) {
      fail(`${file} sets ${set.join(", ")} but no App. Remove them, then run ${remake} again.`);
    }
    await create();
    app = await find<App>("/app");
    if (!app) fail(`GitHub does not know the new App yet. Run ${remake} again in a minute.`);
    created = true;
  }
  await installed(app);
  console.log(`${app.slug} is ready on ${app.owner.login}.`);
  await logo(app, created);
}

async function logo(app: App, created: boolean) {
  const bot = await fetch(`${API}/users/${app.slug}%5Bbot%5D`).catch(() => undefined);
  if (!bot?.ok || new URL((await bot.json()).avatar_url).pathname.startsWith("/in/")) return;
  const how = `Drag this file onto "Display information" on the bot's settings page, and set the badge background color to #0066ff:\n  ${LOGO}`;
  if (!created) return console.log(`\nThe bot has no logo yet, which is optional. ${how}\n  ${settingsPage(app)}`);
  const finder = process.platform === "darwin";
  console.log(`\nBot logo (optional)\nIt is the picture next to the bot's comments, and GitHub takes it only by hand. ${how}${finder ? "\nFinder opens on the file, next to that page." : ""}`);
  if ((await open(settingsPage(app), true)) && finder) execFile("open", ["-R", LOGO], () => {});
}

const settingsPath = (owner: Owner) => (owner.type === "Organization" ? `organizations/${owner.login}/settings` : "settings");

function settingsPage(app: App) {
  return `https://github.com/${settingsPath(app.owner)}/apps/${app.slug}`;
}

async function create() {
  const { ORG: org, NAME: name } = process.env;
  if (!org || !name) fail(`Run ${remake}, which says which org and name to use.`);
  const found = await fetch(`${API}/users/${org}`);
  if (!found.ok) fail(`${org} was not found on GitHub (${found.status}).`);

  const code = await manifestCode(await found.json(), name);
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
  const enough = (installation?: Installation) => installation && (!forTests || installation.repository_selection === "all");
  let shown = "";
  for (;;) {
    const installation = await find<Installation>(`/${app.owner.type === "Organization" ? "orgs" : "users"}/${org}/installation`);
    if (enough(installation)) return;
    const page = installation?.html_url ?? `https://github.com/apps/${app.slug}/installations/new`;
    if (page !== shown) {
      console.log(
        installation
          ? '\nIt covers only some repositories, and the tests create new ones. On the page GitHub shows, choose "All repositories" and save.'
          : `\nInstall the bot\nIt can only see the repos it is installed on. On the page GitHub shows, choose ${forTests ? '"All repositories", because the tests create new ones' : "all repositories or only those it should work on"}, then click "Install".`,
      );
      await open(page);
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
    console.log(`\nDelete the bot\nGitHub deletes a bot only by hand, on its settings page. Click "Delete GitHub App" and confirm with its name, ${app.name}${process.platform === "darwin" ? " (copied, so you can paste it)" : ""}.`);
    await open(`${settingsPage(app)}/advanced`);
    console.log("Waiting for GitHub to say it is gone...");
    while (await find("/app")) await sleep(2_000);
  }
  remove(KEYS);
  console.log(`The App is gone, and its settings are removed from ${file}.`);
}

function manifestCode(owner: Owner, name: string): Promise<string> {
  const state = randomBytes(16).toString("hex");
  return new Promise((done) => {
    const server = createServer((request, response) => {
      const { port } = server.address() as AddressInfo;
      const url = new URL(request.url ?? "/", "http://127.0.0.1");
      if (url.pathname === "/callback") {
        const code = url.searchParams.get("code");
        const valid = url.searchParams.get("state") === state && code;
        response.end(valid ? "App created. Go back to the terminal for the next step." : "State mismatch.");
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
      const manifest = JSON.stringify(appManifest(owner.login, name, `http://127.0.0.1:${port}/callback`));
      const escaped = manifest.replaceAll("&", "&amp;").replaceAll('"', "&quot;");
      response.setHeader("content-type", "text/html");
      response.end(
        `<form id=f method=post action="https://github.com/${settingsPath(owner)}/apps/new?state=${state}">` +
          `<input type=hidden name=manifest value="${escaped}"></form><script>f.submit()</script>`,
      );
    });
    server.listen(0, "127.0.0.1", () => {
      console.log(
        `\nGitHub bot\nChaudiere reads issues, pushes branches and opens pull requests as its own bot, a private GitHub App that belongs to ${owner.login}. Its keys are saved for you. On the page GitHub shows, keep or change its name, then click "Create GitHub App".`,
      );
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
else fail(`Run ${remake} or ${undo}.`);
