import { expect, test } from "@playwright/test";
import { startService } from "../support/service.ts";
import { pointWebhookAt } from "./app.ts";
import { commentOn, createRepo, deleteRepo, openIssue } from "./github.ts";
import { repoName } from "./run.ts";
import { openTunnel, takeLiveLock } from "./tunnel.ts";

test("an issue and its comment opened on GitHub appear on the dashboard", async ({ page }) => {
  test.setTimeout(5 * 60_000);
  const org = process.env.TEST_ORG;
  const repo = repoName("state");
  const release = await takeLiveLock();
  await createRepo(repo);
  const service = await startService({
    env: { CODE_HOST: "github", GITHUB_WEBHOOK_SECRET: process.env.GITHUB_WEBHOOK_SECRET ?? "" },
  });
  const tunnel = await openTunnel(Number(new URL(service.webhookUrl).port));
  try {
    await pointWebhookAt(`${tunnel.url}/webhooks/github`);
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
    tunnel.close();
    await service.stop();
    await deleteRepo(repo);
    release();
  }
});
