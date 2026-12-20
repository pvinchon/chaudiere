import { expect, test } from "../support/fixtures.ts";
import { commits } from "../support/fake-host.ts";
import { issueClosed, issueOpened } from "../support/github-payloads.ts";
import { botComments, script, send, thread, issue, issues, waitForState } from "../support/threads.ts";

test("running out of tokens stops the thread, and retrying continues the same session", async ({ page, service }) => {
  const exhausted = script({ out_of_tokens: { interviewer: [1] } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${exhausted}`));
  await waitForState(page, service, 1, "out_of_tokens", "interviewer");
  await expect(botComments(page, 1).last()).toContainText("I ran out of tokens");

  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, 1).filter({ hasText: "Clear enough, starting." })).toContainText(
    "turn 2 of this session",
  );
});

test("a crash shows as crashed and tells the issue", async ({ page, service }) => {
  const broken = script({ crash: { tester: [1] } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${broken}`));
  await waitForState(page, service, 1, "crashed", "tester");
  await expect(botComments(page, 1).last()).toContainText("I crashed while working on this");
  await expect(botComments(page, 1).last()).toContainText("the fake agent crashed as scripted");
  await expect(thread(page, 1).getByRole("button", { name: "retry" })).toBeVisible();
});

test("closing the issue mid-work cancels the thread and frees the worker, keeping the branch and history", async ({
  page,
  service,
}) => {
  const slow = script({ slow: { implementer: { port: service.port, ms: 30_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${slow}`));
  await waitForState(page, service, 1, "running", "implementer");

  await send(service, issueClosed(1, "Add the feature"));
  await waitForState(page, service, 1, "cancelled", "implementer");
  await expect(thread(page, 1)).toHaveAttribute("title", "Cancelled because #1 was closed.");
  const steps = await issue(page, 1).locator("[data-step]").allTextContents();
  expect(steps.slice(0, 4)).toEqual(["screener", "interviewer", "tester", "test_reviewer"]);
  expect(commits(service, "main..chaudiere/1")).toEqual(["Add tests for #1"]);
  await expect(async () => {
    await page.goto(`${service.url}/workers`);
    await expect(page.locator("[data-worker]")).toHaveCount(0, { timeout: 500 });
  }).toPass({ timeout: 10_000 });
  await issues(page, service);
});
