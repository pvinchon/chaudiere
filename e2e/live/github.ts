const API = "https://api.github.com";

export type Repo = { name: string; html_url: string; created_at: string };

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run live tests through make live`);
  return value;
};

async function call(method: string, path: string, body?: unknown) {
  const response = await fetch(`${API}${path}`, {
    method,
    headers: {
      authorization: `Bearer ${env("TEST_ORG_TOKEN")}`,
      accept: "application/vnd.github+json",
      "x-github-api-version": "2022-11-28",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok && response.status !== 404) {
    throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
  }
  return response;
}

const org = () => env("TEST_ORG");

export async function createRepo(name: string, { description = "", isPrivate = false } = {}): Promise<Repo> {
  const response = await call("POST", `/orgs/${org()}/repos`, { name, description, auto_init: true, private: isPrivate });
  return response.json();
}

export async function testUser(): Promise<string> {
  return (await (await call("GET", "/user")).json()).login;
}

export async function deleteRepo(name: string) {
  await call("DELETE", `/repos/${org()}/${name}`);
}

export async function repoExists(name: string) {
  return (await call("GET", `/repos/${org()}/${name}`)).status === 200;
}

export async function listRepos(): Promise<Repo[]> {
  const repos: Repo[] = [];
  for (let page = 1; ; page++) {
    const batch: Repo[] = await (await call("GET", `/orgs/${org()}/repos?type=all&per_page=100&page=${page}`)).json();
    repos.push(...batch);
    if (batch.length < 100) return repos;
  }
}

export async function openIssue(repo: string, title: string, body = ""): Promise<{ number: number; html_url: string }> {
  return (await call("POST", `/repos/${org()}/${repo}/issues`, { title, body })).json();
}

export async function closeIssue(repo: string, number: number) {
  await call("PATCH", `/repos/${org()}/${repo}/issues/${number}`, { state: "closed" });
}

export async function commentOn(repo: string, number: number, body: string): Promise<{ id: number }> {
  return (await call("POST", `/repos/${org()}/${repo}/issues/${number}/comments`, { body })).json();
}

export async function deleteComment(repo: string, id: number) {
  await call("DELETE", `/repos/${org()}/${repo}/issues/comments/${id}`);
}

export async function comments(repo: string, number: number): Promise<{ id: number; body: string; user: { login: string } }[]> {
  return (await call("GET", `/repos/${org()}/${repo}/issues/${number}/comments`)).json();
}

export async function pulls(repo: string): Promise<{ number: number; head: { ref: string }; html_url: string; body: string | null; draft: boolean; merged_at: string | null }[]> {
  return (await call("GET", `/repos/${org()}/${repo}/pulls?state=all`)).json();
}

export async function pullBody(repo: string, number: number): Promise<string> {
  return (await (await call("GET", `/repos/${org()}/${repo}/pulls/${number}`)).json()).body ?? "";
}

export async function events(repo: string, number: number): Promise<string[]> {
  const listed: { event: string }[] = await (await call("GET", `/repos/${org()}/${repo}/issues/${number}/events`)).json();
  return listed.map((event) => event.event);
}

export async function pullCommits(repo: string, number: number): Promise<{ sha: string; commit: { message: string } }[]> {
  return (await call("GET", `/repos/${org()}/${repo}/pulls/${number}/commits`)).json();
}

export async function checkConclusions(repo: string, ref: string): Promise<(string | null)[]> {
  const { check_runs } = await (await call("GET", `/repos/${org()}/${repo}/commits/${ref}/check-runs`)).json();
  return check_runs.map((run: { conclusion: string | null }) => run.conclusion);
}

const botLogin = () => `${env("GITHUB_APP_SLUG")}[bot]`;
const statusStart = () => `**${env("GITHUB_APP_SLUG").replace(/-bot$/, "")}: `;

export async function botReplies(repo: string, number: number) {
  return (await comments(repo, number)).filter((c) => c.user.login === botLogin() && !c.body.startsWith(statusStart()));
}

export async function statuses(repo: string, number: number) {
  return (await comments(repo, number)).filter((c) => c.user.login === botLogin() && c.body.startsWith(statusStart()));
}

export async function reactions(repo: string, number: number): Promise<{ content: string; user: { login: string } }[]> {
  return (await call("GET", `/repos/${org()}/${repo}/issues/${number}/reactions`)).json();
}

export async function labels(repo: string, number: number): Promise<string[]> {
  const found: { name: string }[] = await (await call("GET", `/repos/${org()}/${repo}/issues/${number}/labels`)).json();
  return found.map((label) => label.name);
}

export async function addLabel(repo: string, number: number, name: string) {
  await call("POST", `/repos/${org()}/${repo}/issues/${number}/labels`, { labels: [name] });
}

export async function mergePull(repo: string, number: number) {
  const response = await call("PUT", `/repos/${org()}/${repo}/pulls/${number}/merge`, { merge_method: "squash" });
  if (!response.ok) throw new Error(`merging failed: ${response.status} ${await response.text()}`);
}

export async function issueState(repo: string, number: number): Promise<string> {
  return (await (await call("GET", `/repos/${org()}/${repo}/issues/${number}`)).json()).state;
}

export async function branchWithFile(repo: string, branch: string, path: string, content: string) {
  const main = await (await call("GET", `/repos/${org()}/${repo}/git/ref/heads/main`)).json();
  await call("POST", `/repos/${org()}/${repo}/git/refs`, { ref: `refs/heads/${branch}`, sha: main.object.sha });
  const put = await call("PUT", `/repos/${org()}/${repo}/contents/${path}`, {
    message: "Human work",
    content: Buffer.from(content).toString("base64"),
    branch,
  });
  return (await put.json()).commit.sha as string;
}

export async function openPull(repo: string, head: string, title: string, body = ""): Promise<{ number: number; html_url: string }> {
  return (await call("POST", `/repos/${org()}/${repo}/pulls`, { head, base: "main", title, body })).json();
}

export async function fileOn(repo: string, branch: string, path: string): Promise<string> {
  const file = await (await call("GET", `/repos/${org()}/${repo}/contents/${path}?ref=${branch}`)).json();
  return Buffer.from(file.content, "base64").toString();
}

export async function putOnBranch(repo: string, branch: string, path: string, content: string, message: string) {
  const current = await call("GET", `/repos/${org()}/${repo}/contents/${path}?ref=${branch}`);
  const existing = current.ok ? (await current.json()).sha : undefined;
  const put = await call("PUT", `/repos/${org()}/${repo}/contents/${path}`, {
    message,
    content: Buffer.from(content).toString("base64"),
    branch,
    sha: existing,
  });
  if (!put.ok) throw new Error(`committing ${path} failed: ${put.status} ${await put.text()}`);
}
