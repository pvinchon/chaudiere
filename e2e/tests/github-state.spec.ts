import { expect, test } from "../support/fixtures.ts";
import {
  commentDeleted,
  deliver,
  issueComment,
  issueOpened,
  pullRequestOpened,
  reviewComment,
  sign,
} from "../support/github-payloads.ts";
import { WEBHOOK_SECRET } from "../support/service.ts";

test("issues, pull requests and comments appear on the dashboard", async ({ page, service }) => {
  const send = (event: { event: string; payload: object }) => deliver(service.webhookUrl, WEBHOOK_SECRET, event);
  expect((await send(issueOpened(1, "Login is broken"))).status).toBe(200);
  expect((await send(issueComment(1, "Login is broken", 11, "Happens on Safari too"))).status).toBe(200);
  expect((await send(pullRequestOpened(2, "Fix the login form"))).status).toBe(200);
  expect((await send(issueComment(2, "Fix the login form", 21, "Ready for review", { onPullRequest: true }))).status).toBe(200);
  expect((await send(reviewComment(2, "Fix the login form", 22, "Rename this variable"))).status).toBe(200);

  await page.goto(service.url);
  await page.getByRole("link", { name: "Issues" }).click();

  const issue = page.locator('[data-issue="acme/app#1"]');
  await expect(issue).toContainText("Issue");
  await expect(issue).toContainText("Login is broken");
  await expect(issue.locator('[data-comment="github:11"]')).toContainText("Happens on Safari too");

  const pull = page.locator('[data-issue="acme/app#2"]');
  await expect(pull).toContainText("Pull request");
  await expect(pull.locator('[data-comment="github:21"]')).toContainText("Ready for review");
  await expect(pull.locator('[data-comment="github:review:22"]')).toContainText("Rename this variable");
});

test("the same delivery arriving twice is stored once", async ({ page, service }) => {
  const event = issueOpened(3, "Twice");
  const first = await deliver(service.webhookUrl, WEBHOOK_SECRET, event);
  const second = await deliver(service.webhookUrl, WEBHOOK_SECRET, event, first.delivery);
  expect(first.text).toBe("stored");
  expect(second.text).toBe("duplicate");

  await page.goto(`${service.url}/deliveries`);
  await expect(page.locator(`[data-delivery="${first.delivery}"]`)).toHaveCount(1);
});

test("a request with a bad signature is rejected and stores nothing", async ({ page, service }) => {
  const body = JSON.stringify(issueOpened(4, "Forged").payload);
  const response = await fetch(service.webhookUrl, {
    method: "POST",
    headers: {
      "x-github-event": "issues",
      "x-github-delivery": "forged",
      "x-hub-signature-256": sign("not-the-secret", body),
    },
    body,
  });
  expect(response.status).toBe(401);

  await page.goto(`${service.url}/issues`);
  await expect(page.locator('[data-issue="acme/app#4"]')).toHaveCount(0);
  await page.goto(`${service.url}/deliveries`);
  await expect(page.locator('[data-delivery="forged"]')).toHaveCount(0);
});

test("a comment deleted on GitHub leaves the dashboard, so no agent reads it", async ({ page, service }) => {
  const send = (event: { event: string; payload: object }) => deliver(service.webhookUrl, WEBHOOK_SECRET, event);
  await send(issueOpened(1, "Login is broken"));
  await send(issueComment(1, "Login is broken", 11, "A comment posted by mistake"));
  await page.goto(`${service.url}/issues`);
  await expect(page.locator('[data-issue="acme/app#1"]')).toContainText("A comment posted by mistake");

  expect((await send(commentDeleted(1, "Login is broken", 11))).status).toBe(200);
  await page.reload();
  await expect(page.locator('[data-issue="acme/app#1"]')).not.toContainText("A comment posted by mistake");
});
