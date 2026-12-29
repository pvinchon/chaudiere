import { fail, file, save, setting } from "./settings.ts";
import { claudeProblem, githubApp, isSubscription, newTokenProblem, open, ownerProblem, savedTokenProblem, settle } from "./wizard.ts";

const PERMISSIONS = { administration: "write", contents: "write", issues: "write", pull_requests: "write" };

async function init() {
  const claude = await settle({
    value: process.env.CLAUDE_CODE_OAUTH_TOKEN || setting("CLAUDE_CODE_OAUTH_TOKEN"),
    explain: () =>
      console.log("\nClaude subscription token\nThe agents work on your Claude subscription. Run this in another terminal, and copy the token it prints:\n  mise exec claude -- claude setup-token"),
    question: "Paste the token (it stays hidden)",
    otherwise: "Set CLAUDE_CODE_OAUTH_TOKEN, or run make demo-init in a terminal.",
    hidden: true,
    check: async (token) => (isSubscription(token) ? claudeProblem(token) : "That is not a subscription token. Paste the one claude setup-token prints."),
  });
  save({ CLAUDE_CODE_OAUTH_TOKEN: claude });

  const known = process.env.TEST_ORG || setting("TEST_ORG");
  const hasBot = setting("GITHUB_APP_ID");
  if (hasBot && process.env.ORG && process.env.ORG !== known) fail(`The test bot is on ${known}. Run make demo-destroy first to move to ${process.env.ORG}.`);
  const org =
    (hasBot && known) ||
    (await settle({
      value: process.env.ORG,
      explain: () =>
        console.log("\nTest org\nThe demo and the live tests create and delete repos in it, so use a GitHub org kept for that. A free one takes a minute:\n  https://github.com/account/organizations/new"),
      question: "Name of the org",
      otherwise: "Say which org to use: make demo-init ORG=my-org",
      suggestion: known,
      check: (name) => ownerProblem(name, true),
    }));

  const saved = org === known ? setting("TEST_ORG_TOKEN") : undefined;
  const query = new URLSearchParams({
    name: `chaudiere-${org}`.slice(0, 40),
    description: "Creates, changes and deletes Chaudiere's test repos",
    target_name: org,
    expires_in: "90",
    ...PERMISSIONS,
  });
  const token = await settle({
    value: process.env.TEST_ORG_TOKEN || setting("TEST_ORG_TOKEN"),
    explain: async () => {
      console.log(`\nGitHub token for ${org}\nThe demo and the live tests use it to act as you on their repos. GitHub's page for a new token opens already filled in. There, under "Repository access" choose "All repositories", then generate the token and copy it.`);
      await open(`https://github.com/settings/personal-access-tokens/new?${query}`);
    },
    question: "Paste the token (it stays hidden)",
    otherwise: "Set TEST_ORG_TOKEN, or run make demo-init in a terminal.",
    hidden: true,
    check: (value) => (value === saved ? savedTokenProblem(value, org) : newTokenProblem(value, org)),
  });
  save({ TEST_ORG: org, TEST_ORG_TOKEN: token });

  githubApp("up", { ORG: org, NAME: process.env.NAME || `chaudiere-test-${org}`.slice(0, 34).replace(/-+$/, "") });
  console.log(`The demo and the live tests are set up in ${file}.`);
}

const command = process.argv[2];
if (command === "init") await init();
else if (command === "destroy") githubApp("down");
else fail("Run make demo-init or make demo-destroy.");
