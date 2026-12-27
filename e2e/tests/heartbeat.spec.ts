import { randomUUID } from "node:crypto";
import { expect, test } from "../support/fixtures.ts";
import { healthyRepo, labels, seedRepo } from "../support/fake-host.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { startService } from "../support/service.ts";
import { issue, issues, script, send, statusComments, thread, waitForState } from "../support/threads.ts";

const quick = { TIMING_WORK_POLL_MS: "200", TIMING_WORK_LEASE_SECONDS: "5" };

test("an agent that hangs without progress loses its lease, is taken over, and hanging again crashes the thread until a mention retries it", async ({
  page,
}) => {
  const service = await startService({ env: quick });
  try {
    await seedRepo(service, healthyRepo);
    const body = `@chaudiere-bot add it${script({ hang: { implementer: { times: 2, key: randomUUID() } } })}`;
    await send(service, issueOpened(1, "Feature", body));
    await waitForState(page, service, 1, "crashed", "implementer");
    await expect(issue(page, 1).locator('[data-step="implementer"]')).toHaveCount(2);
    await expect(thread(page, 1)).toHaveAttribute("title", "the implementer step stopped making progress twice in a row");
    await expect.poll(() => labels(service, "acme/app#1")).toEqual(["chaudiere: stuck"]);
    await expect(async () => {
      await issues(page, service);
      await expect(statusComments(page, 1)).toContainText("Why: the implementer step stopped making progress twice in a row", {
        timeout: 500,
      });
    }).toPass();

    await send(service, issueComment(1, "Feature", 10, "@chaudiere-bot try again", { issueBody: body }));
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    await expect.poll(() => labels(service, "acme/app#1")).toEqual(["chaudiere: needs review"]);
  } finally {
    await service.stop();
  }
});

test("a Claude request that goes silent is cut before the lease runs out, and the agent carries on in the same step", async ({ page }) => {
  const service = await startService({ env: { TIMING_WORK_POLL_MS: "200", TIMING_WORK_LEASE_SECONDS: "12", TIMING_CLAUDE_SILENCE_SECONDS: "3" } });
  try {
    await seedRepo(service, healthyRepo);
    const stall = script({ stall: { implementer: ["before answering", "halfway"] } });
    await send(service, issueOpened(1, "Feature", `@chaudiere-bot add it${stall}`));
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    await expect(issue(page, 1).locator('[data-step="implementer"]')).toHaveCount(1);
  } finally {
    await service.stop();
  }
});

test("an agent that keeps talking to Claude through a long run keeps its lease", async ({ page }) => {
  const service = await startService({ env: quick });
  try {
    await seedRepo(service, healthyRepo);
    const slow = script({ slow: { implementer: { port: service.port, ms: 6_000 } } });
    await send(service, issueOpened(1, "Feature", `@chaudiere-bot add it${slow}`));
    await waitForState(page, service, 1, "running", "implementer");
    await waitForState(page, service, 1, "waiting_on_user", "merge");
    await expect(issue(page, 1).locator('[data-step="implementer"]')).toHaveCount(1);
  } finally {
    await service.stop();
  }
});
