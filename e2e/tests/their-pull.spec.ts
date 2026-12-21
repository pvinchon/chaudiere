import { expect, test } from "../support/fixtures.ts";
import { commits, humanPull, pulls, sha } from "../support/fake-host.ts";
import { checkSuite, issueComment, pullRequestOpened } from "../support/github-payloads.ts";
import { botComments, script, send, thread, issues, waitForState, summaries } from "../support/threads.ts";

test("asked on someone else's PR without an ask, the bot asks what to do, then adds commits on top of theirs", async ({
  page,
  service,
}) => {
  const number = await humanPull(service, "their-feature", "Their feature", { "src/theirs.txt": "theirs\n" });
  const theirs = sha(service, "their-feature");
  await send(service, pullRequestOpened(number, "Their feature"));

  const steps = script({
    interviewer: [
      { action: "ask", comment: "What do you want me to do? (1 question left)" },
      { action: "start", comment: "Adding the tests and the empty case." },
    ],
  });
  await send(service, issueComment(number, "Their feature", 80, `@chaudiere-bot${steps}`, { onPullRequest: true }));
  await waitForState(page, service, number, "waiting_on_user", "interviewer", "pulls");
  await expect(botComments(page, number).last()).toContainText("What do you want me to do?");

  await send(service, issueComment(number, "Their feature", 81, "Add tests and handle the empty case.", { onPullRequest: true }));
  await waitForState(page, service, number, "waiting_on_user", "merge", "pulls");

  expect(commits(service, "main..their-feature")).toEqual(["Implement #1000", "Add tests for #1000", "Human work"]);
  expect(sha(service, "their-feature~2")).toBe(theirs);
  expect(await pulls(service)).toHaveLength(1);
  expect(await summaries(page, number)).toEqual([
    expect.stringContaining("**Tests**"),
    expect.stringContaining("**Test review**"),
    expect.stringContaining("**Implementation**"),
    expect.stringContaining("**Implementation review**"),
    "**Description**: written on #1000.",
  ]);
});

test("a failing CI run on someone else's PR the bot was never asked about is left alone", async ({ page, service }) => {
  const number = await humanPull(service, "their-feature", "Their feature", { "src/theirs.txt": "theirs\n" });
  await send(service, pullRequestOpened(number, "Their feature"));
  await send(service, checkSuite("their-feature", "failure", sha(service, "their-feature")));
  await page.waitForTimeout(1_000);
  await issues(page, service, "pulls");
  await expect(thread(page, number)).toHaveCount(0);
  expect(commits(service, "main..their-feature")).toEqual(["Human work"]);
});
