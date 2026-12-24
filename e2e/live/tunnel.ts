import { execFileSync, spawn } from "node:child_process";
import { closeSync, openSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { freePort, root, type Service, startService } from "../support/service.ts";
import { pointWebhookAt } from "./app.ts";

const lockPath = () =>
  resolve(
    root,
    execFileSync("git", ["rev-parse", "--git-common-dir"], { cwd: root, encoding: "utf8" }).trim(),
    "chaudiere-live.lock",
  );

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

export async function takeLiveLock(timeoutMs = 10 * 60_000) {
  const path = lockPath();
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      closeSync(openSync(path, "wx"));
      writeFileSync(path, String(process.pid));
      return () => unlinkSync(path);
    } catch {
      const holder = Number(readFileSync(path, "utf8")) || 0;
      if (holder && !alive(holder)) unlinkSync(path);
      else await new Promise((r) => setTimeout(r, 2_000));
    }
  }
  throw new Error(`another live run holds ${path}`);
}

export const DASHBOARD_PORT = 3100;

const tunnelFile = () => resolve(dirname(lockPath()), "chaudiere-tunnel.json");

async function ready(metrics: number) {
  return fetch(`http://127.0.0.1:${metrics}/ready`, { signal: AbortSignal.timeout(5_000) }).then(
    (r) => r.ok,
    () => false,
  );
}

async function keptTunnel(): Promise<{ port: number; url: string }> {
  try {
    const kept = JSON.parse(readFileSync(tunnelFile(), "utf8"));
    if (kept.port === DASHBOARD_PORT && alive(kept.pid) && (await ready(kept.metrics))) return kept;
    if (alive(kept.pid)) process.kill(kept.pid, "SIGTERM");
  } catch {}
  const port = DASHBOARD_PORT;
  const metrics = await freePort();
  const log = resolve(dirname(lockPath()), "chaudiere-tunnel.log");
  const out = openSync(log, "w");
  const child = spawn("cloudflared", [
    "tunnel",
    "--no-autoupdate",
    "--metrics",
    `127.0.0.1:${metrics}`,
    "--url",
    `http://127.0.0.1:${port}`,
  ], {
    detached: true,
    stdio: ["ignore", out, out],
  });
  child.unref();
  closeSync(out);
  const deadline = Date.now() + 90_000;
  let url = "";
  while (Date.now() < deadline) {
    const text = readFileSync(log, "utf8");
    if (/status 429|failed to (request|provision)/i.test(text)) {
      process.kill(child.pid!, "SIGTERM");
      throw new Error("trycloudflare refused a new tunnel (429); wait for the limit to lift");
    }
    url ||= text.match(/https:\/\/[a-z0-9-]+\.trycloudflare\.com/)?.[0] ?? "";
    if (url && (await ready(metrics))) {
      const kept = { pid: child.pid!, port, metrics, url };
      writeFileSync(tunnelFile(), JSON.stringify(kept));
      return kept;
    }
    await new Promise((r) => setTimeout(r, 2_000));
  }
  process.kill(child.pid!, "SIGTERM");
  throw new Error(`cloudflared gave no working URL; see ${log}`);
}

let shared: Promise<{ port: number; url: string }> | undefined;

export function sharedTunnel() {
  shared ??= (async () => {
    const release = await takeLiveLock();
    process.on("exit", release);
    const tunnel = await keptTunnel();
    await pointWebhookAt(`${tunnel.url}/webhooks/github`);
    return tunnel;
  })();
  return shared;
}

export async function liveService(env: Record<string, string> = {}, join?: Service) {
  const tunnel = await sharedTunnel();
  const service = await startService({
    join,
    env: {
      CODE_HOST: "github",
      GITHUB_WEBHOOK_SECRET: process.env.GITHUB_WEBHOOK_SECRET ?? "",
      GITHUB_APP_SLUG: process.env.GITHUB_APP_SLUG ?? "",
      PORT: String(tunnel.port),
      ...env,
    },
  });
  return { service, stop: () => service.stop() };
}
