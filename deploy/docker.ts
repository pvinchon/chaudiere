import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { join } from "node:path";

process.env.SETTINGS_FILE ||= "deploy.local.toml";
const { APP_KEYS, fail, file, save, setting } = await import("./settings.ts");
const { claudeProblem, githubApp, isSubscription, ownerProblem, run, settle } = await import("./wizard.ts");

const CLAUDE = ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"];
const PASSED = [...APP_KEYS, ...CLAUDE, "DASHBOARD_URL", "PORT"];

const COMPOSE_FILE = join(import.meta.dirname, "compose.yaml");

const compose = (args: string[], env?: Record<string, string>) => run("docker", ["compose", "-f", COMPOSE_FILE, ...args], env);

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

async function init() {
  const address = process.env.DASHBOARD_URL?.replace(/\/+$/, "");
  if (address && !address.startsWith("https://")) fail("DASHBOARD_URL must be an https address that GitHub can reach.");

  const claude = await settle({
    value: [...CLAUDE.map((key) => process.env[key]), ...CLAUDE.map(setting)].find(Boolean),
    explain: () =>
      console.log("\nClaude key\nThe agents work with it. Either make an API key, which is paid per use:\n  https://platform.claude.com/settings/keys\nor use your Claude subscription: run this in another terminal, and copy the token it prints:\n  mise exec claude -- claude setup-token"),
    question: "Paste the key or token (it stays hidden)",
    otherwise: "Set ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN, or run make docker-init in a terminal.",
    hidden: true,
    check: claudeProblem,
  });
  const subscription = isSubscription(claude);
  save({ CLAUDE_CODE_OAUTH_TOKEN: subscription ? claude : "", ANTHROPIC_API_KEY: subscription ? "" : claude });

  if (!setting("PORT")) await choosePort();
  const known = setting("GITHUB_APP_ID");
  if (address && address !== setting("DASHBOARD_URL")) {
    save({ DASHBOARD_URL: address });
    if (known) console.log(`Add this callback URL on the bot's settings page on GitHub, or nobody can sign in:\n  ${address}/sign-in/github/callback`);
  }
  const dashboard = setting("DASHBOARD_URL") ?? `http://localhost:${setting("PORT")}`;

  const owner = process.env.ORG || setting("ORG");
  const org =
    (known && owner) ||
    (await settle({
      value: owner,
      explain: () => console.log("\nGitHub org\nThe bot is created on the org or user that owns the repos it should work on."),
      question: "Name of the org or user",
      otherwise: "Say who owns your repos: make docker-init ORG=my-org",
      check: (name) => ownerProblem(name, false),
    }));
  save({ ORG: org });
  githubApp("up", {
    ORG: org,
    NAME: process.env.NAME || `chaudiere-${org}`.slice(0, 34).replace(/-+$/, ""),
    DASHBOARD_URL: dashboard,
  });
  return dashboard;
}

async function up() {
  if (spawnSync("docker", ["info"], { stdio: "ignore" }).status !== 0) fail("Docker is not running. Start it, then run make docker-up again.");

  const dashboard = await init();
  const settings = Object.fromEntries(PASSED.map((key) => [key, setting(key) ?? ""]));
  const tunnel = !setting("DASHBOARD_URL");
  if (!tunnel) compose(["--profile", "tunnel", "rm", "--stop", "--force", "tunnel"]);
  const stay = !process.env.DETACH;
  if (stay) {
    for (const signal of ["SIGINT", "SIGHUP"]) process.on(signal, () => {});
    process.once("exit", (code) => [0, 130].includes(code) && compose(["--profile", "tunnel", "stop"]));
  }
  compose([...(tunnel ? ["--profile", "tunnel"] : []), "up", "--build", "--detach", "--wait"], {
    ...settings,
    TUNNEL: tunnel ? "http://tunnel:2000" : "",
  });
  console.log(`\nChaudiere is running.\nDashboard: ${dashboard}\nMention @${setting("GITHUB_APP_SLUG")} on an issue to start.`);
  if (!stay) return;
  console.log("Press Ctrl+C to stop it.\n");
  spawnSync("docker", ["compose", "-f", COMPOSE_FILE, "logs", "--follow", "--no-log-prefix", "--tail", "20", "service"], { stdio: "inherit" });
}

const command = process.argv[2];
if (command === "up") await up();
else if (command === "init") {
  await init();
  console.log(`Everything is set up in ${file}. Run make docker-up to start it.`);
} else if (command === "down") compose(["--profile", "tunnel", "down"]);
else if (command === "destroy") {
  githubApp("down");
  compose(["--profile", "tunnel", "down", "--volumes"]);
} else fail("Run make docker-init, make docker-up, make docker-down or make docker-destroy.");
