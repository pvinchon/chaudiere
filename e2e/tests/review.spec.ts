import { expect, test } from "../support/fixtures.ts";
import { commits, files } from "../support/fake-host.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, issues, script, send, issue, thread, waitForState, statusComments, summaries } from "../support/threads.ts";

test("each build step is reviewed, and progress shows every verdict", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText([
    "interviewer",
    "tester",
    "test_reviewer",
    "implementer",
    "implementation_reviewer",
    "describer",
  ]);
  expect(await summaries(page, 1)).toEqual([
    expect.stringContaining("**Tests**"),
    "**Test review**: approved. The tests cover the goal.",
    expect.stringContaining("**Implementation**"),
    "**Implementation review**: approved. The change meets the goal.",
    "**Description**: written on #1000.",
  ]);
});

test("a rejected implementation is retried with the reviewer's reasons", async ({ page, service }) => {
  const steps = script({
    implementation_reviewer: [
      { approved: false, reasons: "Handle the empty case." },
      { approved: true, reasons: "Fixed." },
    ],
    implementer: [{}, { files: { "src/empty.txt": "empty\n" }, summary: "Handled the empty case." }],
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  expect((await summaries(page, 1)).slice(3)).toEqual([
    "**Implementation review**: changes requested. Handle the empty case.",
    "**Implementation**: Handled the empty case.",
    "**Implementation review**: approved. Fixed.",
    "**Description**: written on #1000.",
  ]);
  await issues(page, service, "pulls");
  await expect(statusComments(page, 1000)).toHaveCount(1);
  await expect(botComments(page, 1000)).toHaveCount(0);
  await issues(page, service);
  await expect(botComments(page, 1)).toHaveCount(1);
  expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Implement #1", "Add tests for #1"]);
});

test("an implementer that changes the tests is refused and sent back", async ({ page, service }) => {
  const steps = script({
    implementer: [{ files: { "tests/feature.test.sh": "true\n", "src/feature.txt": "x\n" } }, {}],
  });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  expect(await summaries(page, 1)).toEqual([
    expect.stringContaining("**Tests**"),
    expect.stringContaining("**Test review**"),
    "**Implementation refused**: the implementer changed tests/feature.test.sh, which only the tester may change.",
    expect.stringContaining("**Implementation**"),
    expect.stringContaining("**Implementation review**"),
    "**Description**: written on #1000.",
  ]);
  expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
  expect(files(service, "chaudiere/1")).toContain("src/feature.txt");
});

test("after the retry cap the bot asks the user, and their answer resumes the work", async ({ page, service }) => {
  const no = { approved: false, reasons: "The tests miss the point." };
  const steps = script({ test_reviewer: [no, no, no, { approved: true, reasons: "Now they do." }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "waiting_on_user", "tester");
  await expect(botComments(page, 1).last()).toContainText("I tried 3 times and the tests work still is not accepted.");
  await expect(botComments(page, 1).last()).toContainText("The tests miss the point.");

  await send(service, issueComment(1, "Add the feature", 50, "Test the output, not the file."));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
});

test("after the retry cap an admin can retry from the dashboard, with the attempts counted afresh", async ({ page, service }) => {
  const no = { approved: false, reasons: "The tests miss the point." };
  const steps = script({ test_reviewer: [no, no, no, no, no, { approved: true, reasons: "Now they do." }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "waiting_on_user", "tester");

  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(6);
  await expect(thread(page, 1).getByRole("button", { name: "pause" })).toBeVisible();
  await expect(thread(page, 1).getByRole("button", { name: "retry" })).toHaveCount(0);
});
