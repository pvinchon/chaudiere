import { expect, test } from "../support/fixtures.ts";
import { commits, files, pulls } from "../support/fake-host.ts";
import { issueOpened } from "../support/github-payloads.ts";
import { botComments, eventually, issues, script, send, thread, issue, waitForState, statusComments, summaries } from "../support/threads.ts";

test("after the interview a PR is opened with test and implementation commits and progress", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  const [pull] = await pulls(service);
  expect(pull).toMatchObject({ head: "chaudiere/1", base: "main", title: "Add the feature" });
  expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
  expect(files(service, "chaudiere/1")).toEqual(expect.arrayContaining(["tests/feature.test.sh", "src/feature.txt"]));

  await expect(thread(page, 1).locator("[data-pull]")).toHaveText(`PR #${pull.number}`);
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer"]);
  await expect(statusComments(page, 1)).toHaveCount(1);
  await expect(statusComments(page, 1)).toContainText(`Pull request: #${pull.number}`);
  await issues(page, service, "pulls");
  await expect(statusComments(page, pull.number)).toHaveCount(1);
  await eventually(page, service, () => expect(statusComments(page, pull.number)).toContainText(`Latest: **Description**: written on #${pull.number}.`, { timeout: 500 }), "pulls");
  await expect(botComments(page, pull.number)).toHaveCount(0);
  await issues(page, service);
  expect(await summaries(page, 1)).toEqual([
    "**Tests**: The fake tester wrote tests/feature.test.sh.",
    "**Test review**: approved. The tests cover the goal.",
    "**Implementation**: The fake implementer wrote src/feature.txt.",
    "**Implementation review**: approved. The change meets the goal.",
    `**Description**: written on #${pull.number}.`,
  ]);
});

test("an implementer with nothing left to change hands over to the implementation review", async ({ page, service }) => {
  const done = script({ implementer: [{ files: {}, summary: "The tests already pass." }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${done}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  expect(commits(service, "main..chaudiere/1")).toEqual(["Add tests for #1"]);
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer"]);
  expect(await summaries(page, 1)).toContain("**Implementation review**: approved. The change meets the goal.");
});

test.describe("in a bare repo", () => {
  test.use({ repoPaths: ["README.md"] });

test("a repo the bot cannot work in gets a comment saying what is missing and how to fix it", async ({ page, service }) => {
  const stuck = script({ tester: [{ done: false, problem: "there is no way to run tests in this repo" }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${stuck}`));
  await waitForState(page, service, 1, "blocked", "tester");

  const comment = botComments(page, 1).last();
  await expect(comment).toContainText("there is no way to run tests in this repo");
  await expect(comment).toContainText("**mise config**: expected a mise.toml at the root");
  await expect(comment).toContainText("**CI**: expected a GitHub Actions workflow");
  await expect(comment).toContainText("mention me here and I will try again");
  expect(await pulls(service)).toEqual([]);
});
});
