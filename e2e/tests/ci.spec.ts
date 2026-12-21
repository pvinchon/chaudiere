import { expect, test } from "../support/fixtures.ts";
import { commits, failCi, sha } from "../support/fake-host.ts";
import { checkSuite, issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, script, send, issues, waitForState, statusComments } from "../support/threads.ts";

const fixes = (service: Parameters<typeof commits>[0]) =>
  commits(service, "main..chaudiere/1").filter((message) => message === "Fix CI for #1").length;

test("a CI failure on the bot's PR is fixed from the logs, and green CI leaves it ready to merge", async ({
  page,
  service,
}) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  await failCi(service, "chaudiere/1", "error: src/ci-ok.txt is missing");
  await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1")));
  await expect.poll(() => fixes(service)).toBe(1);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await issues(page, service, "pulls");
  await expect(statusComments(page, 1000)).toContainText(
    "Latest: **CI fix**: The logs said: error: src/ci-ok.txt is missing",
  );
  await expect(statusComments(page, 1000)).toHaveCount(1);
  await expect(botComments(page, 1000)).toHaveCount(0);

  await send(service, checkSuite("chaudiere/1", "success"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("CI that never passes is escalated to the user after the retry cap", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await failCi(service, "chaudiere/1", "error: the build is broken for good");

  for (let attempt = 1; attempt <= 3; attempt++) {
    await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1")));
    await expect.poll(() => fixes(service)).toBe(attempt);
    await waitForState(page, service, 1, "waiting_on_user", "merge");
  }
  await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1")));
  await waitForState(page, service, 1, "waiting_on_user", "ci_fixer");
  await issues(page, service);
  await expect(botComments(page, 1).last()).toContainText("I tried 3 times and CI still fails.");
  expect(fixes(service)).toBe(3);

  await send(service, issueComment(1, "Add the feature", 60, "The build needs the new flag; try that."));
  await expect.poll(() => fixes(service)).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("CI that fails while the implementation is still being reviewed is fixed once the review approves", async ({
  page,
  service,
}) => {
  const slow = script({ slow: { implementation_reviewer: { port: service.port, ms: 3_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${slow}`));
  await waitForState(page, service, 1, "running", "implementation_reviewer");

  await failCi(service, "chaudiere/1", "error: src/ci-ok.txt is missing");
  await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1")));
  await expect.poll(() => fixes(service), { timeout: 15_000 }).toBe(1);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("a CI failure on an older commit, arriving while the PR waits to be merged, does not run the fixer", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1~1")));
  await page.waitForTimeout(1_000);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  expect(fixes(service)).toBe(0);
});

test("a CI failure on an older commit does not run the fixer once the branch has moved on", async ({ page, service }) => {
  const slow = script({ slow: { implementation_reviewer: { port: service.port, ms: 3_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${slow}`));
  await waitForState(page, service, 1, "running", "implementation_reviewer");

  await send(service, checkSuite("chaudiere/1", "failure", sha(service, "chaudiere/1~1")));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  expect(fixes(service)).toBe(0);
});
