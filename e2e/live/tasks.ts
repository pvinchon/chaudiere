import { expect, type Page } from "@playwright/test";

export async function settled(page: Page, url: string, thread: string, accept: (state: string, stage: string) => boolean, timeout = 5 * 60_000) {
  const task = page.locator(`[data-thread="${thread}"]`).locator("[data-task]");
  await expect(async () => {
    await page.goto(`${url}/threads`);
    const state = (await task.getAttribute("data-state", { timeout: 1_000 })) ?? "";
    const stage = (await task.getAttribute("data-stage", { timeout: 1_000 })) ?? "";
    expect(state === "crashed" || state === "blocked" || accept(state, stage)).toBe(true);
  }).toPass({ timeout, intervals: [5_000] });
  const state = await task.getAttribute("data-state");
  expect(["crashed", "blocked"], `the task stopped: ${await task.getAttribute("title")}`).not.toContain(state);
  return task;
}
