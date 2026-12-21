import { expect, test } from "../support/fixtures.ts";
import { humanPull, pulls } from "../support/fake-host.ts";
import { issueComment, issueOpened, pullRequestOpened } from "../support/github-payloads.ts";
import { script, send, issue, waitForState, summaries } from "../support/threads.ts";

const section = (text: string) => `<!-- chaudiere:description -->\n${text}\n<!-- /chaudiere:description -->`;
const described = "## What and why\n\nThe fake describer read the diff.";

test("the bot's PR opens as a draft, and once the implementation is approved the describer writes its description and marks it ready", async ({
  page,
  service,
}) => {
  const slow = script({ slow: { implementation_reviewer: { port: service.port, ms: 3_000 } } });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${slow}`));
  await waitForState(page, service, 1, "running", "implementation_reviewer");
  const [draft] = await pulls(service);
  expect(draft).toMatchObject({ draft: true, body: section("Part of #1.") });

  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  expect(pull).toMatchObject({ draft: false, body: section(`Part of #1.\n\n${described}`) });
  await expect(issue(page, 1).locator("[data-step]").last()).toHaveText("describer");
  expect((await summaries(page, 1)).at(-1)).toBe(`**Description**: written on #${pull.number}.`);
});

test("steering on the PR rewrites the bot's section in place", async ({ page, service }) => {
  const steps = script({ describer: [{ description: "First." }, { description: "Second." }] });
  await send(service, issueOpened(1, "Add the feature", `@chaudiere-bot add the feature file${steps}`));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  expect(pull.body).toBe(section("Part of #1.\n\nFirst."));

  await send(service, issueComment(pull.number, pull.title, 70, "@chaudiere-bot also handle the empty case", { onPullRequest: true }));
  await expect.poll(async () => (await pulls(service))[0].body, { timeout: 30_000 }).toBe(section("Part of #1.\n\nSecond."));
});

test("on someone else's PR the bot's section is appended after their description, and the PR's draft status is left alone", async ({
  page,
  service,
}) => {
  const number = await humanPull(service, "their-feature", "Their feature", { "src/theirs.txt": "theirs\n" });
  await send(service, pullRequestOpened(number, "Their feature"));
  const steps = script({ interviewer: [{ action: "start", comment: "Adding the tests." }] });
  await send(service, issueComment(number, "Their feature", 80, `@chaudiere-bot add tests${steps}`, { onPullRequest: true }));
  await waitForState(page, service, number, "waiting_on_user", "merge", "pulls");

  const [pull] = await pulls(service);
  expect(pull).toMatchObject({ draft: false, body: `Their description.\n\n${section(described)}` });
});
