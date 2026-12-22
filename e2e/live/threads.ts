import { expect, type Page } from "@playwright/test";

export async function settled(page: Page, url: string, issue: string, accept: (state: string, stage: string) => boolean, timeout = 5 * 60_000, listing: "issues" | "pulls" = "issues") {
  const thread = page.locator(`[data-issue="${issue}"]`).locator("[data-thread]");
  await expect(async () => {
    await page.goto(`${url}/${listing}?status=all`);
    const state = (await thread.getAttribute("data-state", { timeout: 1_000 })) ?? "";
    const stage = (await thread.getAttribute("data-stage", { timeout: 1_000 })) ?? "";
    expect(state === "crashed" || state === "blocked" || accept(state, stage)).toBe(true);
  }).toPass({ timeout, intervals: [5_000] });
  const state = await thread.getAttribute("data-state");
  expect(["crashed", "blocked"], `the thread stopped: ${await thread.getAttribute("title")}`).not.toContain(state);
  return thread;
}
