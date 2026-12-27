import type { Page } from "@playwright/test";
import { expect, test } from "../support/fixtures.ts";
import { commits, healthyRepo, seedRepo } from "../support/fake-host.ts";
import { deliver, issueOpened } from "../support/github-payloads.ts";
import { type Service, startService, WEBHOOK_SECRET } from "../support/service.ts";
import { botComments, eventually, issue, issues, script, send, thread, waitForState } from "../support/threads.ts";

async function workers(page: Page, service: Service) {
  await page.goto(`${service.url}/workers`);
}

const instance = (lease: number) => ({ TIMING_WORK_POLL_MS: "200", TIMING_WORK_LEASE_SECONDS: String(lease) });

async function busyFirst(page: Page, lease: number) {
  const first = await startService({ env: instance(lease) });
  await seedRepo(first, healthyRepo);
  const slow = script({ slow: { implementer: { port: first.port, ms: 30_000 } } });
  await send(first, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
  await waitForState(page, first, 1, "running", "implementer");
  const second = await startService({ join: first, env: instance(lease) });
  return { first, second };
}

async function ownerOf(page: Page, service: Service, issue: string) {
  await workers(page, service);
  return page.locator("[data-instance]", { has: page.locator(`[data-worker][data-issue="${issue}"]`) });
}

test.describe("with one worker", () => {
  test("a second issue waits in the queue until the first finishes", async ({ page }) => {
    const service = await startService({ env: { WORKERS: "1", TIMING_WORK_POLL_MS: "200" } });
    try {
      await seedRepo(service, healthyRepo);
      await send(service, issueOpened(1, "First", `@chaudiere-bot first${script({ delay: 1000 })}`));
      await waitForState(page, service, 1, "running");
      await send(service, issueOpened(2, "Second", "@chaudiere-bot second"));

      await workers(page, service);
      await expect(page.locator("[data-worker]")).toHaveAttribute("data-issue", "acme/app#1");
      await expect(page.locator("[data-queued]")).toHaveAttribute("data-issue", "acme/app#2");
      await waitForState(page, service, 2, "queued");

      await waitForState(page, service, 1, "waiting_on_user", "merge");
      await waitForState(page, service, 2, "waiting_on_user", "merge");
      await workers(page, service);
      await expect(page.locator("[data-idle]")).toHaveCount(1);
    } finally {
      await service.stop();
    }
  });
});

test("the same webhook delivered to two instances creates one thread", async ({ page }) => {
  const first = await startService({ env: instance(600) });
  const second = await startService({ join: first, env: instance(600) });
  try {
    await seedRepo(first, healthyRepo);
    const delivery = issueOpened(1, "Once", "@chaudiere-bot once");
    const id = crypto.randomUUID();
    const answers = await Promise.all([
      deliver(first.webhookUrl, WEBHOOK_SECRET, delivery, id),
      deliver(second.webhookUrl, WEBHOOK_SECRET, delivery, id),
    ]);
    expect(answers.map((answer) => answer.text).sort()).toEqual(["duplicate", "stored"]);
    await waitForState(page, first, 1, "waiting_on_user", "merge");
    await issues(page, second);
    await expect(thread(page, 1)).toHaveCount(1);
    await expect(botComments(page, 1).filter({ hasText: "Clear enough, starting." })).toHaveCount(1);
    await workers(page, first);
    await expect(page.locator("[data-instance]")).toHaveCount(2);
  } finally {
    await second.stop();
    await first.stop();
  }
});

test("a killed instance's thread is resumed by another once its lease expires, on a fresh disk", async ({ page }) => {
  const { first, second } = await busyFirst(page, 5);
  try {
    const owner = await ownerOf(page, second, "acme/app#1");
    await expect(owner).toHaveCount(1);
    const killed = await owner.getAttribute("data-instance");

    await first.kill("SIGKILL");
    await waitForState(page, second, 1, "waiting_on_user", "merge");
    expect(commits(first, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
    await expect(async () => {
      await workers(page, second);
      await expect(page.locator("[data-instance]")).toHaveCount(1, { timeout: 500 });
    }).toPass({ timeout: 30_000 });
    expect(await page.locator("[data-instance]").getAttribute("data-instance")).not.toBe(killed);
  } finally {
    await second.stop();
    await first.stop();
  }
});

test("an instance shut down cleanly hands its thread over straight away", async ({ page }) => {
  const { first, second } = await busyFirst(page, 600);
  try {
    await expect(await ownerOf(page, second, "acme/app#1")).toHaveCount(1);
    const started = Date.now();
    await first.kill("SIGTERM");
    await waitForState(page, second, 1, "waiting_on_user", "merge");
    expect(Date.now() - started).toBeLessThan(15_000);
    await workers(page, second);
    await expect(page.locator("[data-instance]")).toHaveCount(1);
  } finally {
    await second.stop();
    await first.stop();
  }
});

for (const [ending, extra] of [
  ["crashes", { crash: { tester: [1] } }],
  ["finishes", {}],
] as const) {
  test(`a thread paused from another instance stays paused when its agent ${ending} before its own instance notices`, async ({ page }) => {
    const first = await startService({ env: { TIMING_WORK_POLL_MS: "60000" } });
    const second = await startService({ join: first });
    try {
      await seedRepo(first, healthyRepo);
      const slow = script({ slow: { tester: { port: first.port, ms: 6_000 } }, ...extra });
      await send(first, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
      await waitForState(page, second, 1, "running", "tester");
      await thread(page, 1).getByRole("button", { name: "pause" }).click();
      await waitForState(page, second, 1, "paused", "tester");

      const run = issue(page, 1).locator('[data-step="tester"]');
      await eventually(page, second, () => expect(run).not.toHaveAttribute("title", "running", { timeout: 500 }));
      await page.waitForTimeout(2_000);
      await waitForState(page, second, 1, "paused", "tester");
      await expect(run).toHaveAttribute("title", /the thread was stopped/);
      await expect(botComments(page, 1).last()).toContainText("Paused.");
    } finally {
      await second.stop();
      await first.stop();
    }
  });
}
