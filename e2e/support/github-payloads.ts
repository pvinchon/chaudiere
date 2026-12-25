import { createHmac, randomUUID } from "node:crypto";

const repository = { name: "app", owner: { login: "acme" } };

export type Author = { login: string; association: string };

export const owner: Author = { login: "ann", association: "OWNER" };
export const stranger: Author = { login: "eve", association: "NONE" };
export const bot: Author = { login: "chaudiere-bot[bot]", association: "NONE" };

const issue = (number: number, title: string, extra: object = {}, author: Author = owner, body = "") => ({
  number,
  title,
  body,
  state: "open",
  user: { login: author.login },
  author_association: author.association,
  html_url: `https://github.com/acme/app/issues/${number}`,
  ...extra,
});

export const issueOpened = (number: number, title: string, body = "", author: Author = owner) => ({
  event: "issues",
  payload: { action: "opened", issue: issue(number, title, {}, author, body), repository },
});

export const pullRequestOpened = (number: number, title: string) => ({
  event: "pull_request",
  payload: { action: "opened", pull_request: issue(number, title), repository },
});

export const issueComment = (
  number: number,
  title: string,
  id: number,
  body: string,
  {
    onPullRequest = false,
    author = { login: "bob", association: "MEMBER" },
    issueBody = "",
    issueAuthor = owner,
    closed = false,
  }: { onPullRequest?: boolean; author?: Author; issueBody?: string; issueAuthor?: Author; closed?: boolean } = {},
) => ({
  event: "issue_comment",
  payload: {
    action: "created",
    issue: issue(
      number,
      title,
      { ...(onPullRequest ? { pull_request: {} } : {}), ...(closed ? { state: "closed" } : {}) },
      issueAuthor,
      issueBody,
    ),
    comment: {
      id,
      user: { login: author.login },
      author_association: author.association,
      body,
      html_url: `https://github.com/acme/app/issues/${number}#c${id}`,
    },
    repository,
  },
});

export const reviewComment = (number: number, title: string, id: number, body: string, author: Author = stranger) => ({
  event: "pull_request_review_comment",
  payload: {
    action: "created",
    pull_request: issue(number, title),
    comment: {
      id,
      user: { login: author.login },
      author_association: author.association,
      body,
      html_url: `https://github.com/acme/app/pull/${number}#r${id}`,
    },
    repository,
  },
});

export const commentDeleted = (number: number, title: string, id: number) => {
  const deleted = issueComment(number, title, id, "");
  return { ...deleted, payload: { ...deleted.payload, action: "deleted" } };
};

export const sign = (secret: string, body: string) =>
  `sha256=${createHmac("sha256", secret).update(body).digest("hex")}`;

export function pullRequestMerged(number: number, title: string, branch: string, action = "closed", merged = true) {
  return {
    event: "pull_request",
    payload: {
      action,
      pull_request: {
        number,
        title,
        body: "",
        state: "closed",
        merged,
        merged_at: merged ? new Date().toISOString() : null,
        head: { ref: branch },
        user: { login: bot.login },
        html_url: `https://github.com/acme/app/pull/${number}`,
        author_association: "NONE",
      },
      repository,
    },
  };
}

export const issueLabeled = (number: number, title: string, labels: string[]) => ({
  event: "issues",
  payload: {
    action: "labeled",
    issue: issue(number, title, { labels: labels.map((name) => ({ name })) }),
    repository,
  },
});

export const issueClosed = (number: number, title: string) => ({
  event: "issues",
  payload: { action: "closed", issue: issue(number, title, { state: "closed" }), repository },
});

export function checkSuite(branch: string, conclusion: "success" | "failure", sha = "") {
  return {
    event: "check_suite",
    payload: {
      action: "completed",
      check_suite: { head_branch: branch, head_sha: sha, conclusion },
      repository,
    },
  };
}

export async function deliver(
  url: string,
  secret: string,
  { event, payload }: { event: string; payload: object },
  delivery = randomUUID(),
) {
  const body = JSON.stringify(payload);
  const response = await fetch(url, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "x-github-event": event,
      "x-github-delivery": delivery,
      "x-hub-signature-256": sign(secret, body),
    },
    body,
  });
  return { status: response.status, text: await response.text(), delivery };
}

export const reposAdded = () => ({
  event: "installation_repositories",
  payload: { action: "added", repositories_added: [{ full_name: "acme/app" }] },
});
