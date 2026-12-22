import { expect, test } from "../support/fixtures.ts";
import { randomBytes } from "node:crypto";
import { databaseFor, repoPrefixFor } from "../support/builder.ts";
import { root, startService } from "../support/service.ts";

test("the main checkout and worktrees get their own database and repo prefix", () => {
  const [main] = root.split("/.claude/worktrees/");
  const worktree = `${main}/.claude/worktrees/fix-login-1a2b3c`;
  expect(databaseFor(main)).toBe("chaudiere");
  expect(databaseFor(worktree)).toBe("chaudiere_fix_login_1a2b3c");
  expect(repoPrefixFor(main)).toMatch(/^t-[0-9a-f]{6}-$/);
  expect(repoPrefixFor(worktree)).not.toBe(repoPrefixFor(main));
});

test("two copies run side by side from two worktrees", async ({ page }) => {
  const run = randomBytes(3).toString("hex");
  const worktrees = ["one", "two"].map((name) => `${root}/.claude/worktrees/e2e-${run}-${name}`);
  const copies = await Promise.all(worktrees.map((worktree) => startService({ database: databaseFor(worktree) })));
  try {
    expect(new Set(copies.map((copy) => copy.port)).size).toBe(2);
    expect(new Set(copies.map((copy) => copy.database)).size).toBe(2);
    expect(new Set(worktrees.map(repoPrefixFor)).size).toBe(2);
    for (const copy of copies) {
      await page.goto(copy.url);
      await expect(page.getByRole("heading", { name: "Threads" })).toBeVisible();
    }
    const health = await Promise.all(copies.map((copy) => fetch(`${copy.url}/health`).then((r) => r.status)));
    expect(health).toEqual([200, 200]);
  } finally {
    await Promise.all(copies.map((copy) => copy.stop()));
  }
});
