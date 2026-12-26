import type { Page } from "@playwright/test";
import { push, seedRepo, setPrivate } from "../support/fake-host.ts";
import { expect, test } from "../support/fixtures.ts";
import { issueComment, issueOpened, reposAdded } from "../support/github-payloads.ts";
import type { Service } from "../support/service.ts";
import { botComments, script, send, waitForState } from "../support/threads.ts";

const looks = {
  others: [["list"], ["fetch", "acme/library"], ["fetch", "rival/vault"]],
  history: [
    ["search", "zebra", "--repo", "rival/vault"],
    ["read", "1", "--repo", "rival/vault"],
  ],
};
const refused = "There is no repo rival/vault that you can look at from this issue.";

async function seedOthers(service: Service) {
  await seedRepo(service, [], "acme", "library", { description: "Shared parts" });
  await push(service, "main", { "style.txt": "Tabs, always." }, "acme", "library");
  await seedRepo(service, [], "rival", "vault", { description: "Hidden parts", private: true });
  await push(service, "main", { "plans.txt": "Dig a tunnel." }, "rival", "vault");
  const past = issueOpened(1, "Zebra plans", "Paint the stripes.");
  await send(service, { ...past, payload: { ...past.payload, repository: { name: "vault", owner: { login: "rival" } } } });
  await send(service, reposAdded());
}

const asks = `@chaudiere-bot set it up${script({ ...looks, interviewer: [{ action: "ask", comment: "Looked around." }] })}`;

async function ask(page: Page, service: Service) {
  await send(service, issueOpened(7, "Start the project", asks));
  await waitForState(page, service, 7, "waiting_on_user", "interviewer");
  return botComments(page, 7).last();
}

test("an issue in a public repo draws on public repos only", async ({ page, service }) => {
  await seedOthers(service);

  const answer = await ask(page, service);
  await expect(answer).toContainText("acme/library | Shared parts");
  await expect(answer).toContainText("Fetched acme/library/style.txt: Tabs, always.");
  await expect(answer).toContainText(refused);
  await expect(answer).not.toContainText("Hidden parts");
  await expect(answer).not.toContainText("Dig a tunnel.");
  await expect(answer).not.toContainText("Paint the stripes.");
});

test("an issue in a private repo draws on every repo, and forgets them once the repo is public", async ({ page, service }) => {
  await seedOthers(service);
  await setPrivate(service, true);

  const answer = await ask(page, service);
  await expect(answer).toContainText("rival/vault | Hidden parts");
  await expect(answer).toContainText("Fetched acme/library/style.txt: Tabs, always.");
  await expect(answer).toContainText("Fetched rival/vault/plans.txt: Dig a tunnel.");
  await expect(answer).toContainText("Issue rival/vault#1");
  await expect(answer).toContainText("Paint the stripes.");

  await setPrivate(service, false);
  await send(service, issueComment(7, "Start the project", 70, "Which language?", { issueBody: asks }));
  await expect(async () => {
    await waitForState(page, service, 7, "waiting_on_user", "interviewer");
    await expect(botComments(page, 7)).toHaveCount(2, { timeout: 500 });
  }).toPass({ timeout: 30_000 });
  const later = botComments(page, 7).last();
  await expect(later).toContainText("turn 1 of this session");
  await expect(later).toContainText(refused);
  await expect(later).not.toContainText("Dig a tunnel.");
});

test("the agents that build never find what the interviewer read in other repos", async ({ page, service }) => {
  await seedOthers(service);
  await setPrivate(service, true);
  const starts = script({ ...looks, interviewer: [{ action: "start", comment: "Same style as the library." }] });
  await send(service, issueOpened(7, "Start the project", `@chaudiere-bot set it up${starts}`));
  await waitForState(page, service, 7, "waiting_on_user", "merge");
  await expect(botComments(page, 7).first()).toContainText("Dig a tunnel.");
});

test("nobody lists or fetches other repos without a running thread's token", async ({ service }) => {
  for (const path of ["list", "fetch?repo=acme/app"]) {
    const response = await fetch(`${service.url}/other-repos/${path}`, { headers: { "x-api-key": "guess" } });
    expect(response.status).toBe(401);
  }
});
