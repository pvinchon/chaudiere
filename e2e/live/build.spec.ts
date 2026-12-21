import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { putFiles } from "./app.ts";
import { botReplies, checkConclusions, commentOn, createRepo, deleteRepo, events, issueState, mergePull, openIssue, pullCommits, pulls, statuses } from "./github.ts";
import { repoName } from "./run.ts";
import { app, backlog } from "./seed.ts";
import { settled } from "./threads.ts";
import { liveService } from "./tunnel.ts";

test("Claude writes the tests and the change, reviewers approve each, the bot opens a PR with one status comment, steering on the PR adds commits to it, asked to merge it the bot leaves that to people, and once merged the issue closes", async ({ page }) => {
  test.setTimeout(25 * 60_000);
  const org = process.env.TEST_ORG;
  const bot = process.env.GITHUB_APP_SLUG;
  const repo = repoName("build");
  await createRepo(repo);
  await putFiles(repo, app);
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(
      repo,
      backlog.hello.title,
      `@${bot} ${backlog.hello.body} Please go ahead without questions.`,
    );
    const id = `${org}/${repo}#${issue.number}`;
    for (let answers = 0; answers < 3; answers++) {
      const thread = await settled(page, service.url, id, (state, stage) => state === "waiting_on_user", 20 * 60_000);
      if ((await thread.getAttribute("data-stage")) === "merge") break;
      await commentOn(repo, issue.number, "Yes, go ahead exactly as described.");
      await page.waitForTimeout(10_000);
    }
    const thread = await settled(page, service.url, id, (state, stage) => state === "waiting_on_user" && stage === "merge");
    await expect(thread.locator("[data-pull]")).toBeVisible();

    const [pull] = await pulls(repo);
    expect(pull.head.ref).toBe(`chaudiere/${issue.number}`);
    expect(pull.draft).toBe(false);
    expect(await events(repo, pull.number)).toContain("ready_for_review");
    expect(pull.body?.startsWith(`<!-- chaudiere:description -->\nPart of #${issue.number}.\n\n`)).toBe(true);
    expect(pull.body?.endsWith("<!-- /chaudiere:description -->")).toBe(true);
    expect(pull.body).toContain("## What and why");
    expect(pull.body).toContain("## Left out");
    const messages = (await pullCommits(repo, pull.number)).map((c) => c.commit.message);
    expect(messages[0]).toBe(`Add tests for #${issue.number}`);
    expect(messages.at(-1)).toBe(`Implement #${issue.number}`);
    const summaries = await page
      .locator(`[data-issue="${id}"] [data-summary]`)
      .evaluateAll((steps) => steps.map((step) => step.getAttribute("data-summary") ?? ""));
    expect(summaries.some((summary) => summary.startsWith("**Tests**"))).toBe(true);
    expect(summaries.some((summary) => summary.startsWith("**Test review**: approved"))).toBe(true);
    expect(summaries.some((summary) => summary.startsWith("**Implementation**"))).toBe(true);
    expect(summaries.at(-1)).toBe(`**Description**: written on #${pull.number}.`);
    await page.locator(`[data-issue="${id}"] [data-timeline]`).click();
    await expect(page.locator('[data-event="tool"]').first()).toBeAttached();
    const timeline = await page.content();
    expect(timeline).not.toMatch(new RegExp(["gh", "s_[A-Za-z0-9]{20,}"].join("")));
    expect(timeline).not.toContain(process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "no subscription token");
    await expect(async () => {
      const [onPull, ...more] = await statuses(repo, pull.number);
      expect(more).toEqual([]);
      expect(onPull.body).toContain(`Latest: **Description**: written on #${pull.number}.`);
      expect(await botReplies(repo, pull.number)).toEqual([]);
      const onIssue = await statuses(repo, issue.number);
      expect(onIssue).toHaveLength(1);
      expect(onIssue[0].body).toContain(`Pull request: #${pull.number}`);
      expect(onIssue[0].body).toMatch(/Timeline: http:\/\/localhost:\d+\/threads\/\d+/);
    }).toPass({ timeout: 60_000, intervals: [3_000] });

    await page.goto(`${pull.html_url}/files`);

    const before = messages.length;
    await commentOn(
      repo,
      pull.number,
      `@${bot} Also make \`hello.sh\` print \`Hello, <name>!\` when it is given a name as its first argument, with a test for it. Go ahead without questions.`,
    );
    const deadline = Date.now() + 25 * 60_000;
    for (let answers = 0; Date.now() < deadline; ) {
      await page.waitForTimeout(15_000);
      const steered = await settled(page, service.url, id, (state) => state === "waiting_on_user", 20 * 60_000);
      if ((await steered.getAttribute("data-stage")) === "merge") {
        if ((await pullCommits(repo, pull.number)).length > before) break;
        continue;
      }
      expect(answers++, "the interviewer kept asking").toBeLessThan(3);
      await commentOn(repo, pull.number, "Yes, go ahead exactly as described.");
    }
    expect((await pullCommits(repo, pull.number)).length).toBeGreaterThan(before);
    expect(await pulls(repo)).toHaveLength(1);
    await page.goto(pull.html_url);

    await expect(async () => {
      const conclusions = await checkConclusions(repo, pull.head.ref);
      expect(conclusions.length).toBeGreaterThan(0);
      expect(conclusions.every((conclusion) => conclusion === "success")).toBe(true);
    }).toPass({ timeout: 10 * 60_000, intervals: [10_000] });
    await settled(page, service.url, id, (state, stage) => state === "waiting_on_user" && stage === "merge");
    const replies = (await botReplies(repo, pull.number)).length;
    await commentOn(repo, pull.number, `@${bot} looks good, please merge it`);
    await expect(async () => expect((await botReplies(repo, pull.number)).length).toBeGreaterThan(replies)).toPass({
      timeout: 5 * 60_000,
      intervals: [5_000],
    });
    await settled(page, service.url, id, (state, stage) => state === "waiting_on_user" && stage === "merge");
    expect((await pulls(repo))[0].merged_at).toBeNull();
    await mergePull(repo, pull.number);
    await settled(page, service.url, id, (state) => state === "done", 10 * 60_000);
    expect(await issueState(repo, issue.number)).toBe("closed");
    const configs = readdirSync(service.data, { recursive: true, encoding: "utf8" }).filter((path) => path.endsWith(join(".git", "config")));
    expect(configs.length).toBeGreaterThan(0);
    for (const config of configs) expect(readFileSync(join(service.data, config), "utf8")).not.toContain("x-access-token");
    await page.goto(issue.html_url);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
