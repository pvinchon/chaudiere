import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline/promises";
import { Writable } from "node:stream";

process.env.SETTINGS_FILE ||= "deploy.local.toml";
const { APP_KEYS, fail, file, save, setting } = await import("./settings.ts");

const CLAUDE = ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"];
const PASSED = [...APP_KEYS, ...CLAUDE, "DASHBOARD_URL", "PORT"];

function run(command: string, args: string[], env: Record<string, string> = {}) {
  const { status } = spawnSync(command, args, { stdio: "inherit", env: { ...process.env, ...env } });
  if (status !== 0) process.exit(status ?? 1);
}

const compose = (args: string[], env?: Record<string, string>) =>
  run("docker", ["compose", "-f", join(import.meta.dirname, "compose.yaml"), ...args], env);

const githubApp = (command: "up" | "down", env?: Record<string, string>) =>
  run(process.execPath, [join(import.meta.dirname, "github-app.ts"), command], env);

async function ask(question: string, otherwise: string, hidden = false) {
  if (!process.stdin.isTTY) fail(otherwise);
  const nowhere = new Writable({ write: (_text, _encoding, done) => done() });
  const lines = createInterface({ input: process.stdin, output: hidden ? nowhere : process.stdout, terminal: true });
  if (hidden) process.stdout.write(question);
  const answer = (await lines.question(question)).trim();
  lines.close();
  if (hidden) console.log();
  return answer || fail(otherwise);
}

async function isFree(port: number) {
  const server = createServer().listen(port, "127.0.0.1");
  const free = await once(server, "listening").then(() => true, () => false);
  server.close();
  return free;
}

async function choosePort() {
  for (let port = 3000; port < 3100; port++) if (await isFree(port)) return save({ PORT: String(port) });
  fail("No port from 3000 to 3099 is free.");
}

async function up() {
  if (spawnSync("docker", ["info"], { stdio: "ignore" }).status !== 0) fail("Docker is not running. Start it, then run make docker-up again.");

  const address = process.env.DASHBOARD_URL?.replace(/\/+$/, "");
  if (address && !address.startsWith("https://")) fail("DASHBOARD_URL must be an https address that GitHub can reach.");

  if (CLAUDE.some((key) => process.env[key])) {
    save(Object.fromEntries(CLAUDE.map((key) => [key, process.env[key] ?? ""])));
  } else if (!CLAUDE.some(setting)) {
    const key = await ask(
      "Claude API key, or a subscription token from `claude setup-token`: ",
      `Set ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN in ${file}, then run make docker-up again.`,
      true,
    );
    save({ [key.includes("-oat") ? "CLAUDE_CODE_OAUTH_TOKEN" : "ANTHROPIC_API_KEY"]: key });
  }

  if (!setting("PORT")) await choosePort();
  const known = setting("GITHUB_APP_ID");
  if (address && address !== setting("DASHBOARD_URL")) {
    save({ DASHBOARD_URL: address });
    if (known) console.log(`Add this callback URL on the bot's settings page on GitHub, or nobody can sign in:\n  ${address}/sign-in/github/callback`);
  }
  const dashboard = setting("DASHBOARD_URL") ?? `http://localhost:${setting("PORT")}`;

  const org = process.env.ORG || setting("ORG") || (await ask("GitHub org or user name that owns your repos: ", "Say who owns your repos: make docker-up ORG=my-org"));
  save({ ORG: org });
  githubApp("up", {
    ORG: org,
    NAME: process.env.NAME || `chaudiere-${org}`.slice(0, 34).replace(/-+$/, ""),
    DASHBOARD_URL: dashboard,
  });

  const settings = Object.fromEntries(PASSED.map((key) => [key, setting(key) ?? ""]));
  const tunnel = !setting("DASHBOARD_URL");
  if (!tunnel) compose(["--profile", "tunnel", "rm", "--stop", "--force", "tunnel"]);
  compose([...(tunnel ? ["--profile", "tunnel"] : []), "up", "--build", "--detach", "--wait"], {
    ...settings,
    TUNNEL: tunnel ? "http://tunnel:2000" : "",
  });
  console.log(`\nChaudiere is running.\nDashboard: ${dashboard}\nMention @${setting("GITHUB_APP_SLUG")} on an issue to start.`);
}

const command = process.argv[2];
if (command === "up") await up();
else if (command === "down") compose(["--profile", "tunnel", "down"]);
else if (command === "destroy") {
  githubApp("down");
  compose(["--profile", "tunnel", "down", "--volumes"]);
} else fail("Run make docker-up, make docker-down or make docker-destroy.");
