import type { Page } from "@playwright/test";
import { expect, test } from "../support/fixtures.ts";
import { checkSuite, issueComment, issueOpened } from "../support/github-payloads.ts";
import type { Service } from "../support/service.ts";
import { issues, script, send, statusComments, thread, waitForState } from "../support/threads.ts";

const activities = (page: Page) => page.locator("[data-activity]");

async function openTimeline(page: Page, service: Service, number: number) {
  await issues(page, service);
  await thread(page, number).locator("[data-timeline]").click();
  await expect(page.locator("main[data-thread]")).toBeVisible();
}

test("the thread's timeline shows what happened, in order, and the status comment links to it", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await send(service, checkSuite("chaudiere/1", "success"));
  await expect(async () => {
    await issues(page, service);
    await expect(statusComments(page, 1)).toContainText(/Timeline: http:\/\/localhost:\d+\/threads\/1/, { timeout: 500 });
  }).toPass();

  await page.goto(`${service.url}/threads/1`);
  const lines = async () => (await activities(page).allTextContents()).map((line) => line.replace(/\s+/g, " "));
  await expect.poll(lines).toEqual(
    expect.arrayContaining([
      expect.stringContaining("started this thread on #1"),
      expect.stringContaining("screener ran: ok"),
      expect.stringContaining("Clear enough, starting."),
      expect.stringContaining("labelled acme/app#1 chaudiere: working"),
      expect.stringContaining("posted the status comment on acme/app#1"),
      expect.stringContaining("implementation_reviewer ran: ok"),
      expect.stringContaining("is now waiting on user"),
      expect.stringContaining("CI passed on chaudiere/1"),
    ]),
  );
  const order = await lines();
  const at = (text: string) => order.findIndex((line) => line.includes(text));
  expect(at("started this thread")).toBe(0);
  expect(at("tester ran")).toBeLessThan(at("test_reviewer ran"));
  expect(at("test_reviewer ran")).toBeLessThan(at("implementer ran"));
  expect(at("implementation_reviewer ran")).toBeLessThan(at("CI passed"));
});

test("long details fold until opened", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await openTimeline(page, service, 1);
  const review = activities(page).filter({ hasText: "test_reviewer ran" });
  const verdict = review.locator("pre");
  await expect(verdict).toBeHidden();
  await review.locator("summary").click();
  await expect(verdict).toHaveText("**Test review**: approved. The tests cover the goal.");
});

test("the timeline updates live as the thread moves on, without a reload", async ({ page, service }) => {
  const steps = script({
    interviewer: [
      { action: "ask", comment: "Which colour?" },
      { action: "start", comment: "Blue it is." },
    ],
  });
  const body = `@chaudiere-bot add a theme${steps}`;
  await send(service, issueOpened(1, "Theme", body));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await openTimeline(page, service, 1);
  await expect(activities(page).filter({ hasText: "Which colour?" })).toHaveCount(1);
  await expect(activities(page).filter({ hasText: "implementer ran" })).toHaveCount(0);

  await send(service, issueComment(1, "Theme", 10, "Blue.", { issueBody: body }));
  await expect(activities(page).filter({ hasText: "bob commented on #1" })).toHaveCount(1, { timeout: 15_000 });
  await expect(activities(page).filter({ hasText: "implementation_reviewer ran: ok" })).toHaveCount(1, { timeout: 15_000 });
  await expect(activities(page).filter({ hasText: "is now waiting on user" })).toHaveCount(2);
});

test("admin actions show on the timeline", async ({ page, service }) => {
  const asks = script({ interviewer: [{ action: "ask", comment: "Which colour?" }] });
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user");
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused");
  await openTimeline(page, service, 1);
  await expect(activities(page).filter({ hasText: "admin pause from the dashboard" })).toHaveCount(1);
  await expect(activities(page).filter({ hasText: "is now paused" })).toHaveCount(1);
});
