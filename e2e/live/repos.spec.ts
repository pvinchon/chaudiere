import { expect, test } from "@playwright/test";
import { randomBytes } from "node:crypto";
import { createRepo, deleteRepo, repoExists } from "./github.ts";
import { prefix, repoName, runId } from "./run.ts";
import { sweep } from "./sweeper.ts";

const gone = (name: string) => expect.poll(() => repoExists(name), { timeout: 15_000 }).toBe(false);

test("a repo is created in the test org and deleted afterwards", async ({ page }) => {
  const name = repoName("hello");
  const repo = await createRepo(name);
  try {
    await page.goto(repo.html_url);
    await expect(page.getByRole("heading", { name: "README" }).or(page.getByText(name).first())).toBeVisible();
  } finally {
    await deleteRepo(name);
  }
  await gone(name);
});

test("the sweeper removes this builder's leftovers and leaves other builders' repos alone", async () => {
  let other = prefix;
  while (other === prefix) other = `t-${randomBytes(3).toString("hex")}-`;
  const mine = repoName("leftover");
  const theirs = `${other}${runId}-other`;
  await createRepo(mine);
  await createRepo(theirs);
  try {
    const swept = await sweep(prefix, 0);
    expect(swept).toContain(mine);
    expect(swept).not.toContain(theirs);
    await gone(mine);
    expect(await repoExists(theirs)).toBe(true);
  } finally {
    await deleteRepo(mine);
    await deleteRepo(theirs);
  }
});
