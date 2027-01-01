import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { delivery as signed } from "./github-payloads.ts";
import { type Service, WEBHOOK_SECRET } from "./service.ts";

type Seed = { description?: string; private?: boolean };

export async function seedRepo(service: Service, paths: string[], owner = "acme", name = "app", seed: Seed = {}) {
  const response = await fetch(`${service.url}/_fake/repos`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner, name, paths, ...seed }),
  });
  if (!response.ok) throw new Error(`seeding failed: ${response.status} ${await response.text()}`);
}

export const healthyRepo = ["mise.toml", ".github/workflows/ci.yml", "README.md"];

export async function pulls(service: Service): Promise<{ number: number; head: string; base: string; title: string; body: string; draft: boolean }[]> {
  return (await fetch(`${service.url}/_fake/pulls`)).json();
}

export function commits(service: Service, range: string, owner = "acme", name = "app") {
  const remote = join(service.data, "fake-remotes", owner, `${name}.git`);
  return execFileSync("git", ["-C", remote, "log", "--format=%s", range], { encoding: "utf8" }).trim().split("\n");
}

export function files(service: Service, branch: string, owner = "acme", name = "app") {
  const remote = join(service.data, "fake-remotes", owner, `${name}.git`);
  return execFileSync("git", ["-C", remote, "ls-tree", "-r", "--name-only", branch], { encoding: "utf8" }).trim().split("\n");
}

export async function failCi(service: Service, branch: string, log: string, owner = "acme", name = "app") {
  const response = await fetch(`${service.url}/_fake/ci`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner, name, branch, log }),
  });
  if (!response.ok) throw new Error(`failing CI failed: ${response.status}`);
}

export async function merge(service: Service, number: number, owner = "acme", name = "app") {
  const response = await fetch(`${service.url}/_fake/merge`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner, name, number }),
  });
  if (!response.ok) throw new Error(`merging failed: ${response.status} ${await response.text()}`);
}

export async function closedIssues(service: Service): Promise<string[]> {
  return (await fetch(`${service.url}/_fake/closed`)).json();
}

export async function humanPull(service: Service, head: string, title: string, files: Record<string, string>) {
  const response = await fetch(`${service.url}/_fake/pulls`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner: "acme", name: "app", head, title, files }),
  });
  if (!response.ok) throw new Error(`seeding a pull request failed: ${response.status} ${await response.text()}`);
  return (await response.json()) as number;
}

export function sha(service: Service, revision: string, owner = "acme", name = "app") {
  const remote = join(service.data, "fake-remotes", owner, `${name}.git`);
  return execFileSync("git", ["-C", remote, "rev-parse", revision], { encoding: "utf8" }).trim();
}

export async function push(service: Service, branch: string, files: Record<string, string>, owner = "acme", name = "app") {
  const response = await fetch(`${service.url}/_fake/push`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner, name, branch, files }),
  });
  if (!response.ok) throw new Error(`pushing failed: ${response.status} ${await response.text()}`);
}

export function isAncestor(service: Service, older: string, newer: string, owner = "acme", name = "app") {
  const remote = join(service.data, "fake-remotes", owner, `${name}.git`);
  try {
    execFileSync("git", ["-C", remote, "merge-base", "--is-ancestor", older, newer], { stdio: "pipe" });
    return true;
  } catch {
    return false;
  }
}

export async function reactions(service: Service): Promise<string[]> {
  return (await fetch(`${service.url}/_fake/reactions`)).json();
}

export async function labels(service: Service, on: string): Promise<string[]> {
  const log: string[] = await (await fetch(`${service.url}/_fake/labels`)).json();
  const current = new Set<string>();
  for (const entry of log) {
    const [change, name] = [entry.slice(0, entry.indexOf(" ")), entry.slice(entry.indexOf(" ") + 1)];
    if (change === `+${on}`) current.add(name);
    if (change === `-${on}`) current.delete(name);
  }
  return [...current];
}

export async function labelLog(service: Service): Promise<string[]> {
  return (await fetch(`${service.url}/_fake/labels`)).json();
}

async function change(service: Service, route: string, body: object) {
  const response = await fetch(`${service.url}/_fake/${route}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${route} failed: ${response.status} ${await response.text()}`);
}

const acme = { owner: "acme", name: "app" };

type PastIssue = { title?: string; body?: string; open?: boolean; pull?: boolean; merged?: boolean; author?: string; at?: Date };

export function pastIssue(
  service: Service,
  number: number,
  { title = `Issue ${number}`, body = "", open = true, pull = false, merged = false, author = "ann", at = new Date() }: PastIssue = {},
) {
  const issue = {
    repo: acme,
    number,
    kind: pull ? "PullRequest" : "Issue",
    title,
    body,
    open,
    merged,
    author,
    author_can_write: author === "ann",
    url: `https://github.com/acme/app/issues/${number}`,
    labels: [],
    updated_at: at,
  };
  return change(service, "past", { ...acme, past: { Issue: { issue } } });
}

export function pastComment(service: Service, number: number, id: number, body: string, at = new Date()) {
  const comment = {
    id: `github:${id}`,
    author: "ann",
    author_can_write: true,
    body,
    url: `https://github.com/acme/app/issues/${number}#c${id}`,
    created_at: at,
  };
  return change(service, "past", { ...acme, past: { Comment: { number, comment } } });
}

export const deleteComment = (service: Service, id: number) => change(service, "delete", { comment: `github:${id}` });

export const failHistory = (service: Service, failing: boolean) => change(service, "fail-history", { failing });

export const setPrivate = (service: Service, isPrivate: boolean) => change(service, "visibility", { ...acme, private: isPrivate });

export const breakCall = (service: Service, call: "comment" | "open_pull" | "close" | "can_steer", { about = "", landed = false } = {}) =>
  change(service, "outage", { call, about, landed });

type Missed = { status?: number; delivery?: string };

export function missDelivery(service: Service, event: { event: string; payload: object }, { status = 502, delivery }: Missed = {}) {
  return change(service, "deliveries", { ...signed(WEBHOOK_SECRET, event, delivery), at: new Date(), status });
}

type Attempt = { delivery: string; status: number; redelivery: boolean };

export async function deliveries(service: Service): Promise<Attempt[]> {
  return (await fetch(`${service.url}/_fake/deliveries`)).json();
}

export function failPushes(service: Service, times: number, message: string) {
  const remote = join(service.data, "fake-remotes", "acme", "app.git");
  const hook = `#!/bin/sh\n[ -f left-${times} ] && exit 0\nn=1\nwhile [ -f left-$n ]; do n=$((n + 1)); done\ntouch left-$n\necho "${message}" >&2\nexit 1\n`;
  mkdirSync(join(remote, "hooks"), { recursive: true });
  writeFileSync(join(remote, "hooks", "pre-receive"), hook, { mode: 0o755 });
}
