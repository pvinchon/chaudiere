import { expect, test } from "../support/fixtures.ts";

test("the dashboard loads", async ({ page, service }) => {
  await page.goto(service.url);
  await expect(page.getByRole("heading", { name: "Chaudiere" })).toBeVisible();
});
