import { expect, test } from "../support/fixtures.ts";
import { issueClosed, issueComment, issueOpened } from "../support/github-payloads.ts";
import { botComments, issues, script, send, statusComments, thread, waitForState } from "../support/threads.ts";
import type { Page } from "@playwright/test";
import type { Service } from "../support/service.ts";

async function statusShows(page: Page, service: Service, number: number, ...lines: string[]) {
  await expect(async () => {
    await issues(page, service);
    for (const line of lines) await expect(statusComments(page, number)).toContainText(line, { timeout: 500 });
  }).toPass();
}

test("one status comment on the issue is edited through every step, with what it waits on", async ({ page, service }) => {
  const steps = script({
    interviewer: [
      { action: "ask", comment: "Which colour?" },
      { action: "start", comment: "Blue it is." },
    ],
    slow: { implementation_reviewer: { port: service.port, ms: 10_000 } },
  });
  const body = `@chaudiere-bot add a theme${steps}`;
  await send(service, issueOpened(1, "Theme", body));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await statusShows(page, service, 1, "chaudiere: needs interview", "Waiting on: your answer to the question above");

  await send(service, issueComment(1, "Theme", 10, "Blue.", { issueBody: body }));
  await waitForState(page, service, 1, "running", "implementation_reviewer");
  await statusShows(page, service, 1, "chaudiere: working", "Step: implementation_reviewer", "Latest: **Implementation**", "Last heartbeat: ");

  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await statusShows(page, service, 1, "chaudiere: needs review");
  await expect(statusComments(page, 1)).toHaveCount(1);
  await issues(page, service, "pulls");
  await expect(statusComments(page, 1000)).toHaveCount(1);
  await issues(page, service);
  await expect(botComments(page, 1)).toHaveText([/Which colour\?/, /Blue it is\./]);
});

test("the status says when only an admin can help", async ({ page, service }) => {
  const slow = script({ slow: { implementer: { port: service.port, ms: 30_000 } } });
  await send(service, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
  await waitForState(page, service, 1, "running", "implementer");
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused", "implementer");
  await statusShows(page, service, 1, `only an admin can move this on, with the buttons at http://localhost:${service.port}/threads/1`);
});

test("a cancelled thread's status says why", async ({ page, service }) => {
  const slow = script({ slow: { implementer: { port: service.port, ms: 30_000 } } });
  await send(service, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
  await waitForState(page, service, 1, "running", "implementer");
  await send(service, issueClosed(1, "Feature"));
  await waitForState(page, service, 1, "cancelled");
  await statusShows(page, service, 1, "Why: Cancelled because #1 was closed.");
  await expect(thread(page, 1)).toHaveAttribute("data-state", "cancelled");
});
