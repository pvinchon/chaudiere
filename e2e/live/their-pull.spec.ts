import { expect, test } from "./fixtures.ts";
import { putFiles } from "./app.ts";
import { branchWithFile, commentOn, createRepo, deleteRepo, fileOn, openPull, pullBody, pullCommits, putOnBranch } from "./github.ts";
import { repoName } from "./run.ts";
import { app } from "./seed.ts";
import { settled } from "./threads.ts";
import { liveService } from "./tunnel.ts";

test("asked on a human's PR, Claude's commits go on top of theirs, and main is merged in when it conflicts, without rewriting them", async ({ page }) => {
  test.setTimeout(30 * 60_000);
  const org = process.env.TEST_ORG;
  const bot = process.env.GITHUB_APP_SLUG;
  const repo = repoName("theirs");
  await createRepo(repo);
  await putFiles(repo, app);
  const theirs = await branchWithFile(repo, "their-greeting", "greet.sh", '#!/bin/sh\necho "Hi"\n');
  const pull = await openPull(repo, "their-greeting", "Add a greeting script", "Their description.");
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    await commentOn(
      repo,
      pull.number,
      `@${bot} Please make \`greet.sh\` print \`Hi, <name>!\` when given a name as its first argument, and add a shell test under \`tests/\`. Go ahead without questions.`,
    );
    const id = `${org}/${repo}#${pull.number}`;
    for (let answers = 0; answers < 3; answers++) {
      const thread = await settled(page, service.url, id, (state) => state === "waiting_on_user", 20 * 60_000, "pulls");
      if ((await thread.getAttribute("data-stage")) === "merge") break;
      await commentOn(repo, pull.number, "Yes, go ahead exactly as described.");
      await page.waitForTimeout(10_000);
    }
    expect(await pullBody(repo, pull.number)).toMatch(/^Their description\.\n\n<!-- chaudiere:description -->\n## What and why[\s\S]*<!-- \/chaudiere:description -->$/);
    const listed = await pullCommits(repo, pull.number);
    expect(listed[0].sha).toBe(theirs);
    expect(listed.length).toBeGreaterThanOrEqual(3);
    expect(listed.at(-1)?.commit.message).toBe(`Implement #${pull.number}`);
    await page.goto(`${pull.html_url}/commits`);

    await putOnBranch(repo, "main", "greet.sh", '#!/bin/sh\nset -e\necho "Hi"\n', "The same greeting, stopping on errors");
    await expect(async () => {
      const after = await pullCommits(repo, pull.number);
      expect(after.at(-1)?.commit.message).toMatch(/^Merge /);
      expect(after[0].sha).toBe(theirs);
    }).toPass({ timeout: 20 * 60_000, intervals: [15_000] });
    const merged = await fileOn(repo, "their-greeting", "greet.sh");
    expect(merged).toContain("set -e");
    expect(merged).toContain("$");
    expect(merged).not.toContain("<<<<<<<");
    await page.goto(`${pull.html_url}/commits`);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
