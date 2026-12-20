import { expect, test } from "../support/fixtures.ts";
import { issueOpened } from "../support/github-payloads.ts";
import { botComments, script, send, thread, issues, waitForState } from "../support/threads.ts";

test("pausing a running thread stops it, and retrying it carries on", async ({ page, service }) => {
  const slow = script({ slow: { implementer: { port: service.port, ms: 30_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${slow}`));
  await waitForState(page, service, 1, "running", "implementer");

  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused", "implementer");
  await expect(botComments(page, 1).last()).toContainText("An admin paused this.");

  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await waitForState(page, service, 1, "running", "implementer");
  await issues(page, service);
  await expect(botComments(page, 1).last()).toContainText("An admin restarted this");
});

test("killing a thread cancels it and says so", async ({ page, service }) => {
  const slow = script({ slow: { tester: { port: service.port, ms: 30_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${slow}`));
  await waitForState(page, service, 1, "running", "tester");

  await thread(page, 1).getByRole("button", { name: "kill" }).click();
  await waitForState(page, service, 1, "cancelled", "tester");
  await expect(botComments(page, 1).last()).toContainText("An admin stopped this.");
  await expect(thread(page, 1).getByRole("button", { name: "retry" })).toBeVisible();
});

test("retrying a blocked thread runs its stage again", async ({ page, service }) => {
  const stuck = script({ tester: [{ done: false, problem: "the toolchain was down" }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${stuck}`));
  await waitForState(page, service, 1, "blocked", "tester");

  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, 1).filter({ hasText: "An admin restarted this" })).toHaveCount(1);
});
