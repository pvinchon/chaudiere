import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer as createHttpServer, type IncomingHttpHeaders } from "node:http";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

export const root = resolve(import.meta.dirname, "../..");

export type Service = {
  url: string;
  port: number;
  webhookUrl: string;
  proxyUrl: string;
  upstream: IncomingHttpHeaders[];
  data: string;
  kill: (signal: NodeJS.Signals) => Promise<void>;
  database: string;
  stop: () => Promise<void>;
};

export const WEBHOOK_SECRET = "e2e-webhook-secret";
export const ANTHROPIC_KEY = "e2e-anthropic-key";
export const BOT = "chaudiere-bot";

async function fakeAnthropic() {
  const requests: IncomingHttpHeaders[] = [];
  const server = createHttpServer((request, response) => {
    requests.push(request.headers);
    request.resume();
    response.writeHead(200, { "content-type": "application/json" }).end('{"type":"message"}');
  }).listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no port");
  return { url: `http://127.0.0.1:${address.port}`, requests, close: () => server.close() };
}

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
  join: other,
}: { database?: string; env?: Record<string, string>; join?: Service } = {}): Promise<Service> {
  if (other) database = other.database;
  const databaseUrl = `postgresql://${env("DATABASE_USER")}:${env("DATABASE_PASSWORD")}@localhost:${env("DATABASE_PORT")}/${database}`;
  if (!other) {
    postgres("createdb", database);
    execFileSync(resolve(root, "target/debug/database"), ["migration", "apply"], {
      env: { ...process.env, DATABASE_URL: databaseUrl },
      stdio: "pipe",
    });
  }
  const port = await freePort();
  const webhookPort = extra.WEBHOOK_PORT ? Number(extra.WEBHOOK_PORT) : await freePort();
  const url = `http://127.0.0.1:${port}`;
  const anthropic = await fakeAnthropic();
  const data = mkdtempSync(join(tmpdir(), "chaudiere-e2e-"));
  const child = spawn(resolve(root, "target/debug/service"), {
    env: {
      ...process.env,
      PORT: String(port),
      WEBHOOK_PORT: String(webhookPort),
      GITHUB_WEBHOOK_SECRET: WEBHOOK_SECRET,
      GITHUB_APP_SLUG: BOT,
      AGENT_COMMAND: resolve(root, "e2e/support/fake-agent.mjs"),
      ANTHROPIC_UPSTREAM: anthropic.url,
      ANTHROPIC_API_KEY: ANTHROPIC_KEY,
      CLAUDE_CODE_OAUTH_TOKEN: "",
      DATA_DIR: data,
      FAKE_REMOTES: other ? join(other.data, "fake-remotes") : join(data, "fake-remotes"),
      DATABASE_URL: databaseUrl,
      RUST_LOG: "warn",
      ...extra,
    },
    stdio: ["ignore", "ignore", "inherit"],
  });
  let exited = false;
  child.on("exit", () => (exited = true));
  const kill = async (signal: NodeJS.Signals) => {
    if (!exited) {
      child.kill(signal);
      await once(child, "exit");
    }
  };
  const stop = async () => {
    await kill("SIGTERM");
    if (!other) postgres("dropdb", "--force", database);
    anthropic.close();
    rmSync(data, { recursive: true, force: true });
  };
  try {
    await waitForHealth(url, () => exited);
  } catch (error) {
    await stop();
    throw error;
  }
  return {
    url,
    port,
    webhookUrl: `http://127.0.0.1:${webhookPort}/webhooks/github`,
    proxyUrl: `${url}/proxy/anthropic`,
    upstream: anthropic.requests,
    data,
    database,
    kill,
    stop,
  };
}
