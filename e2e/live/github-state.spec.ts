import { expect, test } from "./fixtures.ts";
import { commentOn, createRepo, deleteComment, deleteRepo, openIssue } from "./github.ts";
import { repoName } from "./run.ts";
import { pointWebhookAt } from "./app.ts";
import { liveService, sharedTunnel } from "./tunnel.ts";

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

    const row = page.locator(`[data-issue="${org}/${repo}#${issue.number}"]`);
    await expect(async () => {
      await page.goto(`${service.url}/issues?status=all`);
      await expect(row).toContainText("Webhooks reach the dashboard", { timeout: 1_000 });
      await expect(row.locator(`[data-comment="github:${comment.id}"]`)).toContainText("And so do comments", {
        timeout: 1_000,
      });
    }).toPass({ timeout: 120_000 });
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});

test("history from before the bot, posts missed while it was down and deleted comments are all synced", async ({ page }) => {
  test.setTimeout(5 * 60_000);
  const full = `${process.env.TEST_ORG}/${repoName("history")}`;
  const repo = full.split("/")[1];
  await createRepo(repo);
  const issue = await openIssue(repo, "Older than the bot");
  const before = await commentOn(repo, issue.number, "Written before the bot came");
  const first = await liveService();
  try {
    const row = page.locator(`[data-issue="${full}#${issue.number}"]`);
    const shows = async (url: string, id: number, count: number) =>
      expect(async () => {
        await page.goto(`${url}/issues?status=all`);
        await expect(row.locator(`[data-comment="github:${id}"]`)).toHaveCount(count, { timeout: 1_000 });
      }).toPass({ timeout: 90_000 });
    await shows(first.service.url, before.id, 1);
    await first.service.kill("SIGTERM");

    const { url } = await sharedTunnel();
    await pointWebhookAt(`${url}/nowhere`);
    const missed = await commentOn(repo, issue.number, "Written while the bot was down");
    await deleteComment(repo, before.id);
    const second = await liveService({ DASHBOARD_URL: url, TIMING_REDELIVER_MS: "10000", TIMING_REDELIVER_REACH_SECONDS: "180" }, first.service);
    try {
      await shows(second.service.url, missed.id, 1);
      await expect(async () => {
        await page.goto(`${second.service.url}/settings`);
        await page.getByRole("button", { name: `Sync ${full}` }).click({ timeout: 1_000 });
      }).toPass({ timeout: 90_000 });
      await shows(second.service.url, before.id, 0);
      await shows(second.service.url, missed.id, 1);
    } finally {
      await second.stop();
    }
  } finally {
    await first.stop();
    await deleteRepo(repo);
  }
});
