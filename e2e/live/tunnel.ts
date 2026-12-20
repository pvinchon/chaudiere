import { execFileSync, spawn } from "node:child_process";
import { closeSync, openSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { freePort, root, startService } from "../support/service.ts";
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

export async function openTunnel(port: number) {
  const child = spawn("cloudflared", ["tunnel", "--no-autoupdate", "--url", `http://127.0.0.1:${port}`], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  const url = await new Promise<string>((resolveUrl, reject) => {
    const timer = setTimeout(() => reject(new Error("cloudflared gave no URL")), 60_000);
    child.stderr.on("data", (chunk: Buffer) => {
      const match = chunk.toString().match(/https:\/\/[a-z0-9-]+\.trycloudflare\.com/);
      if (match) {
        clearTimeout(timer);
        resolveUrl(match[0]);
      }
    });
    child.on("exit", () => reject(new Error("cloudflared exited")));
  });
  const deadline = Date.now() + 90_000;
  while (Date.now() < deadline) {
    const status = await fetch(`${url}/webhooks/github`, { method: "POST" }).then((r) => r.status, () => 0);
    if (status === 401 || status === 502) break;
    await new Promise((r) => setTimeout(r, 2_000));
  }
  return {
    url,
    close: () => {
      child.kill("SIGTERM");
    },
  };
}

let shared: Promise<{ port: number; url: string }> | undefined;

function sharedTunnel() {
  shared ??= (async () => {
    const release = await takeLiveLock();
    const port = await freePort();
    const tunnel = await openTunnel(port);
    process.on("exit", () => {
      tunnel.close();
      release();
    });
    await pointWebhookAt(`${tunnel.url}/webhooks/github`);
    return { port, url: tunnel.url };
  })();
  return shared;
}

export async function liveService(env: Record<string, string> = {}) {
  const tunnel = await sharedTunnel();
  const service = await startService({
    env: {
      CODE_HOST: "github",
      GITHUB_WEBHOOK_SECRET: process.env.GITHUB_WEBHOOK_SECRET ?? "",
      GITHUB_APP_SLUG: process.env.GITHUB_APP_SLUG ?? "",
      WEBHOOK_PORT: String(tunnel.port),
      ...env,
    },
  });
  return { service, stop: () => service.stop() };
}
