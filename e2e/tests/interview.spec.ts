import { expect, test } from "../support/fixtures.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, script, send, thread, issue, waitForState } from "../support/threads.ts";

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

test("an obvious issue starts straight away", async ({ page, service }) => {
  await send(service, issueOpened(2, "Fix typo", "@chaudiere-bot fix the typo 'teh' in the README"));
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  await expect(botComments(page, 2).first()).toContainText("Clear enough, starting.");
  await expect(issue(page, 2).locator("[data-step]")).toHaveText(["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer"]);
});
