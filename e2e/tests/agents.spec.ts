import { expect, test } from "../support/fixtures.ts";
import { bot, deliver, issueComment, issueOpened, stranger } from "../support/github-payloads.ts";
import { ANTHROPIC_KEY, type Service, startService, WEBHOOK_SECRET } from "../support/service.ts";
import type { Page } from "@playwright/test";

const send = (service: Service, event: { event: string; payload: object }) =>
  deliver(service.webhookUrl, WEBHOOK_SECRET, event);

const thread = (page: Page, number: number) => page.locator(`[data-thread="acme/app#${number}"]`);

async function threads(page: Page, service: Service) {
  await page.goto(`${service.url}/threads`);
}

async function waitForTask(page: Page, service: Service, number: number, count = 1) {
  await expect(async () => {
    await threads(page, service);
    await expect(thread(page, number).locator('[data-task][data-state="done"]')).toHaveCount(count, { timeout: 500 });
  }).toPass({ timeout: 15_000 });
}

test("mentioning the bot gets a reply and the task shows on the dashboard", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add dark mode", "@chaudiere-bot can you take this?"));
  await waitForTask(page, service, 1);

  const issue = thread(page, 1);
  await expect(issue.locator("[data-task]")).toContainText("interviewer done");
  await expect(issue).toContainText("chaudiere-bot[bot]");
  await expect(issue).toContainText("Fake agent on claude-sonnet-5-5, turn 1 of this session.");
});

test("an issue without a mention gets no reply", async ({ page, service }) => {
  await send(service, issueOpened(2, "Quiet", "Nobody is called here"));
  await send(service, issueComment(2, "Quiet", 20, "Still no `@chaudiere-bot` call"));
  await threads(page, service);
  await expect(thread(page, 2)).toContainText("Still no");
  await expect(thread(page, 2).locator("[data-task]")).toHaveCount(0);
});

test("the bot's own reply does not start another run", async ({ page, service }) => {
  await send(service, issueOpened(3, "Loop", "@chaudiere-bot hello"));
  await waitForTask(page, service, 3);
  await send(service, issueComment(3, "Loop", 30, "Echoing @chaudiere-bot hello", { author: bot }));
  await threads(page, service);
  await expect(thread(page, 3).locator('[data-comment="github:30"]')).toBeVisible();
  await expect(thread(page, 3).locator("[data-task]")).toHaveCount(1);
});

test("the agent's environment holds no service secrets", async ({ page, service }) => {
  await send(service, issueOpened(4, "Secrets", "@chaudiere-bot what can you see?"));
  await waitForTask(page, service, 4);
  const reply = await thread(page, 4).locator("[data-comment]").last().innerText();
  const addedByMacOs = (name: string) => name.startsWith("__CF_");
  const names = (reply.match(/Environment: (.*)\./)?.[1].split(", ") ?? []).filter((name) => !addedByMacOs(name));
  expect(names.sort()).toEqual(["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "GH_TOKEN", "HOME", "PATH"]);
  const agentKey = service.upstream[0]["x-fake-agent-token"];
  expect(agentKey).toBeTruthy();
  expect(agentKey).not.toBe(ANTHROPIC_KEY);
  expect(service.upstream[0]["x-api-key"]).toBe(ANTHROPIC_KEY);
});

test("a mention from someone without write access gets no reply", async ({ page, service }) => {
  await send(service, issueOpened(5, "Drive-by", "@chaudiere-bot do my homework", stranger));
  await threads(page, service);
  await expect(thread(page, 5)).toContainText("Drive-by");
  await expect(thread(page, 5).locator("[data-task]")).toHaveCount(0);
});

test("the proxy refuses a task's token once the task has ended", async ({ page, service }) => {
  await send(service, issueOpened(6, "Token", "@chaudiere-bot hi"));
  await waitForTask(page, service, 6);
  const token = String(service.upstream[0]["x-fake-agent-token"]);
  const response = await fetch(`${service.proxyUrl}/v1/messages`, {
    method: "POST",
    headers: { "x-api-key": token, "content-type": "application/json" },
    body: "{}",
  });
  expect(response.status).toBe(401);
  expect(service.upstream).toHaveLength(1);
});

test("a second mention resumes the agent's session", async ({ page, service }) => {
  await send(service, issueOpened(7, "Follow-up", "@chaudiere-bot first"));
  await waitForTask(page, service, 7);
  await send(service, issueComment(7, "Follow-up", 70, "@chaudiere-bot second"));
  await waitForTask(page, service, 7, 2);
  await expect(thread(page, 7)).toContainText("turn 2 of this session");
});

test("with a subscription token the proxy signs requests with it instead of the API key", async ({ page }) => {
  const service = await startService({ env: { CLAUDE_CODE_OAUTH_TOKEN: "e2e-subscription-token" } });
  try {
    await send(service, issueOpened(8, "Subscription", "@chaudiere-bot hi"));
    await waitForTask(page, service, 8);
    const [request] = service.upstream;
    expect(request.authorization).toBe("Bearer e2e-subscription-token");
    expect(request["x-api-key"]).toBeUndefined();
    expect(request["anthropic-beta"]).toContain("oauth-2025-04-20");
  } finally {
    await service.stop();
  }
});
