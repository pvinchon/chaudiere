import { expect, test } from "../support/fixtures.ts";
import { commits, files, humanPull, push } from "../support/fake-host.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, eventually, script, send, thread, issue, waitForState } from "../support/threads.ts";

test("an unclear issue gets one question at a time, then starts after confirmation", async ({ page, service }) => {
  const interview = script({
    interviewer: [
      { action: "ask", comment: "Which pages should get dark mode? 2 questions left after this." },
      { action: "ask", comment: "Should it follow the system setting? 1 question left after this." },
      { action: "ask", comment: "So: dark mode on settings, following the system. Go ahead?" },
      { action: "start", comment: "Starting." },
    ],
  });
  await send(service, issueOpened(1, "Dark mode", `@chaudiere-bot add dark mode${interview}`));

  await waitForState(page, service, 1, "waiting_on_user");
  await expect(thread(page, 1)).toContainText("Waiting on user");
  await expect(botComments(page, 1)).toHaveCount(1);
  await expect(botComments(page, 1).last()).toContainText("Which pages");

  await send(service, issueComment(1, "Dark mode", 11, "Only settings"));
  await waitForState(page, service, 1, "waiting_on_user");
  await expect(botComments(page, 1)).toHaveCount(2);
  await expect(botComments(page, 1).last()).toContainText("system setting");

  await send(service, issueComment(1, "Dark mode", 12, "Yes"));
  await waitForState(page, service, 1, "waiting_on_user");
  await expect(botComments(page, 1).last()).toContainText("Go ahead?");

  await send(service, issueComment(1, "Dark mode", 13, "Yes, go"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, 1).last()).toContainText("Starting.");
});

test("a comment posted while the interviewer runs is read at once, without another post", async ({ page, service }) => {
  const interview = script({
    interviewer: [
      { action: "ask", comment: "Which pages?" },
      { action: "ask", comment: "Go ahead?" },
    ],
    slow: { interviewer: { port: service.port, ms: 3_000 } },
  });
  await send(service, issueOpened(1, "Dark mode", `@chaudiere-bot add dark mode${interview}`));
  await waitForState(page, service, 1, "running", "interviewer");
  await send(service, issueComment(1, "Dark mode", 11, "Only settings"));

  await eventually(page, service, () => expect(botComments(page, 1)).toHaveCount(2, { timeout: 500 }));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await expect(botComments(page, 1).last()).toContainText("Heard: Only settings.");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(["interviewer", "interviewer"]);
});

test("an obvious issue starts straight away", async ({ page, service }) => {
  await send(service, issueOpened(2, "Fix typo", "@chaudiere-bot fix the typo 'teh' in the README"));
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  await expect(botComments(page, 2).first()).toContainText("Clear enough, starting.");
  await expect(issue(page, 2).locator("[data-step]")).toHaveText(["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer"]);
});

test("the interviewer reads the repo's latest code at each turn, and the work starts from the latest code too", async ({ page, service }) => {
  const interview = script({
    interviewer: [
      { action: "ask", comment: "Which pages?" },
      { action: "start", comment: "Starting." },
    ],
  });
  await send(service, issueOpened(3, "Dark mode", `@chaudiere-bot add dark mode${interview}`));
  await waitForState(page, service, 3, "waiting_on_user", "interviewer");
  await expect(botComments(page, 3).last()).toContainText("Code: .github/workflows/ci.yml, README.md, mise.toml.");

  await push(service, "main", { "src/theme.txt": "light" });
  await send(service, issueComment(3, "Dark mode", 31, "Only settings"));
  await waitForState(page, service, 3, "waiting_on_user", "merge");
  await expect(botComments(page, 3).last()).toContainText("mise.toml, src/theme.txt.");
  expect(files(service, "chaudiere/3")).toContain("src/theme.txt");
  expect(commits(service, "main..chaudiere/3")).toEqual(["Implement #3", "Add tests for #3"]);
});

test("asked on someone's pull request, the interviewer reads that branch", async ({ page, service }) => {
  const number = await humanPull(service, "their-work", "Their work", { "src/theirs.txt": "theirs" });
  const asks = script({ interviewer: [{ action: "ask", comment: "What do you want me to do?" }] });
  await send(service, issueComment(number, "Their work", 41, `@chaudiere-bot help${asks}`, { onPullRequest: true }));
  await waitForState(page, service, number, "waiting_on_user", "interviewer", "pulls");
  await expect(botComments(page, number).last()).toContainText("src/theirs.txt");
});

test.describe("a repo with no code", () => {
  test.use({ repoPaths: [] });

  test("still gets an interview", async ({ page, service }) => {
    const asks = script({ interviewer: [{ action: "ask", comment: "What should the first file be?" }] });
    await send(service, issueOpened(5, "Start the project", `@chaudiere-bot start it${asks}`));
    await waitForState(page, service, 5, "waiting_on_user", "interviewer");
    await expect(botComments(page, 5).last()).toContainText("What should the first file be?");
  });
});
