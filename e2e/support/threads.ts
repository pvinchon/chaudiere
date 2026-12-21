import { expect, type Page } from "@playwright/test";
import { deliver } from "./github-payloads.ts";
import { type Service, WEBHOOK_SECRET } from "./service.ts";

export const send = (service: Service, event: { event: string; payload: object }) =>
  deliver(service.webhookUrl, WEBHOOK_SECRET, event);

export const script = (steps: object) => `\n\n\`\`\`fake-agent\n${JSON.stringify(steps)}\n\`\`\``;

export const issue = (page: Page, number: number) => page.locator(`[data-issue="acme/app#${number}"]`);

export const thread = (page: Page, number: number) => issue(page, number).locator("[data-thread]");

export const botComments = (page: Page, number: number) =>
  issue(page, number).locator('[data-comment][data-status="false"]', { hasText: "chaudiere-bot[bot]" });

export const statusComments = (page: Page, number: number) => issue(page, number).locator('[data-status="true"]');

export type Listing = "issues" | "pulls";

export async function issues(page: Page, service: Service, listing: Listing = "issues") {
  await page.goto(`${service.url}/${listing}?status=all`);
}

export async function waitForState(
  page: Page,
  service: Service,
  number: number,
  state: string,
  stage?: string,
  listing: Listing = "issues",
) {
  await expect(async () => {
    await issues(page, service, listing);
    await expect(thread(page, number)).toHaveAttribute("data-state", state, { timeout: 500 });
    if (stage) await expect(thread(page, number)).toHaveAttribute("data-stage", stage, { timeout: 500 });
  }).toPass({ timeout: 60_000 });
}

export async function eventually(page: Page, service: Service, check: () => Promise<void>, listing: Listing = "issues") {
  await expect(async () => {
    await issues(page, service, listing);
    await check();
  }).toPass({ timeout: 30_000 });
}

export const summaries = (page: Page, number: number) =>
  issue(page, number)
    .locator("[data-summary]")
    .evaluateAll((steps) => steps.map((step) => step.getAttribute("data-summary")).filter((summary) => summary));

export async function applyFilter(page: Page, filter: { status?: string; repo?: string }) {
  await page.locator("[data-filters-open]").click();
  await page.locator('[data-filters] select[name="status"]').selectOption(filter.status ?? "all");
  await page.locator('[data-filters] select[name="repo"]').selectOption(filter.repo ?? "");
  await page.locator("[data-filters]").getByRole("button", { name: "Apply" }).click();
}
