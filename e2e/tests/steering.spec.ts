import { expect, test } from "../support/fixtures.ts";
import { commits, pulls } from "../support/fake-host.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, script, send, issue, waitForState } from "../support/threads.ts";

test("a mention on the bot's PR steers the work, continuing the session on the same PR", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await send(
    service,
    issueComment(pull.number, pull.title, 70, "@chaudiere-bot also handle the empty case", { onPullRequest: true }),
  );
  await expect.poll(() => commits(service, "main..chaudiere/1").length).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  expect(await pulls(service)).toHaveLength(1);
  expect(commits(service, "main..chaudiere/1")).toEqual([
    "Implement #1",
    "Add tests for #1",
    "Implement #1",
    "Add tests for #1",
  ]);
  const reply = botComments(page, pull.number).filter({ hasText: "Fake agent on" });
  await expect(reply).toContainText("turn 2 of this session");
  await expect(issue(page, pull.number).locator("[data-thread]")).toHaveCount(0);
});

test("a question asked on the PR is answered there, and the answer resumes the work", async ({ page, service }) => {
  const steering = script({
    interviewer: [
      { action: "start", comment: "Clear enough, starting." },
      { action: "ask", comment: "Should the empty case return nothing or fail? (1 question left)" },
      { action: "start", comment: "Returning nothing, starting." },
    ],
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steering}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await send(service, issueComment(pull.number, pull.title, 71, "@chaudiere-bot handle the empty case", { onPullRequest: true }));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await expect(botComments(page, pull.number).last()).toContainText("Should the empty case return nothing or fail?");

  await send(service, issueComment(pull.number, pull.title, 72, "Return nothing.", { onPullRequest: true }));
  await expect.poll(() => commits(service, "main..chaudiere/1").length).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, pull.number).filter({ hasText: "Returning nothing, starting." })).toHaveCount(1);
});
