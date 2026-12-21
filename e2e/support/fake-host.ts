import { execFileSync } from "node:child_process";
import { join } from "node:path";
import type { Service } from "./service.ts";

export async function seedRepo(service: Service, paths: string[], owner = "acme", name = "app") {
  const response = await fetch(`${service.url}/_fake/repos`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner, name, paths }),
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

export async function push(service: Service, branch: string, files: Record<string, string>) {
  const response = await fetch(`${service.url}/_fake/push`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ owner: "acme", name: "app", branch, files }),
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
