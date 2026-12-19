import { expect, test } from "@playwright/test";
import { comments, createRepo, deleteRepo, openIssue } from "./github.ts";
import { repoName } from "./run.ts";
import { liveService } from "./tunnel.ts";

test("mentioning the bot on GitHub gets a reply from Claude through the proxy, on the subscription", async ({ page }) => {
  test.setTimeout(8 * 60_000);
  const org = process.env.TEST_ORG;
  const bot = process.env.GITHUB_APP_SLUG;
  const repo = repoName("agent");
  await createRepo(repo);
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    ANTHROPIC_API_KEY: process.env.ANTHROPIC_API_KEY ?? "",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(repo, "Add a greeting page", `@${bot} we need a page that says hello. Thoughts?`);

    let reply = "";
    await expect(async () => {
      const replies = (await comments(repo, issue.number)).filter((c) => c.user.login === `${bot}[bot]`);
      expect(replies).toHaveLength(1);
      reply = replies[0].body;
    }).toPass({ timeout: 5 * 60_000, intervals: [5_000] });
    expect(reply.length).toBeGreaterThan(20);

    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);
    await page.goto(`${service.url}/threads`);
    const thread = page.locator(`[data-thread="${org}/${repo}#${issue.number}"]`);
    await expect(thread.locator("[data-task]")).toContainText("interviewer done");

    await page.waitForTimeout(15_000);
    const replies = (await comments(repo, issue.number)).filter((c) => c.user.login === `${bot}[bot]`);
    expect(replies).toHaveLength(1);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
