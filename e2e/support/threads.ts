import { expect, type Page } from "@playwright/test";
import { deliver } from "./github-payloads.ts";
import { type Service, WEBHOOK_SECRET } from "./service.ts";

export const send = (service: Service, event: { event: string; payload: object }) =>
  deliver(service.webhookUrl, WEBHOOK_SECRET, event);

export const script = (steps: object) => `\n\n\`\`\`fake-agent\n${JSON.stringify(steps)}\n\`\`\``;

export const issue = (page: Page, number: number) => page.locator(`[data-issue="acme/app#${number}"]`);

export const thread = (page: Page, number: number) => issue(page, number).locator("[data-thread]");

export const botComments = (page: Page, number: number) =>
  issue(page, number).locator("[data-comment]", { hasText: "chaudiere-bot[bot]" });

export async function issues(page: Page, service: Service) {
  await page.goto(`${service.url}/issues`);
}

export async function waitForState(page: Page, service: Service, number: number, state: string, stage?: string) {
  await expect(async () => {
    await issues(page, service);
    await expect(thread(page, number)).toHaveAttribute("data-state", state, { timeout: 500 });
    if (stage) await expect(thread(page, number)).toHaveAttribute("data-stage", stage, { timeout: 500 });
  }).toPass({ timeout: 15_000 });
}
