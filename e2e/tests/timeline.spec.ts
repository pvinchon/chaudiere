import type { Page } from "@playwright/test";
import { expect, test } from "../support/fixtures.ts";
import { bot, checkSuite, issueComment, issueOpened } from "../support/github-payloads.ts";
import type { Service } from "../support/service.ts";
import { issues, script, send, statusComments, thread, waitForState } from "../support/threads.ts";

const activities = (page: Page) => page.locator("[data-activity]");
const node = (page: Page, name: string) => page.locator(`#flow [data-node="${name}"]`);
const section = (page: Page, name: string) => page.locator(`[data-section="${name}"]`);
const tones = (page: Page) =>
  page.locator("#flow [data-node]").evaluateAll((nodes) => nodes.map((each) => `${each.getAttribute("data-node")}: ${each.getAttribute("data-tone")}`));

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

test("an agent run folds to one line with its outcome and summary, and unfolds to Claude's text and tool calls", async ({
  page,
  service,
}) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await openTimeline(page, service, 1);
  const review = activities(page).filter({ hasText: "test_reviewer ran" });
  await expect(review.locator("[id$=-head]")).toContainText(/test_reviewer ran: ok in \d+s/);
  await expect(review.locator("[data-summary]")).toHaveText("**Test review**: approved. The tests cover the goal.");
  const run = review.locator("[data-event]");
  await expect(run.first()).toBeHidden();

  await node(page, "Test review").click();
  await expect(run.first()).toBeHidden();
  await review.getByText("the run").click();
  await expect(run.filter({ hasText: "The fake test_reviewer is looking around." })).toBeVisible();
  const tool = review.locator('[data-event="tool"]');
  await expect(tool).toContainText("Bash");
  await expect(tool).toContainText('"command": "ls -la"');
  const output = review.locator('[data-event="output"]');
  await expect(output.locator("pre").first()).toContainText("line 50");
  await expect(output.locator("pre").first()).not.toContainText("line 51");
  await expect(output.getByText("11 more lines")).toBeVisible();
  await output.getByText("11 more lines").click();
  await expect(output).toContainText("line 60");
  await expect(output).toContainText("token ***");
  await expect(output).not.toContainText("fake-token-for");
});

test("a fold opened before the live stream connects stays open when the stream redraws the list", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  let connect = () => {};
  const held = new Promise<void>((resolve) => {
    connect = resolve;
  });
  await page.route(/\/threads\/\d+\/live/, async (route) => {
    await held;
    await route.continue();
  });
  await openTimeline(page, service, 1);
  const implementer = activities(page).filter({ hasText: /implementer ran: ok/ });
  await node(page, "Implementation").click();
  await implementer.getByText("the run").click();
  await expect(implementer.locator('[data-event="tool"]')).toBeVisible();

  connect();
  await send(service, issueComment(1, "Add the feature", 90, "Noted.", { author: bot }));
  await expect(activities(page).filter({ hasText: "Noted." })).toHaveCount(1, { timeout: 30_000 });
  await expect(implementer.locator('[data-event="tool"]')).toBeVisible();
});

test("a running agent's events stream into its open fold", async ({ page, service }) => {
  const slow = script({ slow: { implementer: { port: service.port, ms: 6_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${slow}`));
  await waitForState(page, service, 1, "running", "implementer");
  await openTimeline(page, service, 1);
  const implementer = activities(page).filter({ hasText: "implementer ran: running" });
  await implementer.getByText("the run").click();
  await expect(implementer.locator("[data-event]")).toHaveText([/The fake implementer is looking around\./]);

  const done = activities(page).filter({ hasText: /^\S+ implementer ran: ok/ });
  await expect(done.locator('[data-event="tool"]')).toBeVisible({ timeout: 30_000 });
  await expect(done.locator("[data-summary]")).toContainText("**Implementation**");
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
  await expect(activities(page).filter({ hasText: "bob commented on #1" })).toHaveCount(1, { timeout: 30_000 });
  await expect(activities(page).filter({ hasText: "implementation_reviewer ran: ok" })).toHaveCount(1, { timeout: 30_000 });
  await expect(activities(page).filter({ hasText: "is now waiting on user" })).toHaveCount(2);
});

test("admin actions show on the timeline", async ({ page, service }) => {
  const asks = script({ interviewer: [{ action: "ask", comment: "Which colour?" }] });
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user");
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused");
  await openTimeline(page, service, 1);
  await expect(activities(page).filter({ hasText: "writer pause from the dashboard" })).toHaveCount(1);
  await expect(activities(page).filter({ hasText: "is now paused" })).toHaveCount(1);
});

test("an admin acts from the thread's page and comes back to it", async ({ page, service }) => {
  const asks = script({ interviewer: [{ action: "ask", comment: "Which colour?" }] });
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user");
  await openTimeline(page, service, 1);
  const admin = page.locator("[data-admin]");
  await expect(admin.getByRole("button")).toHaveText(["pause", "kill"]);

  await admin.getByRole("button", { name: "pause" }).click();
  await expect(page.locator("main[data-thread]")).toBeVisible();
  await expect(admin.getByRole("button")).toHaveText(["retry", "kill"]);
  await expect(activities(page).filter({ hasText: "is now paused" })).toHaveCount(1);
});

test("the map shows every run that happened, the current one and the good path to the end, and follows the thread live", async ({
  page,
  service,
}) => {
  const steps = script({
    test_reviewer: [
      { approved: false, reasons: "Cover the empty case." },
      { approved: true, reasons: "Good." },
    ],
    slow: { implementer: { port: service.port, ms: 6_000 } },
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "running", "implementer");
  await openTimeline(page, service, 1);
  const ran = ["Start: done", "Interview: done", "Tests: done", "Test review: done", "Tests: done", "Test review: done"];
  await expect
    .poll(() => tones(page))
    .toEqual([
      ...ran,
      "Implementation: working",
      "Implementation review: ahead",
      "Description: ahead",
      "Merge: ahead",
      "Plan: ahead",
      "End: ahead",
    ]);
  await expect(node(page, "Test review").first()).toContainText("sent back");

  await expect
    .poll(() => tones(page), { timeout: 30_000 })
    .toEqual([
      ...ran,
      "Implementation: done",
      "Implementation review: done",
      "Description: done",
      "Merge: needs review",
      "Plan: ahead",
      "End: ahead",
    ]);
  await expect(page.locator("#standing [data-pill]")).toHaveText("needs review");
  await expect(section(page, "Implementation").locator('[data-tone="done"]')).toBeVisible();
});

test("a node opens its section and jumps to it, and the map stays in view and marks where the reader is", async ({ page, service }) => {
  await page.setViewportSize({ width: 1200, height: 500 });
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await openTimeline(page, service, 1);
  await expect(node(page, "Start")).toHaveAttribute("aria-current", "location");
  const log = section(page, "Tests").locator("> details > ol");
  await expect(log).toBeHidden();
  await expect(section(page, "Description").locator("> details > ol")).toBeVisible();

  await node(page, "Tests").click();
  await expect(log).toBeVisible();
  await expect(section(page, "Tests")).toBeInViewport();
  await expect(node(page, "Tests")).toHaveAttribute("aria-current", "location");
  await expect(node(page, "Tests")).toBeInViewport();
  await expect(page.locator("#flow [aria-current]")).toHaveCount(1);

  await node(page, "Merge").click();
  await expect(section(page, "Description")).toBeInViewport();
  await expect(node(page, "Description")).toHaveAttribute("aria-current", "location");

  await page.goto(`${service.url}/threads/1#at-step-1`);
  await page.reload();
  await expect(section(page, "Interview").locator("> details > ol")).toBeVisible();
});

test("sections fold and unfold together, and housekeeping can be hidden", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await openTimeline(page, service, 1);
  const open = page.locator("[data-section] > details[open]");
  const sections = await page.locator("[data-section]").count();
  await expect(open).toHaveCount(1);
  await page.getByRole("button", { name: "Expand all" }).click();
  await expect(open).toHaveCount(sections);

  const label = activities(page).filter({ hasText: "labelled acme/app#1 chaudiere: working" }).first();
  const comment = activities(page).filter({ hasText: "Clear enough, starting." });
  await expect(label).toBeVisible();
  await page.getByText("Hide housekeeping").click();
  await expect(label).toBeHidden();
  await expect(comment.first()).toBeVisible();
  await page.getByText("Hide housekeeping").click();
  await expect(label).toBeVisible();

  await page.getByRole("button", { name: "Collapse all" }).click();
  await expect(open).toHaveCount(0);
});
