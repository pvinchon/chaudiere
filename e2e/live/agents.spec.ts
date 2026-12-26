import { expect, test } from "./fixtures.ts";
import { putFiles } from "./app.ts";
import { addLabel, botReplies, branchWithFile, closeIssue, commentOn, createRepo, deleteRepo, labels, openIssue, openPull, reactions, statuses } from "./github.ts";
import { repoName } from "./run.ts";
import { app, backlog } from "./seed.ts";
import { settled } from "./threads.ts";
import { liveService } from "./tunnel.ts";

const org = process.env.TEST_ORG;
const bot = process.env.GITHUB_APP_SLUG;

test("mentioning the bot on GitHub gets the interviewer's reply from Claude, on the subscription, and one state label that is put back when changed by hand", async ({ page }) => {
  test.setTimeout(8 * 60_000);
  const repo = repoName("agent");
  await createRepo(repo);
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(repo, backlog.greetingPage.title, `@${bot} ${backlog.greetingPage.body}`);
    await expect(async () => {
      expect((await botReplies(repo, issue.number)).length).toBeGreaterThanOrEqual(1);
    }).toPass({ timeout: 5 * 60_000, intervals: [5_000] });
    expect(await reactions(repo, issue.number)).toContainEqual(
      expect.objectContaining({ content: "eyes", user: expect.objectContaining({ login: `${bot}[bot]` }) }),
    );
    const prefix = `${bot?.replace(/-bot$/, "")}: `;
    const state = async () => (await labels(repo, issue.number)).filter((name) => name.startsWith(prefix));
    const waiting = [`${prefix}needs interview`];
    await expect.poll(state, { timeout: 60_000, intervals: [3_000] }).toEqual(waiting);
    await addLabel(repo, issue.number, `${prefix}done`);
    await expect.poll(state, { timeout: 60_000, intervals: [3_000] }).toEqual(waiting);
    const [reply] = await botReplies(repo, issue.number);
    expect(reply.body.length).toBeGreaterThan(20);
    await expect
      .poll(async () => (await statuses(repo, issue.number)).length, { timeout: 60_000, intervals: [3_000] })
      .toBe(1);
    await page.goto(`${service.url}/issues?status=all`);
    const thread = page.locator(`[data-issue="${org}/${repo}#${issue.number}"]`).locator("[data-thread]");
    expect(await thread.getAttribute("data-state"), `${await thread.getAttribute("title")}`).not.toBe("crashed");
    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});

test("Claude finds in the repo what the issue leaves out, instead of asking for it", async ({ page }) => {
  test.setTimeout(8 * 60_000);
  const repo = repoName("reads");
  await createRepo(repo);
  await putFiles(repo, { ...app, "docs/brand.md": "# Brand\n\nOur slogan is `Warm sap, slow fire`.\n" });
  const { stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(repo, "Add a slogan script", `@${bot} Add \`slogan.sh\` at the repo root, printing our slogan, with a shell test under \`tests/\`.`);
    await expect
      .poll(async () => (await botReplies(repo, issue.number)).length, { timeout: 5 * 60_000, intervals: [5_000] })
      .toBeGreaterThanOrEqual(1);
    const [reply] = await botReplies(repo, issue.number);
    expect(reply.body).toContain("Warm sap, slow fire");
    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});

test("Claude uses what a past issue agreed instead of asking again, and asks before starting work an open pull request already covers", async ({ page }) => {
  test.setTimeout(10 * 60_000);
  const repo = repoName("recalls");
  await createRepo(repo);
  await putFiles(repo, app);
  const past = await openIssue(repo, "Which words should our scripts greet people with?", "We need one house greeting.");
  await commentOn(repo, past.number, "Decided: the house greeting is `Ahoy, shipmate!`, in every script.");
  await closeIssue(repo, past.number);
  await branchWithFile(repo, "farewell", "farewell.sh", '#!/bin/sh\necho "Farewell!"\n');
  const open = await openPull(repo, "farewell", "Add farewell.sh", "Adds `farewell.sh` at the repo root, printing `Farewell!`.");
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const recalls = await openIssue(repo, "Add a greeting script", `@${bot} Add \`greet.sh\` at the repo root, printing our house greeting, with a shell test under \`tests/\`.`);
    const overlaps = await openIssue(repo, "Add a farewell script", `@${bot} Add \`farewell.sh\` at the repo root, printing exactly \`Farewell!\`, with a shell test under \`tests/\`.`);
    const firstReply = async (number: number) => {
      await expect
        .poll(async () => (await botReplies(repo, number)).length, { timeout: 5 * 60_000, intervals: [5_000] })
        .toBeGreaterThanOrEqual(1);
      return (await botReplies(repo, number))[0].body;
    };
    const recalled = await firstReply(recalls.number);
    expect(recalled).toContain("Ahoy, shipmate!");
    expect(recalled).toMatch(new RegExp(`(#|/issues/)${past.number}\\b`));
    expect(await firstReply(overlaps.number)).toMatch(new RegExp(`(#|/pull/)${open.number}\\b`));
    const thread = await settled(page, service.url, `${org}/${repo}#${overlaps.number}`, (state) => state === "waiting_on_user");
    expect(await thread.getAttribute("data-stage")).toBe("interviewer");
    await page.goto(`https://github.com/${org}/${repo}/issues/${overlaps.number}`);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});

test("Claude suggests for a new public repo what a similar public repo does, and never mentions the private one", async ({ page }) => {
  test.setTimeout(10 * 60_000);
  const [repo, sibling, hidden] = [repoName("fresh"), repoName("weather-cli"), repoName("tides-cli")];
  const { stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    await createRepo(sibling, { description: "Command line tool that prints the weather forecast" });
    await putFiles(sibling, {
      "README.md": "# Weather\n\nA command line tool in Lua. Commands live in `commands/`, one file each, and `main.lua` dispatches to them.\n",
      "main.lua": 'local command = require("commands." .. (arg[1] or "today"))\nprint(command.run())\n',
      "commands/today.lua": 'return { run = function() return "Sunny" end }\n',
    });
    await createRepo(hidden, { description: "Command line tool that prints the tides", isPrivate: true });
    await putFiles(hidden, { "README.md": "# Tides\n\nA command line tool in Fortran.\n" });
    await createRepo(repo, { description: "Command line tool that prints the moon phase" });
    const issue = await openIssue(repo, "Start the moon phase tool", `@${bot} This repo is new. Set up a command line tool that prints today's moon phase. Build it the way we build our other command line tools, such as the weather and tides ones.`);
    await expect
      .poll(async () => (await botReplies(repo, issue.number)).length, { timeout: 5 * 60_000, intervals: [5_000] })
      .toBeGreaterThanOrEqual(1);
    const [reply] = await botReplies(repo, issue.number);
    expect(reply.body).toContain("Lua");
    expect(reply.body).toContain(`${org}/${sibling}`);
    expect(reply.body).not.toContain(hidden);
    expect(reply.body).not.toContain("Fortran");
    await page.goto(`https://github.com/${org}/${repo}/issues/${issue.number}`);
  } finally {
    await stop();
    for (const name of [repo, sibling, hidden]) await deleteRepo(name);
  }
});
