import { execFile, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { join } from "node:path";
import { createInterface } from "node:readline/promises";
import { Writable } from "node:stream";
import { fail } from "./settings.ts";

type Prompt = { question: string; hidden?: boolean; suggestion?: string };
type Settle = Prompt & { otherwise: string; value?: string; explain: () => void | Promise<void>; check: (value: string) => Promise<string | undefined> };

export const GITHUB = process.env.GITHUB_API_URL || "https://api.github.com";
const CLAUDE = process.env.ANTHROPIC_UPSTREAM || "https://api.anthropic.com";

export async function open(url: string, skippable = false) {
  if (process.stdin.isTTY) {
    const answer = await ask({ question: `Press Enter to open it in your browser${skippable ? ", or type s to skip" : ""}` });
    if (skippable && answer) return false;
  }
  console.log(`  ${url}`);
  execFile(process.platform === "darwin" ? "open" : "xdg-open", [url], () => {});
  return true;
}

export function run(command: string, args: string[], env: Record<string, string> = {}) {
  const { status } = spawnSync(command, args, { stdio: "inherit", env: { ...process.env, ...env } });
  if (status !== 0) process.exit(status ?? 130);
}

export const githubApp = (command: "up" | "down", env?: Record<string, string>) =>
  run(process.execPath, [join(import.meta.dirname, "github-app.ts"), command], env);

async function ask({ question, hidden, suggestion = "" }: Prompt) {
  const nowhere = new Writable({ write: (_text, _encoding, done) => done() });
  const lines = createInterface({ input: process.stdin, output: hidden ? nowhere : process.stdout, terminal: true });
  const stopped = () => process.exit(130);
  lines.once("close", stopped);
  const prompt = `${question}${suggestion && ` [${suggestion}]`}: `;
  if (hidden) process.stdout.write(prompt);
  const answer = (await lines.question(prompt)).trim();
  lines.off("close", stopped);
  lines.close();
  if (hidden) console.log();
  return answer || suggestion;
}

export async function settle({ value, explain, check, otherwise, ...prompt }: Settle) {
  for (let explained = false; ; ) {
    if (value) {
      const problem = /^[\w.-]+$/.test(value) ? await check(value) : "That has characters that do not belong in it.";
      if (!problem) return value;
      console.log(problem);
    }
    if (!process.stdin.isTTY) fail(otherwise);
    if (!explained) await explain();
    explained = true;
    value = await ask(prompt);
  }
}

async function call(url: string, init: RequestInit) {
  const response = await fetch(url, init).catch((error) => fail(`${new URL(url).host} could not be reached: ${error.cause?.message ?? error}`));
  const body = await response.json().catch(() => ({}));
  return { status: response.status, ok: response.ok, body, needs: response.headers.get("x-accepted-github-permissions") };
}

const github = (path: string, token?: string, method = "GET", body?: unknown) =>
  call(`${GITHUB}${path}`, {
    method,
    headers: { accept: "application/vnd.github+json", ...(token && { authorization: `Bearer ${token}` }) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });

export const isSubscription = (key: string) => key.includes("-oat");

export async function claudeProblem(key: string) {
  const { status, ok, body } = await call(`${CLAUDE}/v1/models?limit=1`, {
    headers: {
      "anthropic-version": "2023-06-01",
      ...(isSubscription(key) ? { authorization: `Bearer ${key}`, "anthropic-beta": "oauth-2025-04-20" } : { "x-api-key": key }),
    },
  });
  if (status === 401 || status === 403) return `Claude refused it: ${body.error?.message ?? status}`;
  if (!ok) console.log(`Claude answered ${status}, so the key could not be tested. Carrying on with it.`);
}

export async function ownerProblem(owner: string, orgOnly: boolean) {
  const { status, ok, body } = await github(`/users/${owner}`);
  if (status === 404) return `GitHub has no org or user called ${owner}.`;
  if (!ok) fail(`GitHub answered ${status}: ${body.message}`);
  if (orgOnly && body.type !== "Organization") return `${owner} is a personal account, and this needs an org.`;
}

export async function savedTokenProblem(token: string, org: string) {
  const { status, ok, body } = await github(`/orgs/${org}`, token);
  if (status === 401) return "GitHub no longer accepts the saved token.";
  if (!ok) fail(`GitHub answered ${status}: ${body.message}`);
}

export async function newTokenProblem(token: string, org: string) {
  const name = `chaudiere-setup-check-${randomBytes(4).toString("hex")}`;
  const repo = `/repos/${org}/${name}`;
  const refusal = (to: string, { status, body, needs }: Awaited<ReturnType<typeof github>>) =>
    `GitHub would not let this token ${to}: ${status} ${body.message ?? ""}${needs ? ` (it needs ${needs})` : ""}`;

  console.log(`Testing it on a temporary repo, ${org}/${name}...`);
  const created = await github(`/orgs/${org}/repos`, token, "POST", { name, description: "Temporary: tests a token, then is deleted" });
  if (!created.ok) return refusal(`create a repo in ${org}`, created);

  const problems = [];
  const file = await github(`${repo}/contents/check.txt`, token, "PUT", { message: "Check", content: "" });
  if (!file.ok) problems.push(refusal("write a file", file));
  const issue = await github(`${repo}/issues`, token, "POST", { title: "Check" });
  if (!issue.ok) problems.push(refusal("open an issue", issue));
  const pull = await github(`${repo}/pulls`, token, "POST", { title: "Check", head: "missing", base: "main" });
  if (pull.status !== 422) problems.push(refusal("open a pull request", pull));
  const deleted = await github(repo, token, "DELETE");
  if (!deleted.ok) problems.push(`${refusal("delete a repo", deleted)}\nDelete the temporary one by hand: https://github.com/${org}/${name}/settings`);
  return problems.join("\n");
}
