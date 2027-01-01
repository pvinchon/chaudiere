import { once } from "node:events";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import {
  breakCall,
  commits,
  deliveries,
  failCi,
  healthyRepo,
  missDelivery,
  pulls,
  reactions,
  seedRepo,
  sha,
} from "../support/fake-host.ts";
import { expect, test as base } from "../support/fixtures.ts";
import {
  checkSuite,
  issueClosed,
  issueComment,
  issueOpened,
  pullRequestMerged,
  stranger,
  updatedAt,
} from "../support/github-payloads.ts";
import { type Service, startService } from "../support/service.ts";
import { issue, issues, script, send, thread, waitForState } from "../support/threads.ts";

const test = base.extend<{ tunnel: { url: string; host: string } }>({
  tunnel: async ({}, use) => {
    const tunnel = { url: "", host: "first.trycloudflare.com" };
    const server = createServer((_, response) => response.end(JSON.stringify({ hostname: tunnel.host }))).listen(0, "127.0.0.1");
    await once(server, "listening");
    tunnel.url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    await use(tunnel);
    server.close();
  },
});

const fixes = (service: Service, branch: string) =>
  commits(service, `main..${branch}`).filter((message) => message.startsWith("Fix CI")).length;

const resent = async (service: Service) => (await deliveries(service)).filter((attempt) => attempt.redelivery);

const EARLIER = new Date("2026-01-02T03:04:05Z");
const LATER = new Date("2026-01-02T03:05:05Z");

test("a starting service gets the answer, CI failure, merge and mention it missed, once", async ({ page, service, tunnel }) => {
  const asks = script({
    interviewer: [
      { action: "ask", comment: "Which colour?" },
      { action: "start", comment: "Blue it is." },
    ],
  });
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await send(service, issueOpened(2, "Feature", "@chaudiere-bot add it"));
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  await send(service, issueOpened(3, "Other feature", "@chaudiere-bot add it"));
  await waitForState(page, service, 3, "waiting_on_user", "merge");

  await failCi(service, "chaudiere/3", "error: src/ci-ok.txt is missing");
  await missDelivery(service, issueComment(1, "Theme", 10, "Blue"));
  await missDelivery(service, checkSuite("chaudiere/3", "failure", sha(service, "chaudiere/3")));
  await missDelivery(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await missDelivery(service, issueOpened(4, "Missed", "@chaudiere-bot add this too"));
  await service.kill("SIGTERM");

  const restarted = await startService({ join: service, env: { TUNNEL: tunnel.url } });
  try {
    await waitForState(page, restarted, 1, "waiting_on_user", "merge");
    await waitForState(page, restarted, 2, "done");
    await expect.poll(() => fixes(service, "chaudiere/3"), { timeout: 30_000 }).toBe(1);
    await waitForState(page, restarted, 3, "waiting_on_user", "merge");
    await waitForState(page, restarted, 4, "waiting_on_user", "merge");
    expect((await reactions(restarted)).sort()).toEqual(["acme/app#4", "github:10"]);
    expect((await resent(restarted)).map((attempt) => attempt.status)).toEqual([200, 200, 200, 200]);
  } finally {
    await restarted.stop();
  }
});

test("a webhook that could not be handled is refused, and handled when it is sent again", async ({ page, tunnel }) => {
  const service = await startService({ env: { TUNNEL: tunnel.url, TIMING_REDELIVER_MS: "500" } });
  try {
    await seedRepo(service, healthyRepo);
    const mention = issueOpened(1, "From outside", "@chaudiere-bot add it", stranger);
    await breakCall(service, "can_steer");
    const failed = await send(service, mention);
    expect(failed.status).toBe(500);
    await issues(page, service);
    await expect(issue(page, 1)).toHaveCount(0);

    const broken = { event: "issues", payload: { action: "opened", issue: {} } };
    await missDelivery(service, broken, { status: 400 });
    await missDelivery(service, mention, { status: failed.status, delivery: failed.delivery });
    await expect.poll(async () => (await resent(service)).length).toBe(1);
    await issues(page, service);
    await expect(issue(page, 1)).toHaveCount(1);

    await page.waitForTimeout(1_500);
    expect((await resent(service)).map(({ delivery, status }) => ({ delivery, status }))).toEqual([
      { delivery: failed.delivery, status: 200 },
    ]);
  } finally {
    await service.stop();
  }
});

test("webhooks sent to an address the tunnel no longer has are asked for at its new one", async ({ page, tunnel }) => {
  const service = await startService({ env: { TUNNEL: tunnel.url } });
  const webhook = async () => (await fetch(`${service.url}/_fake/webhook`)).json();
  try {
    await seedRepo(service, healthyRepo);
    await expect.poll(webhook).toBe("https://first.trycloudflare.com/webhooks/github");
    await missDelivery(service, issueOpened(1, "Feature", "@chaudiere-bot add it"));
    tunnel.host = "second.trycloudflare.com";
    await expect.poll(webhook, { timeout: 15_000 }).toBe("https://second.trycloudflare.com/webhooks/github");
    await waitForState(page, service, 1, "waiting_on_user", "merge");
  } finally {
    await service.stop();
  }
});

test("a webhook older than what is stored does not reopen, restart, cancel or fail anything", async ({ page, service }) => {
  await send(service, updatedAt(issueClosed(1, "Never mind"), LATER));
  await send(service, updatedAt(issueOpened(1, "Never mind", "@chaudiere-bot add it"), EARLIER));
  await issues(page, service);
  await expect(issue(page, 1)).toHaveCount(1);
  await expect(thread(page, 1)).toHaveCount(0);
  await page.goto(`${service.url}/issues`);
  await expect(issue(page, 1)).toHaveCount(0);

  await send(service, updatedAt(issueOpened(2, "Feature", "@chaudiere-bot add it"), LATER));
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  await send(service, updatedAt(issueClosed(2, "Feature"), EARLIER));
  const head = sha(service, "chaudiere/2");
  await send(service, updatedAt(checkSuite("chaudiere/2", "success", head), LATER));
  await send(service, updatedAt(checkSuite("chaudiere/2", "failure", head), EARLIER));
  await page.waitForTimeout(1_000);
  await waitForState(page, service, 2, "waiting_on_user", "merge");
  expect(fixes(service, "chaudiere/2")).toBe(0);
});
