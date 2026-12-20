import type { Page } from "@playwright/test";
import { expect, test } from "../support/fixtures.ts";
import { commits, healthyRepo, seedRepo } from "../support/fake-host.ts";
import { deliver, issueOpened } from "../support/github-payloads.ts";
import { type Service, startService, WEBHOOK_SECRET } from "../support/service.ts";
import { botComments, script, send, task, threads, waitForState } from "../support/tasks.ts";

async function workers(page: Page, service: Service) {
  await page.goto(`${service.url}/workers`);
}

async function runningOn(page: Page, service: Service, number: number, stage?: string) {
  await expect(async () => {
    await threads(page, service);
    await expect(task(page, number)).toHaveAttribute("data-state", "running", { timeout: 500 });
    if (stage) await expect(task(page, number)).toHaveAttribute("data-stage", stage, { timeout: 500 });
  }).toPass({ timeout: 15_000 });
}

const instance = (lease: number) => ({ POLL_MS: "200", LEASE_SECONDS: String(lease) });

async function busyFirst(page: Page, lease: number) {
  const first = await startService({ env: instance(lease) });
  await seedRepo(first, healthyRepo);
  const slow = script({ slow: { implementer: { port: first.port, ms: 30_000 } } });
  await send(first, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
  await runningOn(page, first, 1, "implementer");
  const second = await startService({ join: first, env: instance(lease) });
  return { first, second };
}

async function ownerOf(page: Page, service: Service, thread: string) {
  await workers(page, service);
  return page.locator("[data-instance]", { has: page.locator(`[data-worker][data-thread="${thread}"]`) });
}

test.describe("with one worker", () => {
  test("a second issue waits in the queue until the first finishes", async ({ page }) => {
    const service = await startService({ env: { WORKERS: "1", POLL_MS: "200" } });
    try {
      await seedRepo(service, healthyRepo);
      await send(service, issueOpened(1, "First", `@chaudiere-bot first${script({ delay: 1000 })}`));
      await runningOn(page, service, 1);
      await send(service, issueOpened(2, "Second", "@chaudiere-bot second"));

      await workers(page, service);
      await expect(page.locator("[data-worker]")).toHaveAttribute("data-thread", "acme/app#1");
      await expect(page.locator("[data-queued]")).toHaveAttribute("data-thread", "acme/app#2");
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

test("the same webhook delivered to two instances creates one task", async ({ page }) => {
  const first = await startService({ env: instance(3) });
  const second = await startService({ join: first, env: instance(3) });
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
    await threads(page, second);
    await expect(task(page, 1)).toHaveCount(1);
    await expect(botComments(page, 1).filter({ hasText: "Clear enough, starting." })).toHaveCount(1);
    await workers(page, first);
    await expect(page.locator("[data-instance]")).toHaveCount(2);
  } finally {
    await second.stop();
    await first.stop();
  }
});

test("a killed instance's task is resumed by another once its lease expires, on a fresh disk", async ({ page }) => {
  const { first, second } = await busyFirst(page, 3);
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
    }).toPass({ timeout: 10_000 });
    expect(await page.locator("[data-instance]").getAttribute("data-instance")).not.toBe(killed);
  } finally {
    await second.stop();
    await first.stop();
  }
});

test("an instance shut down cleanly hands its task over straight away", async ({ page }) => {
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
