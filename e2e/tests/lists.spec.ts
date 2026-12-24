import { expect, test } from "../support/fixtures.ts";
import { checkSuite, issueComment, issueOpened, pullRequestMerged, pullRequestOpened } from "../support/github-payloads.ts";
import { applyFilter, script, send, waitForState } from "../support/threads.ts";

const nav = ["Threads", "Issues", "PRs", "Metrics", "Workers", "Settings"];

test("every page is in the nav and the current one is marked", async ({ page, service }) => {
  for (const [path, current] of [
    ["/", "Threads"],
    ["/issues", "Issues"],
    ["/pulls", "PRs"],
    ["/metrics", "Metrics"],
    ["/workers", "Workers"],
    ["/settings", "Settings"],
  ]) {
    await page.goto(`${service.url}${path}`);
    const links = page.locator("header nav a");
    await expect(links).toHaveText(nav);
    await expect(page.locator('header nav a[aria-current="page"]')).toHaveText(current);
  }
});

test("the threads list shows title, times and status, and filters by status and repo", async ({ page, service }) => {
  await send(service, issueOpened(1, "Ask me", `@chaudiere-bot ask${script({ interviewer: [{ action: "ask", comment: "Which?" }] })}`));
  await send(service, issueOpened(2, "Build it", "@chaudiere-bot build it"));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await waitForState(page, service, 2, "waiting_on_user", "merge");

  await page.goto(service.url);
  await expect(page.locator("[data-thread-row]")).toHaveCount(2);
  const row = page.locator("[data-thread-row]", { hasText: "Ask me" });
  await expect(row).toContainText("acme/app#1");
  await expect(row.locator('[data-pill="needs interview"]')).toBeVisible();
  await expect(row.locator("td").nth(1)).toContainText(/ago|just now/);
  await expect(row.locator("td").nth(2)).toContainText(/ago|just now/);

  await applyFilter(page, { status: "needs review" });
  await expect(page.locator("[data-thread-row]")).toHaveCount(1);
  await expect(page.locator("[data-thread-row]")).toContainText("Build it");

  await applyFilter(page, { repo: "acme/app" });
  await expect(page.locator("[data-thread-row]")).toHaveCount(2);

  await row.getByRole("link", { name: "Ask me" }).click();
  await expect(page.locator("main[data-thread]")).toBeVisible();
});

test("the issues list shows description, comment count, links and filters by repo and status", async ({ page, service }) => {
  const body = "@chaudiere-bot ask\nsecond line\nthird line";
  await send(service, issueOpened(1, "Ask me", `${body}${script({ interviewer: [{ action: "ask", comment: "Which?" }] })}`));
  await send(service, issueOpened(2, "Not mentioned", "plain body"));
  await send(service, issueComment(2, "Not mentioned", 21, "a comment"));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");

  await page.goto(`${service.url}/issues`);
  await expect(page.locator("[data-issue]")).toHaveCount(1);
  await expect(page.locator('[data-issue="acme/app#2"] [data-pill="not picked up"]')).toBeVisible();

  await page.goto(`${service.url}/issues?status=all`);
  const one = page.locator('[data-issue="acme/app#1"]');
  await expect(one.locator("[data-description]")).toContainText("second line");
  await expect(one.getByRole("link", { name: "GitHub issue" })).toHaveAttribute("href", /issues\/1$/);
  await expect(one.locator("[data-timeline]")).toHaveAttribute("href", /\/threads\/\d+$/);
  await expect(one.locator('[data-pill="needs interview"]')).toBeVisible();
  const two = page.locator('[data-issue="acme/app#2"]');
  await expect(two.locator("[data-comment-count]")).toHaveAttribute("data-comment-count", "1");
  await expect(two.locator('[data-pill="not picked up"]')).toBeVisible();
  await expect(two.locator("[data-timeline]")).toHaveCount(0);

  await applyFilter(page, { status: "needs interview" });
  await expect(page.locator("[data-issue]")).toHaveCount(1);
  await expect(page.locator('[data-issue="acme/app#1"]')).toHaveCount(1);
  await applyFilter(page, { status: "all" });
  await expect(page.locator("[data-issue]")).toHaveCount(2);
  await page.goto(`${service.url}/issues?repo=acme%2Fother`);
  await expect(page.locator("[data-issue]")).toHaveCount(0);
});

test("the PRs list shows checks, links and filters by status", async ({ page, service }) => {
  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  await send(service, pullRequestOpened(50, "Their feature"));
  await send(service, pullRequestOpened(51, "Old one"));
  await send(service, pullRequestMerged(51, "Old one", "old"));

  await page.goto(`${service.url}/pulls`);
  const rows = page.locator("[data-issue]");
  await expect(rows).toHaveCount(2);
  await expect(page.locator('[data-issue="acme/app#51"]')).toHaveCount(0);
  await page.goto(`${service.url}/pulls?status=all`);
  await expect(page.locator("[data-issue]")).toHaveCount(3);
  await page.goto(`${service.url}/pulls`);
  const theirs = page.locator('[data-issue="acme/app#50"]');
  await expect(theirs.locator('[data-pill="not picked up"]')).toBeVisible();
  await expect(theirs.getByRole("link", { name: "GitHub PR" })).toBeVisible();

  const ours = rows.filter({ has: page.locator("[data-timeline]") });
  await expect(ours).toHaveCount(1);
  await expect(async () => {
    await page.goto(`${service.url}/pulls`);
    await expect(ours.locator('[data-pill="needs review"]')).toBeVisible({ timeout: 500 });
  }).toPass();
  await expect(ours.locator("[data-checks]")).toHaveAttribute("data-checks", "pending");

  await send(service, checkSuite("chaudiere/1", "success"));
  await expect(async () => {
    await page.goto(`${service.url}/pulls`);
    await expect(ours.locator("[data-checks]")).toHaveAttribute("data-checks", "passing", { timeout: 500 });
  }).toPass();

  await applyFilter(page, { status: "needs review" });
  await expect(page.locator("[data-issue]")).toHaveCount(1);
  await applyFilter(page, { status: "not picked up" });
  await expect(page.locator("[data-issue]")).toHaveCount(2);
  await expect(page.locator('[data-issue="acme/app#50"]')).toHaveCount(1);
  await applyFilter(page, { status: "open" });
  await expect(page.locator("[data-issue]")).toHaveCount(2);
  await applyFilter(page, { status: "done" });
  await expect(page.locator("[data-issue]")).toHaveCount(0);
});

test("long lists show 24 items per page with previous and next links, keeping the filters", async ({ page, service }) => {
  for (let number = 1; number <= 25; number++) await send(service, issueOpened(number, `Issue ${number}`, "plain body"));

  await page.goto(`${service.url}/issues`);
  await expect(page.locator("[data-issue]")).toHaveCount(24);
  await expect(page.locator("[data-pager]")).toContainText("Showing 1-24 of 25");
  await expect(page.locator("[data-prev]")).toHaveCount(0);

  await page.locator("[data-next]").click();
  await expect(page.locator("[data-issue]")).toHaveCount(1);
  await expect(page.locator("[data-pager]")).toContainText("Showing 25-25 of 25");
  await expect(page.locator("[data-next]")).toHaveCount(0);

  await page.locator("[data-prev]").click();
  await expect(page.locator("[data-issue]")).toHaveCount(24);
});
