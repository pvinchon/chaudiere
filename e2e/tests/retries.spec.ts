import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test as base } from "../support/fixtures.ts";
import { breakCall, commits, failPushes, healthyRepo, merge, pulls, seedRepo } from "../support/fake-host.ts";
import { issueOpened, pullRequestMerged } from "../support/github-payloads.ts";
import { type Service, startService } from "../support/service.ts";
import { botComments, eventually, issue, issues, script, send, statusComments, thread, waitForState } from "../support/threads.ts";

const test = base.extend<{ retryMs: string }>({
  retryMs: ["20", { option: true }],
  service: async ({ retryMs }, use) => {
    const service = await startService({ env: { TIMING_RETRY_MS: retryMs, TIMING_WORK_POLL_MS: "100" } });
    await seedRepo(service, healthyRepo);
    await use(service);
    await service.stop();
  },
});

const open = (service: Service, steps: object = {}) =>
  send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature${script(steps)}`));

const posted = (service: Service, text: string) => {
  const folder = join(service.data, "fake-remotes", "comments");
  return readdirSync(folder).filter((file) => readFileSync(join(folder, file), "utf8").includes(text));
};

const crashComment = (page: Page, service: Service, reason: string) =>
  eventually(page, service, async () => {
    const comments = botComments(page, 1).filter({ hasText: "I crashed while working on this" });
    await expect(comments).toHaveText([new RegExp(reason)], { timeout: 500 });
  });

const everyAgentOnce = ["interviewer", "tester", "test_reviewer", "implementer", "implementation_reviewer", "describer"];

test("a step that fails while Claude is overloaded is tried again in the same session, without a word on the issue", async ({ page, service }) => {
  await open(service, { api_errors: { interviewer: [529, 500] } });
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator('[data-step="interviewer"]')).toHaveCount(3);
  await expect(botComments(page, 1)).toHaveCount(1);
  await expect(botComments(page, 1)).toContainText("turn 3 of this session");
});

test("a failure that never passes crashes the thread after seven retries, with its error", async ({ page, service }) => {
  await open(service, { api_errors: { tester: Array(20).fill(529) } });
  await waitForState(page, service, 1, "crashed", "tester");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(8);
  await crashComment(page, service, "API Error: 529");
});

test("an admin can retry a thread that used up its retries, and it gets seven more", async ({ page, service }) => {
  await open(service, { api_errors: { tester: Array(15).fill(529) } });
  await waitForState(page, service, 1, "crashed", "tester");
  await thread(page, 1).getByRole("button", { name: "retry" }).click();
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(16);
});

test("Claude's rate limit is retried, then counts as out of tokens", async ({ page, service }) => {
  await open(service, { api_errors: { tester: Array(20).fill(429) } });
  await waitForState(page, service, 1, "out_of_tokens", "tester");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(8);
});

test("a failure that will not pass crashes at once", async ({ page, service }) => {
  await open(service, { api_errors: { tester: [401] } });
  await waitForState(page, service, 1, "crashed", "tester");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(1);
});

test("an answer that does not fit its agent's schema crashes the thread", async ({ page, service }) => {
  await open(service, { test_reviewer: [{ approved: "yes", reasons: "Fine." }] });
  await waitForState(page, service, 1, "crashed", "test_reviewer");
  await crashComment(page, service, "the answer does not fit its schema: approved");
});

test("what landed on the code host although it answered with an error is not done twice", async ({ page, service }) => {
  await breakCall(service, "comment", { about: "Clear enough, starting.", landed: true });
  await breakCall(service, "open_pull", { landed: true });
  await open(service);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(everyAgentOnce);
  expect(posted(service, "Clear enough, starting.")).toHaveLength(1);
  const opened = await pulls(service);
  expect(opened).toHaveLength(1);

  await breakCall(service, "comment", { about: "All merged", landed: true });
  await breakCall(service, "close", { landed: true });
  await merge(service, opened[0].number);
  await send(service, pullRequestMerged(opened[0].number, opened[0].title, opened[0].head));
  await waitForState(page, service, 1, "done");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText([...everyAgentOnce, "planner"]);
  expect(posted(service, "All merged, so this issue is done.")).toHaveLength(1);
});

test("a comment that did not land is posted on the next try, without asking the agent again", async ({ page, service }) => {
  await breakCall(service, "comment", { about: "Which colour?" });
  await open(service, { interviewer: [{ action: "ask", comment: "Which colour?" }] });
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(["interviewer"]);
  expect(posted(service, "Which colour?")).toHaveLength(1);
});

test("a push that fails for a moment is tried again with the commit already made", async ({ page, service }) => {
  failPushes(service, 2, "Internal Server Error");
  await open(service);
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(issue(page, 1).locator("[data-step]")).toHaveText(everyAgentOnce);
  expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
});

test("a push the code host refuses crashes at once", async ({ page, service }) => {
  failPushes(service, 99, "protected branch");
  await open(service);
  await waitForState(page, service, 1, "crashed", "tester");
  await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(1);
});

test.describe("with a long wait", () => {
  test.use({ retryMs: "600000" });

  test("the status says when the next try is and why, and an admin can skip the wait on an instance without the commit", async ({
    page,
    service,
  }) => {
    failPushes(service, 1, "Internal Server Error");
    await open(service);
    await expect(async () => {
      await issues(page, service);
      await expect(statusComments(page, 1)).toContainText(/queued/, { timeout: 500 });
      await expect(statusComments(page, 1)).toContainText(
        /Waiting on: another try at \d\d:\d\d UTC \(1 of 7\), because git failed: remote: Internal Server Error/,
        { timeout: 500 },
      );
    }).toPass({ timeout: 30_000 });
    await expect(thread(page, 1)).toHaveAttribute("data-state", "queued");
    await service.kill("SIGKILL");

    const second = await startService({ join: service });
    try {
      await issues(page, second);
      await thread(page, 1).getByRole("button", { name: "retry" }).click();
      await waitForState(page, second, 1, "waiting_on_user", "merge");
      await expect(issue(page, 1).locator('[data-step="tester"]')).toHaveCount(2);
      expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
    } finally {
      await second.stop();
    }
  });
});
