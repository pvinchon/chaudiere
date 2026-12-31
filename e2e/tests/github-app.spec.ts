import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { once } from "node:events";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { expect, test as base } from "@playwright/test";

const deploy = resolve(import.meta.dirname, "../../deploy");
const terminal = resolve(import.meta.dirname, "../support/terminal.py");
const others = '[env]\nTEST_ORG_TOKEN = "kept"\nANTHROPIC_API_KEY = "also kept"';
const names = ["ID", "SLUG", "CLIENT_ID", "CLIENT_SECRET", "PRIVATE_KEY"].map((name) => `GITHUB_APP_${name}`);

const test = base.extend<{ world: Awaited<ReturnType<typeof startWorld>> }>({
  world: async ({}, use) => {
    const world = await startWorld();
    await use(world);
    world.stop();
  },
});

async function startWorld() {
  const github = { exists: false, logo: false, installed: undefined as "all" | "selected" | undefined, failing: 0, denied: "", requests: [] as string[] };
  const claude = { keys: ["claude-key", "claude-oat-good"] };
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const pem = privateKey.export({ type: "pkcs1", format: "pem" });
  const server = createServer((request, response) => {
    const answer = (status: number, body: unknown) => response.writeHead(status).end(JSON.stringify(body));
    const path = request.url ?? "";
    const token = (request.headers["x-api-key"] ?? request.headers.authorization ?? "").toString().replace("Bearer ", "");
    if (path === "/v1/models?limit=1") {
      return claude.keys.includes(token) ? answer(200, {}) : answer(401, { error: { message: "invalid key" } });
    }
    if (github.failing) return answer(github.failing, { message: "Refused" });
    if (path === "/users/acme") return answer(200, { login: "acme", type: "Organization" });
    if (path === "/users/someone") return answer(200, { login: "someone", type: "User" });
    if (token.startsWith("github-token-")) {
      const step = `${request.method} ${path.replace(/chaudiere-setup-check-\w+/, "check")}`;
      github.requests.push(step);
      if (token !== "github-token-good") return answer(401, { message: "Bad credentials" });
      if (step === github.denied) {
        response.setHeader("x-accepted-github-permissions", "administration=write");
        return answer(403, { message: "Resource not accessible by personal access token" });
      }
      if (step === "POST /repos/acme/check/pulls") return answer(422, { message: "Validation Failed" });
      return answer(200, {});
    }
    if (path === "/app-manifests/the-code/conversions") {
      github.exists = true;
      return answer(201, { id: 7, slug: "acme-bot", client_id: "client", client_secret: "hidden", pem, webhook_secret: "hook" });
    }
    if (path === "/app" && github.exists) {
      return answer(200, { slug: "acme-bot", name: "Acme Bot", owner: { login: "acme", type: "Organization" } });
    }
    if (path === "/users/acme-bot%5Bbot%5D" && github.exists) {
      return answer(200, { avatar_url: `https://avatars.githubusercontent.com/${github.logo ? "in/7" : "u/1"}?v=4` });
    }
    if (path === "/orgs/acme/installation" && github.installed) {
      return answer(200, { repository_selection: github.installed, html_url: "https://github.com/the-installation" });
    }
    answer(404, { message: "Not Found" });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");

  const folder = realpathSync(mkdtempSync(join(tmpdir(), "chaudiere-app-")));
  execFileSync("git", ["init", "-q", folder]);
  const bin = join(folder, "bin");
  mkdirSync(bin);
  const windows = join(folder, "windows");
  writeFileSync(windows, "");
  for (const command of ["open", "xdg-open", "pbcopy"]) {
    writeFileSync(join(bin, command), `#!/bin/sh\necho "$*" >> "${windows}"\n`);
    chmodSync(join(bin, command), 0o755);
  }
  writeFileSync(join(bin, "docker"), `#!/bin/sh\n[ "$1" = info ] && exit\necho "docker $*"\nenv\ncase "$*" in *" logs "*) [ ! -t 0 ] || exec sleep 60 ;; esac\n`);
  chmodSync(join(bin, "docker"), 0o755);
  const file = join(folder, "mise.local.toml");
  writeFileSync(file, others);
  const running = new Set<ReturnType<typeof spawn>>();

  const run = (command: "up" | "down" | "init", script = "github-app.ts", env = {}, inTerminal = false) => {
    const line = [process.execPath, join(deploy, script), command];
    const [program, ...args] = inTerminal ? ["/usr/bin/python3", terminal, ...line] : line;
    const child = spawn(program, args, {
      cwd: folder,
      env: {
        PATH: `${bin}${delimiter}${process.env.PATH}`,
        GITHUB_API_URL: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
        ANTHROPIC_UPSTREAM: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
        ORG: "acme",
        NAME: "acme-bot",
        ...env,
      },
    });
    running.add(child);
    let output = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    child.stderr.on("data", (chunk) => (output += chunk));
    const exit = once(child, "exit").then(([code]) => code);
    return { exit, output: () => output, says: (text: string | RegExp) => expect.poll(() => output).toMatch(text), types: (text: string) => child.stdin.write(`${text}\r`), kill: () => child.kill() };
  };
  const stop = () => {
    for (const child of running) child.kill();
    server.close();
    server.closeAllConnections();
    rmSync(folder, { recursive: true, force: true });
  };
  return { github, claude, run, stop, windows: () => readFileSync(windows, "utf8"), deployed: () => readFileSync(join(folder, "deploy.local.toml"), "utf8"), pem: String(pem), settings: () => readFileSync(file, "utf8"), write: (text: string) => writeFileSync(file, text) };
}

async function confirmCreation(up: { output: () => string; says: (text: RegExp) => Promise<void> }) {
  await up.says(/http:\/\/127\.0\.0\.1:\d+\//);
  const page = await (await fetch(up.output().match(/http:\/\/127\.0\.0\.1:\d+\//)![0])).text();
  const manifest = JSON.parse(page.match(/value="([^"]*)"/)![1].replaceAll("&quot;", '"').replaceAll("&amp;", "&"));
  const state = page.match(/state=(\w+)/)![1];
  await fetch(`${manifest.redirect_url}?code=the-code&state=wrong`);
  await fetch(`${manifest.redirect_url}?code=the-code&state=${state}`);
  return manifest;
}

test("an App comes up, survives an interruption, and goes down leaving the other settings alone", async ({ world }) => {
  const { github, run, settings } = world;
  const first = run("up");
  const manifest = await confirmCreation(first);
  expect(manifest.name).toBe("acme-bot");
  expect(manifest.callback_urls).toEqual([3000, 3100].map((port) => `http://localhost:${port}/sign-in/github/callback`));
  await first.says(/apps\/acme-bot\/installations\/new/);
  first.kill();
  await first.exit;

  const saved = settings();
  expect(saved.startsWith(`${others}\n`)).toBe(true);
  for (const name of [...names, "GITHUB_WEBHOOK_SECRET"]) expect(saved).toMatch(new RegExp(`^${name} = `, "m"));
  expect(saved).toContain(world.pem.trimEnd());
  expect(saved).toMatch(/^SESSION_SECRET = "[0-9a-f]{64}"$/m);

  const second = run("up");
  await second.says(/installations\/new/);
  github.installed = "selected";
  await second.says(/covers only some repositories[^]*the-installation/);
  github.installed = "all";
  expect(await second.exit).toBe(0);
  expect(second.output()).toContain("acme-bot is ready on acme.");
  expect(second.output()).not.toContain("Create GitHub App");
  expect(second.output()).toMatch(/no logo yet, which is optional[^]*#0066ff[^]*brand\/bot\.png\n[^]*settings\/apps\/acme-bot\n/);
  expect(world.windows()).not.toMatch(/bot\.png|settings\/apps/);
  github.logo = true;
  const third = run("up");
  expect(await third.exit).toBe(0);
  expect(third.output()).not.toContain("logo");
  expect(settings()).toBe(saved);

  const down = run("down");
  await down.says(/organizations\/acme\/settings\/apps\/acme-bot\/advanced/);
  await down.says("Waiting for GitHub to say it is gone...");
  github.failing = 500;
  await down.says("Trying again until it does.");
  expect(settings()).toBe(saved);
  github.exists = false;
  github.failing = 0;
  expect(await down.exit).toBe(0);
  expect(settings()).toBe(`${others}\n`);
  expect(await run("down").exit).toBe(0);
});

test("an App from before sign-in is refused by up and removed by down", async ({ world }) => {
  world.github.exists = true;
  world.write(`[env]\nGITHUB_APP_ID = "7"\nGITHUB_APP_SLUG = "acme-bot"\nGITHUB_APP_PRIVATE_KEY = '''\n${world.pem}'''\nGITHUB_WEBHOOK_SECRET = "hook"\nTEST_ORG_TOKEN = "kept"`);
  const up = world.run("up");
  expect(await up.exit).toBe(1);
  expect(up.output()).toContain("Run make demo-destroy, then make demo-init.");
  const down = world.run("down");
  await down.says(/advanced/);
  world.github.exists = false;
  expect(await down.exit).toBe(0);
  expect(world.settings()).toBe('[env]\nTEST_ORG_TOKEN = "kept"');
});

test("demo-init asks for each value, tests it, saves it, and run again asks for nothing", async ({ world }) => {
  const { github, claude, run, settings, write } = world;
  write("[env]\n");
  const env = { ORG: "", NAME: "", TEST_ORG: "other" };
  const first = run("init", "demo.ts", env, true);
  await first.says(/claude setup-token[^]*Paste the token.*: $/);
  first.types("claude-key");
  await first.says(/not a subscription token[^]*Paste the token.*: $/);
  first.types("claude-oat-bad");
  await first.says(/Claude refused it: invalid key[^]*Paste the token.*: $/);
  expect(settings()).toBe("[env]\n");
  first.types("claude-oat-good");
  await first.says(/Name of the org \[other\]: /);
  first.types("someone");
  await first.says(/someone is a personal account[^]*Name of the org/);
  first.types("acme");
  await first.says(/GitHub token for acme\r?\n[^]*Press Enter to open it in your browser: /);
  expect(world.windows()).toBe("");
  first.types("");
  await first.says(/personal-access-tokens\/new\?\S*target_name=acme\S*administration=write[^]*Paste the token.*: $/);
  github.denied = "DELETE /repos/acme/check";
  first.types("github-token-good");
  await first.says(/would not let this token delete a repo: 403 .*administration=write[^]*github\.com\/acme\/chaudiere-setup-check-\w+\/settings[^]*Paste the token.*: $/);
  expect(settings()).not.toContain("TEST_ORG");
  github.denied = "";
  github.requests.length = 0;
  first.types("github-token-good");
  github.installed = "selected";
  await first.says(/GitHub bot\r?\n[^]*"Create GitHub App"\.[^]*Press Enter[^]*: /);
  expect(world.windows()).not.toContain("127.0.0.1");
  first.types("");
  const manifest = await confirmCreation(first);
  expect(manifest.name).toBe("chaudiere-test-acme");
  expect(github.requests).toEqual(["POST /orgs/acme/repos", "PUT /repos/acme/check/contents/check.txt", "POST /repos/acme/check/issues", "POST /repos/acme/check/pulls", "DELETE /repos/acme/check"]);
  await first.says(/covers only some repositories[^]*Press Enter[^]*: /);
  expect(world.windows()).not.toContain("the-installation");
  first.types("");
  await first.says("Waiting for GitHub to say it is installed...");
  await expect.poll(world.windows).toContain("the-installation");
  github.installed = "all";
  await first.says(/Bot logo \(optional\)[^]*or type s to skip: /);
  first.types("s");
  expect(await first.exit).toBe(0);
  expect(world.windows()).not.toMatch(/bot\.png|settings\/apps/);
  for (const secret of ["claude-oat", "github-token"]) expect(first.output()).not.toContain(secret);

  const saved = settings();
  for (const line of ['CLAUDE_CODE_OAUTH_TOKEN = "claude-oat-good"', 'TEST_ORG = "acme"', 'TEST_ORG_TOKEN = "github-token-good"', 'GITHUB_APP_ID = "7"']) {
    expect(saved.split("\n")).toContain(line);
  }
  github.requests.length = 0;
  const again = run("init", "demo.ts", { ...env, TEST_ORG: "acme" });
  expect(await again.exit).toBe(0);
  expect(github.requests).toEqual(["GET /orgs/acme"]);
  expect(settings()).toBe(saved);

  const moved = run("init", "demo.ts", { ORG: "elsewhere", TEST_ORG: "acme" });
  expect(await moved.exit).toBe(1);
  expect(moved.output()).toContain("The test bot is on acme.");

  claude.keys = [];
  const revoked = run("init", "demo.ts", { ...env, TEST_ORG: "acme" });
  expect(await revoked.exit).toBe(1);
  expect(revoked.output()).toMatch(/Claude refused it[^]*Set CLAUDE_CODE_OAUTH_TOKEN, or run make demo-init in a terminal/);
  expect(settings()).toBe(saved);
});

test("docker-init takes either kind of Claude key, and Ctrl-C leaves without saving", async ({ world }) => {
  const env = { ORG: "", NAME: "" };
  const stopped = world.run("init", "docker.ts", env, true);
  await stopped.says(/Paste the key or token.*: $/);
  stopped.types("\x03");
  expect(await stopped.exit).toBe(130);
  expect(stopped.output()).not.toContain("Error");

  world.github.installed = "all";
  const init = world.run("init", "docker.ts", env, true);
  await init.says(/Paste the key or token.*: $/);
  init.types("claude-oat-good");
  await init.says("Name of the org or user: ");
  init.types("acme");
  await init.says(/GitHub bot[^]*Press Enter[^]*: /);
  init.types("");
  await confirmCreation(init);
  await init.says(/or type s to skip: /);
  init.types("");
  expect(await init.exit).toBe(0);
  await expect.poll(world.windows).toContain("settings/apps/acme-bot");
  expect(init.output()).not.toContain("docker compose");
  expect(world.deployed()).toContain('CLAUDE_CODE_OAUTH_TOKEN = "claude-oat-good"');
});

test("settings stay when GitHub refuses to say whether the App exists", async ({ world }) => {
  const settings = `[env]\nGITHUB_APP_ID = "7"\nGITHUB_APP_PRIVATE_KEY = '''\n${world.pem}'''\n`;
  world.write(settings);
  world.github.failing = 401;
  for (const command of ["up", "down"] as const) {
    const refused = world.run(command);
    expect(await refused.exit).toBe(1);
    expect(refused.output()).toContain("GitHub answered 401");
  }
  expect(world.settings()).toBe(settings);
});

test("an App deleted by hand is replaced by up", async ({ world }) => {
  world.write(`[env]\nGITHUB_APP_ID = "6"\nGITHUB_APP_PRIVATE_KEY = '''\n${world.pem}'''\n`);
  world.github.installed = "all";
  const up = world.run("up");
  await confirmCreation(up);
  expect(await up.exit).toBe(0);
  expect(world.settings().match(/^GITHUB_APP_ID = .*$/gm)).toEqual(['GITHUB_APP_ID = "7"']);
});

test("docker-up creates the bot, starts everything behind a tunnel, stops on Ctrl+C, and run again asks for nothing", async ({ world }) => {
  world.github.installed = "selected";
  world.github.logo = true;
  const env = { ORG: "acme", NAME: "", TEST_ORG: "other", ANTHROPIC_API_KEY: "claude-key" };
  const first = world.run("up", "docker.ts", env);
  const manifest = await confirmCreation(first);
  expect(await first.exit).toBe(0);
  expect(manifest.name).toBe("chaudiere-acme");
  const dashboard = first.output().match(/^Dashboard: (.*)$/m)![1];
  expect(dashboard).toMatch(/^http:\/\/localhost:30\d\d$/);
  expect(manifest.callback_urls).toEqual([`${dashboard}/sign-in/github/callback`]);
  expect(first.output()).toMatch(/^docker compose .*--profile tunnel up --build --detach --wait$/m);
  for (const line of ["TUNNEL=http://tunnel:2000", "GITHUB_APP_SLUG=acme-bot", "ANTHROPIC_API_KEY=claude-key", "DASHBOARD_URL="]) {
    expect(first.output().split("\n")).toContain(line);
  }
  expect(world.settings()).toBe(others);

  const saved = world.deployed();
  expect(saved).not.toContain("TEST_ORG");
  const again = world.run("up", "docker.ts", { ...env, ORG: "", DETACH: "1" });
  expect(await again.exit).toBe(0);
  expect(again.output()).not.toMatch(/^docker compose .* (logs|stop)/m);
  expect(again.output()).toContain(`Dashboard: ${dashboard}\n`);
  expect(world.deployed()).toBe(saved);

  const watched = world.run("up", "docker.ts", env, true);
  await watched.says(/Press Ctrl\+C to stop it[^]*docker compose .* logs --follow/);
  expect(watched.output()).not.toMatch(/docker compose .* stop/);
  watched.types("\x03");
  await watched.says(/docker compose .*--profile tunnel stop/);
  expect(await watched.exit).toBe(0);

  const switched = world.run("up", "docker.ts", { ANTHROPIC_API_KEY: "", CLAUDE_CODE_OAUTH_TOKEN: "claude-oat-good" });
  expect(await switched.exit).toBe(0);
  expect(world.deployed().match(/^(ANTHROPIC|CLAUDE).*$/gm)).toEqual(['CLAUDE_CODE_OAUTH_TOKEN = "claude-oat-good"', 'ANTHROPIC_API_KEY = ""']);

  const served = world.run("up", "docker.ts", { ...env, DASHBOARD_URL: "https://bot.acme.dev/" });
  expect(await served.exit).toBe(0);
  expect(served.output()).toContain("https://bot.acme.dev/sign-in/github/callback");
  expect(served.output()).toMatch(/^docker compose \S+ \S+ up --build --detach --wait$/m);
  expect(served.output().split("\n")).toContain("TUNNEL=");
});

test("docker-up without a Claude key or an org says what to set instead of waiting", async ({ world }) => {
  const keyless = world.run("up", "docker.ts", { ORG: "" });
  expect(await keyless.exit).toBe(1);
  expect(keyless.output()).toContain("Set ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN");
  const nowhere = world.run("up", "docker.ts", { ORG: "", ANTHROPIC_API_KEY: "claude-key" });
  expect(await nowhere.exit).toBe(1);
  expect(nowhere.output()).toContain("make docker-init ORG=my-org");
});
