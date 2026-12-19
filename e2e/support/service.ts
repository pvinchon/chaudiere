import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { createServer } from "node:net";
import { resolve } from "node:path";

export const root = resolve(import.meta.dirname, "../..");

export type Service = {
  url: string;
  port: number;
  webhookUrl: string;
  database: string;
  stop: () => Promise<void>;
};

export const WEBHOOK_SECRET = "e2e-webhook-secret";

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run the tests through make`);
  return value;
};

const postgres = (...args: string[]) =>
  execFileSync("docker", ["compose", "-f", "platform/database/compose.yaml", "exec", "-T", "postgres", ...args, "-U", env("DATABASE_USER")], {
    cwd: root,
    stdio: "pipe",
  });

export async function freePort(): Promise<number> {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  server.close();
  if (!address || typeof address === "string") throw new Error("no port");
  return address.port;
}

export const uniqueDatabase = (label = "test") => `chaudiere_${label}_${randomBytes(4).toString("hex")}`;

async function waitForHealth(url: string, exited: () => boolean) {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    if (exited()) throw new Error("the service exited before it was healthy");
    const healthy = await fetch(`${url}/health`).then((r) => r.ok, () => false);
    if (healthy) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`the service at ${url} never became healthy`);
}

export async function startService({
  database = uniqueDatabase(),
  env: extra = {},
}: { database?: string; env?: Record<string, string> } = {}): Promise<Service> {
  postgres("createdb", database);
  const databaseUrl = `postgresql://${env("DATABASE_USER")}:${env("DATABASE_PASSWORD")}@localhost:${env("DATABASE_PORT")}/${database}`;
  execFileSync(resolve(root, "target/debug/database"), ["migration", "apply"], {
    env: { ...process.env, DATABASE_URL: databaseUrl },
    stdio: "pipe",
  });
  const port = await freePort();
  const webhookPort = await freePort();
  const url = `http://127.0.0.1:${port}`;
  const child = spawn(resolve(root, "target/debug/service"), {
    env: {
      ...process.env,
      PORT: String(port),
      WEBHOOK_PORT: String(webhookPort),
      GITHUB_WEBHOOK_SECRET: WEBHOOK_SECRET,
      DATABASE_URL: databaseUrl,
      RUST_LOG: "warn",
      ...extra,
    },
    stdio: ["ignore", "ignore", "inherit"],
  });
  let exited = false;
  child.on("exit", () => (exited = true));
  const stop = async () => {
    if (!exited) {
      child.kill("SIGTERM");
      await once(child, "exit");
    }
    postgres("dropdb", "--force", database);
  };
  try {
    await waitForHealth(url, () => exited);
  } catch (error) {
    await stop();
    throw error;
  }
  return { url, port, webhookUrl: `http://127.0.0.1:${webhookPort}/webhooks/github`, database, stop };
}
