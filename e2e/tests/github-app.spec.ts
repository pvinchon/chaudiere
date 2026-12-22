import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { once } from "node:events";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { expect, test as base } from "@playwright/test";

const script = resolve(import.meta.dirname, "../live/github-app.ts");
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
  const github = { exists: false, logo: false, installed: undefined as "all" | "selected" | undefined, failing: 0 };
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const pem = privateKey.export({ type: "pkcs1", format: "pem" });
  const server = createServer((request, response) => {
    const answer = (status: number, body: unknown) => response.writeHead(status).end(JSON.stringify(body));
    const path = request.url ?? "";
    if (github.failing) return answer(github.failing, { message: "Refused" });
    if (path === "/orgs/acme") return answer(200, {});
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
  for (const command of ["open", "xdg-open", "pbcopy"]) {
    writeFileSync(join(bin, command), "#!/bin/sh\n");
    chmodSync(join(bin, command), 0o755);
  }
  const file = join(folder, "mise.local.toml");
  writeFileSync(file, others);
  const running = new Set<ReturnType<typeof spawn>>();

  const run = (command: "up" | "down") => {
    const child = spawn(process.execPath, [script, command], {
      cwd: folder,
      env: {
        PATH: `${bin}${delimiter}${process.env.PATH}`,
        GITHUB_API_URL: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
        TEST_ORG: "acme",
        NAME: "acme-bot",
      },
    });
    running.add(child);
    let output = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    child.stderr.on("data", (chunk) => (output += chunk));
    const exit = once(child, "exit").then(([code]) => code);
    return { exit, output: () => output, says: (text: string | RegExp) => expect.poll(() => output).toMatch(text), kill: () => child.kill() };
  };
  const stop = () => {
    for (const child of running) child.kill();
    server.close();
    server.closeAllConnections();
    rmSync(folder, { recursive: true, force: true });
  };
  return { github, run, stop, pem: String(pem), settings: () => readFileSync(file, "utf8"), write: (text: string) => writeFileSync(file, text) };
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
  expect(second.output()).toMatch(/no logo yet[^]*#0066ff[^]*brand\/bot\.png\n[^]*settings\/apps\/acme-bot\n/);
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
  expect(up.output()).toContain("Run make github-app-down, then make github-app-up.");
  const down = world.run("down");
  await down.says(/advanced/);
  world.github.exists = false;
  expect(await down.exit).toBe(0);
  expect(world.settings()).toBe('[env]\nTEST_ORG_TOKEN = "kept"');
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
