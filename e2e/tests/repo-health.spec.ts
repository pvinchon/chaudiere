import { expect, test } from "../support/fixtures.ts";

test("the health page shows which repos are ready and what the others miss", async ({ page, service }) => {
  const seed = (repo: { owner: string; name: string; paths: string[] }) =>
    fetch(`${service.url}/_fake/repos`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(repo),
    });
  await seed({ owner: "acme", name: "ready", paths: ["mise.toml", ".github/workflows/ci.yml", "src/lib.rs"] });
  await seed({ owner: "acme", name: "bare", paths: ["README.md"] });

  await page.goto(service.url);
  await page.getByRole("link", { name: "Repos" }).click();

  const ready = page.locator('[data-repo="acme/ready"]');
  await expect(ready).toContainText("Ready");
  await expect(ready).not.toContainText("Missing");

  const bare = page.locator('[data-repo="acme/bare"]');
  await expect(bare).toContainText("Not ready");
  await expect(bare).toContainText("Missing mise config");
  await expect(bare).toContainText("Missing CI");
});
