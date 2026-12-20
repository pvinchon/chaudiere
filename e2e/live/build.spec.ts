import { expect, test } from "@playwright/test";
import { putFiles } from "./app.ts";
import { botReplies, commentOn, createRepo, deleteRepo, issueState, mergePull, openIssue, pullCommits, pulls, statuses } from "./github.ts";
import { repoName } from "./run.ts";
import { settled } from "./threads.ts";
import { liveService } from "./tunnel.ts";

const WORKFLOW = `name: CI
on: workflow_dispatch
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: "true"
`;

test("Claude writes the tests and the change, reviewers approve each, the bot opens a PR with one status comment, steering on the PR adds commits to it, and merging it closes the issue", async ({ page }) => {
  test.setTimeout(25 * 60_000);
  const org = process.env.TEST_ORG;
  const bot = process.env.GITHUB_APP_SLUG;
  const repo = repoName("build");
  await createRepo(repo);
  await putFiles(repo, { "mise.toml": "[tools]\n", ".github/workflows/ci.yml": WORKFLOW });
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(
      repo,
      "Add a hello script",
      `@${bot} Add an executable shell script \`hello.sh\` at the repo root that prints exactly \`Hello, Chaudiere!\`. Test it with a shell script under \`tests/\`. Nothing else is needed; please go ahead without questions.`,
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
    const messages = (await pullCommits(repo, pull.number)).map((c) => c.commit.message);
    expect(messages[0]).toBe(`Add tests for #${issue.number}`);
    expect(messages.at(-1)).toBe(`Implement #${issue.number}`);
    const summaries = await page
      .locator(`[data-issue="${id}"] [data-summary]`)
      .evaluateAll((steps) => steps.map((step) => step.getAttribute("data-summary") ?? ""));
    expect(summaries.some((summary) => summary.startsWith("**Tests**"))).toBe(true);
    expect(summaries.some((summary) => summary.startsWith("**Test review**: approved"))).toBe(true);
    expect(summaries.some((summary) => summary.startsWith("**Implementation**"))).toBe(true);
    await page.locator(`[data-issue="${id}"] [data-timeline]`).click();
    await expect(page.locator('[data-event="tool"]').first()).toBeAttached();
    const timeline = await page.content();
    expect(timeline).not.toMatch(/ghs_[A-Za-z0-9]{20,}/);
    expect(timeline).not.toContain(process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "no subscription token");
    await expect(async () => {
      const [onPull, ...more] = await statuses(repo, pull.number);
      expect(more).toEqual([]);
      expect(onPull.body).toContain("Latest: **Implementation review**: approved");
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

    await mergePull(repo, pull.number);
    await settled(page, service.url, id, (state) => state === "done");
    expect(await issueState(repo, issue.number)).toBe("closed");
    await page.goto(issue.html_url);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
