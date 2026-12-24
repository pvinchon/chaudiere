import type { Page } from "@playwright/test";
import {
  deleteComment,
  failHistory,
  pastComment,
  pastIssue,
  pulls,
  reactions,
} from "../support/fake-host.ts";
import { expect, test } from "../support/fixtures.ts";
import { issueComment, issueOpened, reposAdded } from "../support/github-payloads.ts";
import { type Service, startService } from "../support/service.ts";
import { eventually, issue, issues, script, send, thread, waitForState } from "../support/threads.ts";

const LONG_AGO = new Date("2020-01-02T03:04:05Z");

const repo = (page: Page) => page.locator('[data-repo="acme/app"]');

async function waitForSync(page: Page, service: Service, state: string) {
  await expect(async () => {
    await page.goto(`${service.url}/settings`);
    await expect(repo(page)).toHaveAttribute("data-sync", state, { timeout: 500 });
  }).toPass({ timeout: 30_000 });
}

const comment = (page: Page, number: number, id: number) => issue(page, number).locator(`[data-comment="github:${id}"]`);

test("a repo the bot is added to gets its whole history, and old mentions start nothing", async ({ page, service }) => {
  await pastIssue(service, 1, { title: "Old request", body: "@chaudiere-bot do it", at: LONG_AGO });
  await pastComment(service, 1, 10, "@chaudiere-bot still waiting", LONG_AGO);
  await pastIssue(service, 2, { title: "Long finished", open: false, at: LONG_AGO });
  await send(service, reposAdded());
  await waitForSync(page, service, "synced");

  await issues(page, service);
  await expect(comment(page, 1, 10)).toContainText("still waiting");
  await expect(issue(page, 2)).toContainText("Long finished");
  await expect(page.locator("[data-thread]")).toHaveCount(0);

  await page.goto(`${service.url}/issues`);
  await expect(issue(page, 1)).toHaveCount(1);
  await expect(issue(page, 2)).toHaveCount(0);
});

test("no agent runs on a repo until its first sync is done", async ({ page, service }) => {
  await failHistory(service, true);
  await send(service, issueOpened(1, "Feature", "@chaudiere-bot add it"));
  await waitForSync(page, service, "failed");
  await expect(repo(page).locator('[data-pill="failed"]')).toBeVisible();
  await expect(repo(page)).toContainText("the fake code host is down");
  await waitForState(page, service, 1, "queued", "interviewer");
  await expect(issue(page, 1).locator("[data-step]")).toHaveCount(0);

  await failHistory(service, false);
  await page.goto(`${service.url}/settings`);
  await page.getByRole("button", { name: "Sync acme/app" }).click();
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await waitForSync(page, service, "synced");
});

test("a starting service acts on the mention, the answer and the merge it missed, once", async ({ page, service }) => {
  const asks = script({
    interviewer: [
      { action: "ask", comment: "Which colour?" },
      { action: "start", comment: "Blue it is." },
    ],
  });
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await send(service, issueOpened(2, "Feature", "@chaudiere-bot add it"));
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await pastComment(service, 1, 10, "Blue");
  await pastIssue(service, pull.number, { title: pull.title, open: false, pull: true, merged: true, author: "chaudiere-bot[bot]" });
  await pastIssue(service, 3, { title: "Missed", body: "@chaudiere-bot add this too" });
  await pastIssue(service, 4, { title: "Missed and closed", body: "@chaudiere-bot never mind", open: false });
  await service.kill("SIGTERM");

  const restarted = await startService({ join: service });
  try {
    await waitForState(page, restarted, 1, "waiting_on_user", "merge");
    await waitForState(page, restarted, 2, "done");
    await waitForState(page, restarted, 3, "waiting_on_user", "merge");
    await expect(thread(page, 4)).toHaveCount(0);
    expect((await reactions(restarted)).sort()).toEqual(["acme/app#3", "github:10"]);

    const late = await send(restarted, issueComment(1, "Theme", 10, "Blue"));
    expect(late.text).toBe("stored");
    await issues(page, restarted);
    await expect(thread(page, 1)).toHaveAttribute("data-state", "waiting_on_user");
    await expect(issue(page, 1).locator('[data-step="interviewer"]')).toHaveCount(2);
  } finally {
    await restarted.stop();
  }
});

test("syncing a repo by hand finds what was missed and drops comments deleted on the code host", async ({ page, service }) => {
  await send(service, issueOpened(1, "Discussion", "What about a theme?"));
  await send(service, issueComment(1, "Discussion", 10, "Delete me"));
  await send(service, issueComment(1, "Discussion", 11, "Keep me"));
  await waitForSync(page, service, "synced");
  await deleteComment(service, 10);
  await pastIssue(service, 2, { title: "Missed", body: "@chaudiere-bot add it", at: LONG_AGO });

  await page.goto(`${service.url}/settings`);
  await page.getByRole("button", { name: "Sync acme/app" }).click();
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  await eventually(page, service, async () => {
    await expect(comment(page, 1, 10)).toHaveCount(0, { timeout: 500 });
    await expect(comment(page, 1, 11)).toHaveCount(1, { timeout: 500 });
  });
});
