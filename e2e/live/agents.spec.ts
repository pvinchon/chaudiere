import { expect, test } from "@playwright/test";
import { addLabel, botReplies, createRepo, deleteRepo, labels, openIssue, reactions, statuses } from "./github.ts";
import { repoName } from "./run.ts";
import { backlog } from "./seed.ts";
import { liveService } from "./tunnel.ts";

const org = process.env.TEST_ORG;
const bot = process.env.GITHUB_APP_SLUG;

test("mentioning the bot on GitHub gets the interviewer's reply from Claude, on the subscription, and one state label that is put back when changed by hand", async ({ page }) => {
  test.setTimeout(8 * 60_000);
  const repo = repoName("agent");
  await createRepo(repo);
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(repo, backlog.greetingPage.title, `@${bot} ${backlog.greetingPage.body}`);
    await expect(async () => {
      expect((await botReplies(repo, issue.number)).length).toBeGreaterThanOrEqual(1);
    }).toPass({ timeout: 5 * 60_000, intervals: [5_000] });
    expect(await reactions(repo, issue.number)).toContainEqual(
      expect.objectContaining({ content: "eyes", user: expect.objectContaining({ login: `${bot}[bot]` }) }),
    );
    const prefix = `${bot?.replace(/-bot$/, "")}: `;
    const state = async () => (await labels(repo, issue.number)).filter((name) => name.startsWith(prefix));
    await expect.poll(state, { timeout: 60_000, intervals: [3_000] }).toHaveLength(1);
    const [settledLabel] = await state();
    await addLabel(repo, issue.number, `${prefix}done`);
    await expect.poll(state, { timeout: 60_000, intervals: [3_000] }).toEqual([settledLabel]);
    const [reply] = await botReplies(repo, issue.number);
    expect(reply.body.length).toBeGreaterThan(20);
    await expect
      .poll(async () => (await statuses(repo, issue.number)).length, { timeout: 60_000, intervals: [3_000] })
      .toBe(1);
    await page.goto(`${service.url}/issues?status=all`);
    const thread = page.locator(`[data-issue="${org}/${repo}#${issue.number}"]`).locator("[data-thread]");
    expect(await thread.getAttribute("data-state"), `${await thread.getAttribute("title")}`).not.toBe("crashed");
    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
