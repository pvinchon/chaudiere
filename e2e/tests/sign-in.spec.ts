import type { Page } from "@playwright/test";
import { healthyRepo, seedRepo } from "../support/fake-host.ts";
import { expect, test } from "../support/fixtures.ts";
import { issueComment, issueOpened } from "../support/github-payloads.ts";
import { startService } from "../support/service.ts";
import { signIn } from "../support/session.ts";
import { botComments, issues, script, send, thread, waitForState } from "../support/threads.ts";

const asks = script({ interviewer: [{ action: "ask", comment: "Which pages?" }] });

async function continueAs(page: Page, who: "writer" | "reader") {
  await page.getByRole("link", { name: "Sign in with the fake provider" }).click();
  await page.getByRole("link", { name: `Continue as a ${who}` }).click();
}

test.describe("signed out", () => {
  test.use({ signedIn: false });

  test("a visitor signs in as a writer and lands on the page they asked for", async ({ page, service }) => {
    await page.goto(`${service.url}/issues?status=done`);
    await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
    await expect(page.getByRole("navigation").getByRole("link")).toHaveCount(0);

    await continueAs(page, "writer");
    await expect(page).toHaveURL(/\/issues\?status=done$/);
    await expect(page.getByRole("heading", { name: "Issues" })).toBeVisible();
    const [session, ...others] = await page.context().cookies();
    expect(others).toEqual([]);
    expect(session).toMatchObject({ name: "session", httpOnly: true, sameSite: "Lax" });
    expect(session.expires - Date.now() / 1000).toBeLessThanOrEqual(14 * 24 * 60 * 60);
  });

  test("someone without write access is refused and stays signed out", async ({ page, service }) => {
    await page.goto(service.url);
    await continueAs(page, "reader");
    await expect(page.getByRole("alert")).toHaveText("You need write access to a repo where the bot is installed.");
    expect(await page.context().cookies()).toEqual([]);
    await page.goto(service.url);
    await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  });

  test("an answer that this browser did not ask for signs nobody in", async ({ page, service }) => {
    await page.goto(`${service.url}/sign-in/fake/callback?code=writer&state=guessed`);
    await expect(page.getByRole("alert")).toHaveText("Signing in did not work. Try again.");

    await page.getByRole("link", { name: "Sign in with the fake provider" }).click();
    const asked = new URL(page.url());
    await page.goto(`${asked.origin}/sign-in/fake/callback?code=writer&state=guessed`);
    await expect(page.getByRole("alert")).toHaveText("Signing in did not work. Try again.");
    expect(await page.context().cookies()).toEqual([]);
  });

  test("pages, admin actions and the live stream are refused without a session", async ({ page, context, service }) => {
    await send(service, issueOpened(1, "Closed", `@chaudiere-bot add it${asks}`));
    await signIn(context);
    await waitForState(page, service, 1, "waiting_on_user", "interviewer");
    const id = await thread(page, 1).getAttribute("data-thread");
    await context.clearCookies();

    for (const path of ["/", "/issues", "/pulls", "/metrics", "/workers", `/threads/${id}`, `/threads/${id}/live`]) {
      expect((await fetch(`${service.url}${path}`)).status, path).toBe(401);
      const visit = await fetch(`${service.url}${path}`, { headers: { accept: "text/html" }, redirect: "manual" });
      expect([visit.status, visit.headers.get("location")?.split("?")[0]], path).toEqual([303, "/sign-in"]);
    }
    for (const cookie of ["", "session=forged"]) {
      const kill = await fetch(`${service.url}/threads/${id}/kill`, { method: "POST", headers: { cookie } });
      expect(kill.status).toBe(401);
    }
    await signIn(context);
    await issues(page, service);
    await expect(thread(page, 1)).toHaveAttribute("data-state", "waiting_on_user");
  });
});

test("another site cannot use a signed-in person's session", async ({ page, context, service }) => {
  await send(service, issueOpened(1, "Forged", `@chaudiere-bot add it${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  const id = await thread(page, 1).getAttribute("data-thread");
  const [{ name, value }] = await context.cookies(service.url);
  const kill = (headers: Record<string, string>) =>
    fetch(`${service.url}/threads/${id}/kill`, {
      method: "POST",
      headers: { cookie: `${name}=${value}`, ...headers },
      redirect: "manual",
    });
  expect((await kill({ origin: "https://evil.example" })).status).toBe(403);
  expect((await kill({ "sec-fetch-site": "cross-site" })).status).toBe(403);
  expect((await kill({ origin: service.url })).status).toBe(303);
  await waitForState(page, service, 1, "cancelled", "interviewer");
});

test.describe("an hour after access was last checked", () => {
  const session = async (page: Page) => (await page.context().cookies()).find((cookie) => cookie.name === "session");

  test("someone who can still write carries on, without a longer session", async ({ page, context, service }) => {
    await signIn(context, { access: -1, left: 600 });
    const before = await session(page);
    await page.goto(`${service.url}/workers`);
    await expect(page.getByRole("heading", { name: "Workers" })).toBeVisible();
    const after = (await context.cookies(service.url)).find((cookie) => cookie.name === "session");
    expect(after?.value).not.toBe(before?.value);
    expect((after?.expires ?? 0) - Date.now() / 1000).toBeLessThanOrEqual(600);
  });

  test("someone who lost write access is signed out", async ({ page, context, service }) => {
    await signIn(context, { login: "reader", access: -1 });
    await page.goto(`${service.url}/workers`);
    await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
    expect(await context.cookies(service.url)).toEqual([]);
  });

  test("an open timeline stays open for a writer and asks anyone else to sign in", async ({ page, context, service }) => {
    await send(service, issueOpened(1, "Ends", `@chaudiere-bot add it${asks}`));
    await waitForState(page, service, 1, "waiting_on_user", "interviewer");
    const id = await thread(page, 1).getAttribute("data-thread");

    await signIn(context, { access: 4 });
    await page.goto(`${service.url}/threads/${id}`);
    await page.evaluate(() => document.body.setAttribute("data-same-page", "true"));
    await page.waitForTimeout(6_000);
    await send(service, issueComment(1, "Ends", 10, "Still streaming"));
    await expect(page.locator("#timeline")).toContainText("Still streaming");
    await expect(page.locator("body")).toHaveAttribute("data-same-page", "true");

    await signIn(context, { login: "reader", access: 5 });
    await page.goto(`${service.url}/threads/${id}`);
    await expect(page.locator("#timeline")).toBeVisible();
    await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible({ timeout: 30_000 });
  });
});

test("a session ends after its 14 days, even for a writer", async ({ page, context, service }) => {
  await signIn(context, { left: -1 });
  await page.goto(service.url);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
});

test("signing out ends the session in this browser", async ({ page, context, service }) => {
  await page.goto(service.url);
  await expect(page.locator("[data-login]")).toHaveText("writer");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  expect(await context.cookies(service.url)).toEqual([]);
});

test("the timeline names who acted, and the comment on GitHub does not", async ({ page, service }) => {
  await send(service, issueOpened(1, "Acted", `@chaudiere-bot add it${asks}`));
  await waitForState(page, service, 1, "waiting_on_user", "interviewer");
  await thread(page, 1).getByRole("button", { name: "pause" }).click();
  await waitForState(page, service, 1, "paused", "interviewer");
  await expect(botComments(page, 1).last()).toContainText("Paused. I carry on once this is retried.");
  await expect(botComments(page, 1).last()).not.toContainText("writer");
  await page.goto(`${service.url}/threads/${await thread(page, 1).getAttribute("data-thread")}`);
  await expect(page.locator("#timeline")).toContainText(/writer\s*pause from the dashboard/);
});

test("the real code host refuses to start without a sign-in provider", async () => {
  const env = { CODE_HOST: "github", GITHUB_APP_CLIENT_ID: "", GITHUB_APP_CLIENT_SECRET: "", SESSION_SECRET: "" };
  await expect(startService({ env })).rejects.toThrow("GITHUB_APP_CLIENT_ID is not set");
  await expect(startService({ env: { ...env, GITHUB_APP_CLIENT_ID: "id" } })).rejects.toThrow(
    "GITHUB_APP_CLIENT_SECRET is not set",
  );
});

test("an https dashboard marks its cookies secure", async () => {
  const service = await startService({ env: { DASHBOARD_URL: "https://chaudiere.example/" } });
  try {
    await seedRepo(service, healthyRepo);
    const start = await fetch(`${service.url}/sign-in/fake`, { redirect: "manual" });
    expect(start.headers.get("set-cookie")).toContain("Secure");
  } finally {
    await service.stop();
  }
});
