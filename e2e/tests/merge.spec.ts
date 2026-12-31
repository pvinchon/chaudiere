import { expect, test } from "../support/fixtures.ts";
import { closedIssues, commits, merge, pulls, reactions } from "../support/fake-host.ts";
import { bot, issueClosed, issueComment, issueOpened, pullRequestMerged } from "../support/github-payloads.ts";
import { botComments, script, send, thread, issue, issues, waitForState } from "../support/threads.ts";

test("merging a single-PR issue's pull request closes the issue", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  expect(pull.title).toBe("Add the feature");

  await merge(service, pull.number);
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "done");
  await expect(botComments(page, 1).last()).toContainText("All merged, so this issue is done.");
  expect(await closedIssues(service)).toEqual(["acme/app#1"]);
});

test("a comment whose webhook shows the PR closed before the merge webhook arrives does not cancel the thread", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await merge(service, pull.number);
  await send(service, issueComment(pull.number, pull.title, 81, `Merged #${pull.number}.`, { onPullRequest: true, author: bot, closed: true }));
  await page.waitForTimeout(1_000);
  await expect(thread(page, 1)).not.toHaveAttribute("data-state", "cancelled");
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "done");
  await expect(botComments(page, 1).last()).toContainText("All merged, so this issue is done.");
});

test("another webhook showing the PR merged, arriving before its closed webhook, moves the thread on instead of cancelling it", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await merge(service, pull.number);
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head, "unlabeled"));
  await waitForState(page, service, 1, "done");
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "done");
  await expect(botComments(page, 1).filter({ hasText: "All merged, so this issue is done." })).toHaveCount(1);
});

test("a label webhook showing the PR closed but not merged yet, sent while it merges, does not cancel the thread", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await merge(service, pull.number);
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head, "labeled", false));
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "done");
});

test("a PR closed without merging cancels the thread, also when a label webhook showed it closed first", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await send(service, pullRequestMerged(pull.number, pull.title, pull.head, "labeled", false));
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head, "closed", false));
  await waitForState(page, service, 1, "cancelled");
});

test("the issue's close webhook, landing while the planner that closed it still runs, does not cancel the thread", async ({ page, service }) => {
  const slow = script({ slow: { planner: { port: service.port, ms: 3_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${slow}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await merge(service, pull.number);
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "running", "planner");
  await send(service, issueClosed(1, "Add the feature"));
  await waitForState(page, service, 1, "done");
});

for (const [what, comment, state, seen] of [
  ["a mention gets 👀 and restarts the interview", "@chaudiere-bot one more thing", "waiting_on_user", true],
  ["a comment without a mention gets no 👀 and leaves the thread done", "Thanks!", "done", false],
] as const)
  test(`while the planner runs, ${what}`, async ({ page, service }) => {
    const steps = script({
      interviewer: [
        { action: "start", comment: "Starting." },
        { action: "ask", comment: "What should it do?" },
      ],
      slow: { planner: { port: service.port, ms: 4_000 } },
    });
    await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    const [pull] = await pulls(service);
    await merge(service, pull.number);
    await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
    await waitForState(page, service, 1, "running", "planner");
    await send(service, issueComment(1, "Add the feature", 81, comment));
    await waitForState(page, service, 1, state);
    expect((await reactions(service)).includes("github:81")).toBe(seen);
    expect(await closedIssues(service)).toHaveLength(seen ? 0 : 1);
  });

test("a two-step plan opens the second PR after the first merges, and closes the issue after the second", async ({
  page,
  service,
}) => {
  const plan = script({
    interviewer: [
      {
        action: "start",
        comment: "Two parts: add the new file, then remove the old one.",
        plan: ["Add the new file", "Remove the old file"],
      },
    ],
  });
  await send(service, issueOpened(1, "Move the file", `@chaudiere-bot move the file${plan}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator("[data-part]")).toHaveText(["Add the new file", "Remove the old file"]);
  await expect(issue(page, 1).locator('[data-merged="false"]')).toHaveCount(2);

  const [first] = await pulls(service);
  expect(first).toMatchObject({ title: "Move the file (part 1 of 2)", head: "chaudiere/1" });
  await merge(service, first.number);
  await send(service, pullRequestMerged(first.number, first.title, first.head));

  await expect.poll(async () => (await pulls(service)).length).toBe(2);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const second = (await pulls(service))[1];
  expect(second).toMatchObject({ title: "Move the file (part 2 of 2)", head: "chaudiere/1-2", base: "main" });
  expect(commits(service, "main..chaudiere/1-2")).toEqual(["Implement #1", "Add tests for #1"]);
  await expect(thread(page, 1).locator("[data-pull]")).toHaveText(`PR #${second.number}`);
  await expect(issue(page, 1).locator('[data-part="1"]')).toHaveAttribute("data-merged", "true");
  await expect(issue(page, 1).locator('[data-part="2"]')).toHaveAttribute("data-merged", "false");
  expect(await closedIssues(service)).toEqual([]);

  await merge(service, second.number);
  await send(service, pullRequestMerged(second.number, second.title, second.head));
  await waitForState(page, service, 1, "done");
  await issues(page, service);
  await expect(issue(page, 1).locator('[data-merged="true"]')).toHaveCount(2);
  expect(await closedIssues(service)).toEqual(["acme/app#1"]);
});
