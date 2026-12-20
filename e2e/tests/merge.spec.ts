import { expect, test } from "../support/fixtures.ts";
import { closedIssues, commits, merge, pulls } from "../support/fake-host.ts";
import { issueOpened, pullRequestMerged } from "../support/github-payloads.ts";
import { botComments, script, send, task, thread, threads, waitForState } from "../support/tasks.ts";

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
  await expect(thread(page, 1).locator("[data-part]")).toHaveText(["Add the new file", "Remove the old file"]);
  await expect(thread(page, 1).locator('[data-merged="false"]')).toHaveCount(2);

  const [first] = await pulls(service);
  expect(first).toMatchObject({ title: "Move the file (part 1 of 2)", head: "chaudiere/1" });
  await merge(service, first.number);
  await send(service, pullRequestMerged(first.number, first.title, first.head));

  await expect.poll(async () => (await pulls(service)).length).toBe(2);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const second = (await pulls(service))[1];
  expect(second).toMatchObject({ title: "Move the file (part 2 of 2)", head: "chaudiere/1-2", base: "main" });
  expect(commits(service, "main..chaudiere/1-2")).toEqual(["Implement #1", "Add tests for #1"]);
  await expect(task(page, 1).locator("[data-pull]")).toHaveText(`PR #${second.number}`);
  await expect(thread(page, 1).locator('[data-part="1"]')).toHaveAttribute("data-merged", "true");
  await expect(thread(page, 1).locator('[data-part="2"]')).toHaveAttribute("data-merged", "false");
  expect(await closedIssues(service)).toEqual([]);

  await merge(service, second.number);
  await send(service, pullRequestMerged(second.number, second.title, second.head));
  await waitForState(page, service, 1, "done");
  await threads(page, service);
  await expect(thread(page, 1).locator('[data-merged="true"]')).toHaveCount(2);
  expect(await closedIssues(service)).toEqual(["acme/app#1"]);
});
