import { expect, test } from "../support/fixtures.ts";
import { reactions } from "../support/fake-host.ts";
import { deliver, issueComment, issueOpened, stranger } from "../support/github-payloads.ts";
import { WEBHOOK_SECRET } from "../support/service.ts";
import { botComments, script, send, thread, waitForState } from "../support/threads.ts";

const asks = script({ interviewer: [{ action: "ask", comment: "Which colour?" }] });

test("a mention gets 👀 on the issue before any agent replies", async ({ page, service }) => {
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  expect(await reactions(service)).toEqual(["acme/app#1"]);
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await expect(botComments(page, 1)).toHaveCount(1);
});

test("a writer's later comment on an open thread gets 👀, without a mention", async ({ page, service }) => {
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await send(service, issueComment(1, "Theme", 10, "Blue."));
  expect(await reactions(service)).toEqual(["acme/app#1", "github:10"]);
});

test("posts the bot will not read get no 👀", async ({ page, service }) => {
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await send(service, issueComment(1, "Theme", 10, "@chaudiere-bot me too", { author: stranger }));
  await send(service, issueOpened(2, "Unrelated", "No mention here"));
  await send(service, issueComment(2, "Unrelated", 11, "Still no mention"));
  expect(await reactions(service)).toEqual(["acme/app#1"]);
});

test("the same webhook delivered twice adds 👀 once", async ({ service }) => {
  const mention = issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`);
  const first = await deliver(service.webhookUrl, WEBHOOK_SECRET, mention);
  const second = await deliver(service.webhookUrl, WEBHOOK_SECRET, mention, first.delivery);
  expect([first.text, second.text]).toEqual(["stored", "duplicate"]);
  expect(await reactions(service)).toEqual(["acme/app#1"]);
});

test("a post on a paused thread gets no 👀, since nothing will read it until an admin acts", async ({ page, service }) => {
  await send(service, issueOpened(1, "Theme", `@chaudiere-bot add a theme${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused");
  await send(service, issueComment(1, "Theme", 10, "Blue."));
  expect(await reactions(service)).toEqual(["acme/app#1"]);
});
