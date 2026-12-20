import { expect, test } from "@playwright/test";
import { putFiles } from "./app.ts";
import { checkConclusions, commentOn, createRepo, deleteRepo, openIssue, pullCommits, pulls, statuses } from "./github.ts";
import { repoName } from "./run.ts";
import { settled } from "./threads.ts";
import { liveService } from "./tunnel.ts";

const WORKFLOW = `name: CI
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: sh ci.sh
`;

const CI = `set -e
for test in tests/*.sh; do sh "$test"; done
grep -qx green build-colour.txt || { echo "CI needs a file build-colour.txt at the repo root holding the single word: green"; exit 1; }
`;

test("CI failing on the bot's PR is fixed from the GitHub Actions logs until it is green", async ({ page }) => {
  test.setTimeout(40 * 60_000);
  const org = process.env.TEST_ORG;
  const bot = process.env.GITHUB_APP_SLUG;
  const repo = repoName("ci");
  await createRepo(repo);
  await putFiles(repo, { "mise.toml": "[tools]\n", ".github/workflows/ci.yml": WORKFLOW, "ci.sh": CI });
  const { service, stop } = await liveService({
    AGENT_COMMAND: "claude",
    ANTHROPIC_UPSTREAM: "https://api.anthropic.com",
    CLAUDE_CODE_OAUTH_TOKEN: process.env.CLAUDE_CODE_OAUTH_TOKEN ?? "",
  });
  try {
    const issue = await openIssue(
      repo,
      "Add a hello script",
      `@${bot} Add an executable shell script \`hello.sh\` at the repo root that prints exactly \`Hello, Chaudiere!\`, with a shell test under \`tests/\`. Change nothing else; please go ahead without questions.`,
    );
    const id = `${org}/${repo}#${issue.number}`;
    for (let answers = 0; answers < 3; answers++) {
      const thread = await settled(page, service.url, id, (state) => state === "waiting_on_user", 20 * 60_000);
      if ((await thread.getAttribute("data-stage")) === "merge") break;
      await commentOn(repo, issue.number, "Yes, go ahead exactly as described.");
      await page.waitForTimeout(10_000);
    }
    const [pull] = await pulls(repo);
    await expect(async () => {
      const messages = (await pullCommits(repo, pull.number)).map((c) => c.commit.message);
      expect(messages).toContain(`Fix CI for #${issue.number}`);
    }).toPass({ timeout: 15 * 60_000, intervals: [15_000] });
    await settled(page, service.url, id, (state, stage) => state === "waiting_on_user" && stage === "merge");
    await expect(async () => {
      const [status] = await statuses(repo, pull.number);
      expect(status.body).toContain("Latest: **CI fix**");
    }).toPass({ timeout: 60_000, intervals: [3_000] });

    await expect(async () => {
      const conclusions = await checkConclusions(repo, pull.head.ref);
      expect(conclusions.length).toBeGreaterThan(0);
      expect(conclusions.every((conclusion) => conclusion === "success")).toBe(true);
    }).toPass({ timeout: 10 * 60_000, intervals: [15_000] });
    await page.goto(`${pull.html_url}/checks`);
    await page.goto(pull.html_url);
  } finally {
    await stop();
    await deleteRepo(repo);
  }
});
