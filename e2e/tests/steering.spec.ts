import { expect, test } from "../support/fixtures.ts";
import { commits, pulls, reactions } from "../support/fake-host.ts";
import { issueComment, issueOpened, owner, reviewComment } from "../support/github-payloads.ts";
import { botComments, eventually, issues, script, send, issue, thread, waitForState } from "../support/threads.ts";

test("a mention on the bot's PR steers the work, continuing the session on the same PR", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await send(
    service,
    issueComment(pull.number, pull.title, 70, "@chaudiere-bot also handle the empty case", { onPullRequest: true }),
  );
  await expect.poll(() => commits(service, "main..chaudiere/1").length, { timeout: 60_000 }).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  expect(await pulls(service)).toHaveLength(1);
  expect(commits(service, "main..chaudiere/1")).toEqual([
    "Implement #1",
    "Add tests for #1",
    "Implement #1",
    "Add tests for #1",
  ]);
  await issues(page, service, "pulls");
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
  await issues(page, service, "pulls");
  await expect(botComments(page, pull.number).last()).toContainText("Should the empty case return nothing or fail?");

  await send(service, issueComment(pull.number, pull.title, 72, "Return nothing.", { onPullRequest: true }));
  await expect.poll(() => commits(service, "main..chaudiere/1").length, { timeout: 60_000 }).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await issues(page, service, "pulls");
  await expect(botComments(page, pull.number).filter({ hasText: "Returning nothing, starting." })).toHaveCount(1);
});

test("a writer's review comment on the bot's PR, without a mention, gets 👀 and steers the work", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await send(service, reviewComment(pull.number, pull.title, 71, "Can you also handle the empty case?", owner));
  expect(await reactions(service)).toContain("github:review:71");
  await expect.poll(() => commits(service, "main..chaudiere/1").length, { timeout: 60_000 }).toBe(4);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("a post that needs no work leaves the PR waiting for review, without a reply", async ({ page, service }) => {
  const quiet = script({ interviewer: [{ action: "start", comment: "Starting." }, { action: "wait", comment: "" }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${quiet}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  await issues(page, service, "pulls");
  const replies = await botComments(page, pull.number).count();

  await send(service, issueComment(pull.number, pull.title, 72, "Thanks, looks good to me", { onPullRequest: true }));
  await eventually(page, service, () =>
    expect(issue(page, 1).locator("[data-step]")).toHaveText(
      ["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer", "interviewer"],
      { timeout: 500 },
    ),
  );
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await issues(page, service, "pulls");
  await expect(botComments(page, pull.number)).toHaveCount(replies);
  expect(commits(service, "main..chaudiere/1")).toHaveLength(2);
});

for (const agent of ["implementation_reviewer", "describer"])
  test(`a comment posted while the ${agent} runs is read by the interviewer before the PR waits for review`, async ({ page, service }) => {
    const steps = script({
      interviewer: [
        { action: "start", comment: "Starting." },
        { action: "wait", comment: "Nothing to change." },
      ],
      slow: { [agent]: { port: service.port, ms: 3_000 } },
    });
    await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
    await waitForState(page, service, 1, "running", agent);
    await send(service, issueComment(1, "Add the feature", 73, "Is the empty case handled?"));

    await eventually(page, service, () => expect(botComments(page, 1)).toHaveCount(2, { timeout: 500 }));
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    await expect(botComments(page, 1).last()).toContainText("Heard: Is the empty case handled?.");
    await expect(issue(page, 1).locator("[data-step]").last()).toHaveText("interviewer");
  });

test("a comment posted during a run does not undo a pause, and is read once the thread is retried", async ({ page, service }) => {
  const steps = script({
    interviewer: [
      { action: "start", comment: "Starting." },
      { action: "wait", comment: "Nothing to change." },
    ],
    slow: { describer: { port: service.port, ms: 5_000 } },
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "running", "describer");
  await send(service, issueComment(1, "Add the feature", 74, "Is the empty case handled?"));
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused", "describer");
  await page.waitForTimeout(6_000);
  await waitForState(page, service, 1, "paused", "describer");

  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await eventually(page, service, () =>
    expect(botComments(page, 1).last()).toContainText("Heard: Is the empty case handled?.", { timeout: 500 }),
  );
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("a mention posted while a run ends blocked retries it", async ({ page, service }) => {
  const steps = script({
    tester: [{ done: false, problem: "the toolchain was down" }],
    slow: { tester: { port: service.port, ms: 3_000 } },
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "running", "tester");
  await send(service, issueComment(1, "Add the feature", 75, "@chaudiere-bot the toolchain is back"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, 1).filter({ hasText: "the toolchain was down" })).toHaveCount(1);
});
