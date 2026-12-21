import { expect, test } from "../support/fixtures.ts";
import { commits, humanPull, isAncestor, merge, pulls, push, sha } from "../support/fake-host.ts";
import { checkSuite, issueComment, issueOpened, pullRequestMerged, pullRequestOpened } from "../support/github-payloads.ts";
import { botComments, send, waitForState, summaries } from "../support/threads.ts";

test("when main moves ahead with a conflict, the bot rebases its own PR and it merges cleanly again", async ({
  page,
  service,
}) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);

  await push(service, "main", { "src/feature.txt": "someone else's feature\n" });
  await send(service, checkSuite("main", "success"));
  await expect.poll(() => isAncestor(service, "main", "chaudiere/1")).toBe(true);
  await waitForState(page, service, 1, "waiting_on_user", "merge");

  expect(commits(service, "main..chaudiere/1")).toEqual(["Implement #1", "Add tests for #1"]);
  expect((await summaries(page, 1)).at(-1)).toContain("**Rebased on main**");
});

test("on a human's PR the bot was asked to help with, it merges main in without rewriting their commits", async ({
  page,
  service,
}) => {
  const number = await humanPull(service, "their-feature", "Their feature", { "src/theirs.txt": "theirs\n" });
  await send(service, pullRequestOpened(number, "Their feature"));
  await send(service, issueComment(number, "Their feature", 90, "@chaudiere-bot add tests", { onPullRequest: true }));
  await waitForState(page, service, number, "waiting_on_user", "merge", "pulls");
  const before = sha(service, "their-feature");

  await push(service, "main", { "src/theirs.txt": "main's version\n" });
  await send(service, checkSuite("main", "success"));
  await expect.poll(() => isAncestor(service, "main", "their-feature")).toBe(true);
  await waitForState(page, service, number, "waiting_on_user", "merge", "pulls");

  expect(isAncestor(service, before, "their-feature")).toBe(true);
  expect(commits(service, "main..their-feature")[0]).toBe("Merge remote-tracking branch 'origin/main' into their-feature");
  expect((await summaries(page, number)).at(-1)).toContain("**Merged on main**");
});

test("a human's PR the bot was never asked about is left alone when main moves", async ({ page, service }) => {
  const number = await humanPull(service, "their-feature", "Their feature", { "src/theirs.txt": "theirs\n" });
  await send(service, pullRequestOpened(number, "Their feature"));
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const before = sha(service, "their-feature");

  const [, ours] = await pulls(service);
  await merge(service, ours.number);
  await push(service, "main", { "src/theirs.txt": "main's version\n" });
  await send(service, pullRequestMerged(ours.number, ours.title, ours.head));
  await send(service, checkSuite("main", "success"));
  await waitForState(page, service, 1, "done");
  expect(sha(service, "their-feature")).toBe(before);
});
