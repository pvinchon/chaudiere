import { expect, test } from "@playwright/test";
import { startService } from "../support/service.ts";
import { putFiles } from "./app.ts";
import { createRepo, deleteRepo } from "./github.ts";
import { repoName } from "./run.ts";

const WORKFLOW = `name: CI
on: workflow_dispatch
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: "true"
`;

test("the health page shows a ready repo and lists what a bare one misses", async ({ page }) => {
  const ready = repoName("ready");
  const bare = repoName("bare");
  const org = process.env.TEST_ORG;
  await createRepo(ready);
  await createRepo(bare);
  const service = await startService({ env: { CODE_HOST: "github" } });
  try {
    await putFiles(ready, { "mise.toml": '[tools]\nnode = "26"\n', ".github/workflows/ci.yml": WORKFLOW });

    await page.goto(`https://github.com/${org}/${ready}`);
    await page.goto(`${service.url}/repos`);

    const readyRow = page.locator(`[data-repo="${org}/${ready}"]`);
    await expect(readyRow).toContainText("Ready");
    await expect(readyRow).not.toContainText("Missing");

    const bareRow = page.locator(`[data-repo="${org}/${bare}"]`);
    await expect(bareRow).toContainText("Missing mise config");
    await expect(bareRow).toContainText("Missing CI");
  } finally {
    await service.stop();
    await deleteRepo(ready);
    await deleteRepo(bare);
  }
});
