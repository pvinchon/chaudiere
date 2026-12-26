import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { resolve } from "node:path";
import { expect } from "@playwright/test";
import { closedIssues, healthyRepo, merge, pulls, seedRepo } from "../support/fake-host.ts";
import { issueOpened, pullRequestMerged } from "../support/github-payloads.ts";
import { ANTHROPIC_KEY, BOT, freePort, root, type Service, WEBHOOK_SECRET } from "../support/service.ts";
import { FAKE_SECRET, signedInWith } from "../support/session.ts";
import { send, waitForState } from "../support/threads.ts";

const test = signedInWith(FAKE_SECRET).extend<{ service: Service }>({
  service: async ({}, use) => {
    const port = await freePort();
    const id = randomBytes(2);
    const env = {
      ...process.env,
      COMPOSE_PROJECT_NAME: `chaudiere-e2e-${id.toString("hex")}`,
      SUBNET: `10.${id[0]}.${id[1]}.0/28`,
      PORT: String(port),
      DASHBOARD_URL: "",
      TUNNEL: "http://tunnel:2000",
      GITHUB_APP_SLUG: BOT,
      GITHUB_WEBHOOK_SECRET: WEBHOOK_SECRET,
      ANTHROPIC_API_KEY: ANTHROPIC_KEY,
      CLAUDE_CODE_OAUTH_TOKEN: "",
    };
    const files = ["deploy/compose.yaml", "e2e/support/compose.yaml"].flatMap((file) => ["-f", resolve(root, file)]);
    const compose = (...args: string[]) =>
      execFileSync("docker", ["compose", ...files, "--profile", "tunnel", ...args], { env, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8" });
    try {
      compose("up", "--build", "--detach", "--wait");
      const url = `http://127.0.0.1:${port}`;
      const service = { url, port, webhookUrl: `${url}/webhooks/github` } as Service;
      await seedRepo(service, healthyRepo);
      await use(service);
      expect(compose("exec", "-T", "service", "claude", "--version")).toContain("Claude Code");
    } catch (error) {
      console.error(compose("logs", "--no-color"));
      throw error;
    } finally {
      compose("down", "--volumes");
    }
  },
});

test("the Docker image takes an issue to a merged PR, with the bot's webhook pointed at the tunnel", async ({ page, service }) => {
  await expect
    .poll(async () => (await fetch(`${service.url}/_fake/webhook`)).json())
    .toBe("https://fake.trycloudflare.com/webhooks/github");

  await send(service, issueOpened(1, "Add the feature", "@chaudiere-bot add the feature file"));
  await waitForState(page, service, 1, "waiting_on_user", "merge");
  const [pull] = await pulls(service);
  await merge(service, pull.number);
  await send(service, pullRequestMerged(pull.number, pull.title, pull.head));
  await waitForState(page, service, 1, "done");
  expect(await closedIssues(service)).toEqual(["acme/app#1"]);
});
