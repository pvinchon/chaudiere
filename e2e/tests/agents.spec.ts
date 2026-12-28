import { expect, test } from "../support/fixtures.ts";
import { bot, issueComment, issueOpened, stranger } from "../support/github-payloads.ts";
import { healthyRepo, seedRepo } from "../support/fake-host.ts";
import { ANTHROPIC_KEY, startService } from "../support/service.ts";
import { botComments, script, send, thread, issue, issues, waitForState } from "../support/threads.ts";

const asks = script({ interviewer: [{ action: "ask", comment: "Which pages? 1 question left." }] });
const longerThanAnyArgument = "filler line\n".repeat(100_000);

test("mentioning the bot gets a reply and the thread shows on the dashboard", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add dark mode", "@chaudiere-bot can you take this?"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await expect(botComments(page, 1).first()).toContainText("Fake agent on claude-sonnet-5-5, turn 1 of this session.");
});

test("an issue without a mention gets no reply", async ({ page, service }) => {
  await send(service, issueOpened(2, "Quiet", "Nobody is called here"));
  await send(service, issueComment(2, "Quiet", 20, "Still no `@chaudiere-bot` call"));
  await issues(page, service);
  await expect(issue(page, 2)).toContainText("Still no");
  await expect(thread(page, 2)).toHaveCount(0);
});

test("the bot's own reply does not start another run", async ({ page, service }) => {
  await send(service, issueOpened(3, "Loop", `@chaudiere-bot hello${asks}`));
  await waitForState(page, service, 3, "waiting_on_user");
  const steps = await thread(page, 3).getAttribute("data-steps");
  await send(service, issueComment(3, "Loop", 30, "Echoing @chaudiere-bot hello", { author: bot }));
  await issues(page, service);
  await expect(issue(page, 3).locator('[data-comment="github:30"]')).toBeVisible();
  await expect(thread(page, 3)).toHaveAttribute("data-state", "waiting_on_user");
  await expect(thread(page, 3)).toHaveAttribute("data-steps", steps ?? "");
});

test("the agent's environment holds no service secrets", async ({ page, service }) => {
  await send(service, issueOpened(4, "Secrets", "@chaudiere-bot what can you see?"));
  await waitForState(page, service, 4, "waiting_on_user", "merge");
  const reply = await botComments(page, 4).first().innerText();
  const addedByMacOs = (name: string) => name.startsWith("__CF_");
  const names = (reply.match(/Environment: (.*)\./)?.[1].split(", ") ?? []).filter((name) => !addedByMacOs(name));
  expect(names.sort()).toEqual(["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "HOME", "PATH"]);
  const agentKey = service.upstream[0]["x-fake-agent-token"];
  expect(agentKey).toBeTruthy();
  expect(agentKey).not.toBe(ANTHROPIC_KEY);
  expect(service.upstream[0]["x-api-key"]).toBe(ANTHROPIC_KEY);
});

test("a mention from someone without write access gets no reply", async ({ page, service }) => {
  await send(service, issueOpened(5, "Drive-by", "@chaudiere-bot do my homework", stranger));
  await issues(page, service);
  await expect(issue(page, 5)).toContainText("Drive-by");
  await expect(thread(page, 5)).toHaveCount(0);
});

test("the proxy refuses a thread's token once the thread has stopped running", async ({ page, service }) => {
  await send(service, issueOpened(6, "Token", `@chaudiere-bot hi${asks}`));
  await waitForState(page, service, 6, "waiting_on_user");
  const calls = service.upstream.length;
  const token = String(service.upstream[0]["x-fake-agent-token"]);
  const response = await fetch(`${service.proxyUrl}/v1/messages`, {
    method: "POST",
    headers: { "x-api-key": token, "content-type": "application/json" },
    body: "{}",
  });
  expect(response.status).toBe(401);
  expect(service.upstream).toHaveLength(calls);
});

test("an answer resumes the agent's session", async ({ page, service }) => {
  await send(service, issueOpened(7, "Follow-up", `@chaudiere-bot first${asks}`));
  await waitForState(page, service, 7, "waiting_on_user");
  await send(service, issueComment(7, "Follow-up", 70, "Only the settings page"));
  await waitForState(page, service, 7, "waiting_on_user", "merge");
  await expect(botComments(page, 7).nth(1)).toContainText("turn 2 of this session");
});

test("a message too long for a command line reaches the agent whole", async ({ page, service }) => {
  await send(service, issueOpened(9, "Long", `@chaudiere-bot hi\n${longerThanAnyArgument}${asks}`));
  await waitForState(page, service, 9, "waiting_on_user", "interviewer");
  await expect(botComments(page, 9).first()).toContainText("Which pages? 1 question left.");
});

test("an agent that quits before reading its whole message gives its own error", async ({ page, service }) => {
  await send(service, issueOpened(10, "Quits", `@chaudiere-bot fake-quit\n${longerThanAnyArgument}`));
  await waitForState(page, service, 10, "crashed", "interviewer");
  await expect(botComments(page, 10).last()).toContainText("the fake agent quit before reading everything");
});

test("with a subscription token the proxy signs requests with it instead of the API key", async ({ page }) => {
  const service = await startService({ env: { CLAUDE_CODE_OAUTH_TOKEN: "e2e-subscription-token" } });
  try {
    await seedRepo(service, healthyRepo);
    await send(service, issueOpened(8, "Subscription", "@chaudiere-bot hi"));
    await waitForState(page, service, 8, "waiting_on_user", "merge");
    const [request] = service.upstream;
    expect(request.authorization).toBe("Bearer e2e-subscription-token");
    expect(request["x-api-key"]).toBeUndefined();
    expect(request["anthropic-beta"]).toContain("oauth-2025-04-20");
  } finally {
    await service.stop();
  }
});
