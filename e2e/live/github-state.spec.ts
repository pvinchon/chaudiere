import { expect, test } from "@playwright/test";
import { commentOn, createRepo, deleteRepo, openIssue } from "./github.ts";
import { repoName } from "./run.ts";
import { liveService } from "./tunnel.ts";

test("an issue and its comment opened on GitHub appear on the dashboard", async ({ page }) => {
  test.setTimeout(5 * 60_000);
  const org = process.env.TEST_ORG;
  const repo = repoName("state");
  await createRepo(repo);
  const { service, stop } = await liveService();
  try {
    const issue = await openIssue(repo, "Webhooks reach the dashboard");
    const comment = await commentOn(repo, issue.number, "And so do comments");

    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);

    const thread = page.locator(`[data-thread="${org}/${repo}#${issue.number}"]`);
    await expect(async () => {
      await page.goto(`${service.url}/threads`);
      await expect(thread).toContainText("Webhooks reach the dashboard", { timeout: 1_000 });
      await expect(thread.locator(`[data-comment="github:${comment.id}"]`)).toContainText("And so do comments", {
        timeout: 1_000,
      });
    }).toPass({ timeout: 120_000 });
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
