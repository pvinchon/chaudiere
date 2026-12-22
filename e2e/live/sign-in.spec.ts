import { expect, test } from "./fixtures.ts";
import { signIn } from "../support/session.ts";
import { createRepo, deleteRepo, testUser } from "./github.ts";
import { repoName } from "./run.ts";
import { liveService } from "./tunnel.ts";

test.use({ signedIn: false });

test("a signed-out visitor is sent to GitHub to sign in to the App, whose client secret GitHub accepts", async ({ page }) => {
  const { service, stop } = await liveService();
  try {
    await page.goto(`${service.url}/workers`);
    const [request] = await Promise.all([
      page.waitForRequest((sent) => sent.url().startsWith("https://github.com/login/oauth/authorize")),
      page.getByRole("link", { name: "Sign in with GitHub" }).click(),
    ]);
    const asked = new URL(request.url()).searchParams;
    expect(asked.get("client_id")).toBe(process.env.GITHUB_APP_CLIENT_ID);
    expect(asked.get("redirect_uri")).toBe(`http://localhost:${service.port}/sign-in/github/callback`);
    await expect(page).toHaveURL(/^https:\/\/github\.com\/login/);

    const exchange = await fetch("https://github.com/login/oauth/access_token", {
      method: "POST",
      headers: { accept: "application/json" },
      body: new URLSearchParams({
        client_id: process.env.GITHUB_APP_CLIENT_ID ?? "",
        client_secret: process.env.GITHUB_APP_CLIENT_SECRET ?? "",
        code: "not-a-code",
      }),
    });
    expect((await exchange.json()).error).toBe("bad_verification_code");
  } finally {
    await stop();
  }
});

test("an hour on, GitHub says who can still write: a writer carries on, a reader or a deleted repo signs out", async ({ page, context }) => {
  const name = repoName("access");
  const repo = `${process.env.TEST_ORG}/${name}`;
  await createRepo(name);
  const { service, stop } = await liveService();
  const visit = async (login: string) => {
    await signIn(context, { login, repo, access: -1 }, process.env.SESSION_SECRET);
    await page.goto(`${service.url}/workers`);
    return page.getByRole("heading").first();
  };
  try {
    const writer = await testUser();
    await expect(await visit(writer)).toHaveText("Workers");
    await expect(await visit("octocat")).toHaveText("Sign in to Chaudiere");
    await deleteRepo(name);
    await expect(async () => expect(await visit(writer)).toHaveText("Sign in to Chaudiere", { timeout: 1_000 })).toPass({ timeout: 30_000 });
  } finally {
    await stop();
    await deleteRepo(name);
  }
});
