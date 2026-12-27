import type { Page } from "@playwright/test";
import { expect, test } from "../support/fixtures.ts";
import { healthyRepo, seedRepo } from "../support/fake-host.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { startService } from "../support/service.ts";
import { script, send, waitForState } from "../support/threads.ts";

const metric = async (page: Page, scope: string, name: string, attribute = "data-ms") =>
  Number(await page.locator(`[data-metrics="${scope}"] [data-metric="${name}"]`).getAttribute(attribute));

test("the metrics page splits time into agents working, waiting on a human, queued and retries", async ({ page }) => {
  const service = await startService({ env: { WORKERS: "1", TIMING_WORK_POLL_MS: "100" } });
  try {
    await seedRepo(service, healthyRepo);
    const first = script({
      delay: 600,
      interviewer: [
        { action: "ask", comment: "Which file? (1 question left)" },
        { action: "start", comment: "Starting." },
      ],
      implementation_reviewer: [{ approved: false, reasons: "Not yet." }, { approved: true, reasons: "Good." }],
    });
    const body = `@chaudiere-bot first${first}`;
    await send(service, issueOpened(1, "First", body));
    await send(service, issueOpened(2, "Second", `@chaudiere-bot second${script({ delay: 300 })}`));
    await waitForState(page, service, 1, "waiting_on_user", "interviewer");
    await page.waitForTimeout(1_500);
    await send(service, issueComment(1, "First", 100, "The feature file.", { issueBody: body }));
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    await waitForState(page, service, 2, "waiting_on_user", "merge");

    await page.goto(`${service.url}/metrics`);
    const one = "acme/app#1";
    const two = "acme/app#2";
    expect(await metric(page, one, "working:interviewer")).toBeGreaterThanOrEqual(600);
    expect(await metric(page, one, "working:implementer")).toBeGreaterThanOrEqual(600);
    expect(await metric(page, one, "retries", "data-count")).toBe(1);
    expect(await metric(page, one, "retries")).toBeGreaterThanOrEqual(300);
    expect(await metric(page, two, "retries", "data-count")).toBe(0);
    expect(await metric(page, two, "queued")).toBeGreaterThanOrEqual(500);

    const waiting = await metric(page, one, "waiting");
    expect(waiting).toBeGreaterThanOrEqual(1_400);
    await page.waitForTimeout(500);
    await page.reload();
    expect(await metric(page, one, "waiting")).toBeGreaterThan(waiting);

    const overall = await metric(page, "overall", "working:tester");
    expect(overall).toBe((await metric(page, one, "working:tester")) + (await metric(page, two, "working:tester")));
  } finally {
    await service.stop();
  }
});

test("clicking a step in the time-split legend hides it and rescales the bars", async ({ page, service }) => {
  await send(service, issueOpened(1, "First", "@chaudiere-bot first"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  await page.goto(`${service.url}/metrics`);
  const tester = page.locator('[data-metrics="acme/app#1"] [data-seg="tester"]');
  const toggle = page.locator('[data-toggle="tester"]');
  await expect(tester).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");

  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect(tester).toBeHidden();
  await expect(page.locator('[data-metrics="overall"] [data-seg="tester"]')).toBeHidden();

  await toggle.click();
  await expect(tester).toBeVisible();
});
