import { spawn } from "node:child_process";
import { once } from "node:events";
import { rmSync } from "node:fs";
import { resolve } from "node:path";
import { freePort, root } from "../support/service.ts";
import { putFiles } from "./app.ts";
import { createRepo, deleteRepo, openIssue, repoExists } from "./github.ts";
import { prefix } from "./run.ts";
import { app, backlog } from "./seed.ts";
import { sharedTunnel } from "./tunnel.ts";

const org = process.env.TEST_ORG;
const repo = `demo-${prefix.slice(0, -1)}`;
const data = resolve(root, "target/demo");

if (process.argv[2] === "reset") {
  await deleteRepo(repo);
  rmSync(data, { recursive: true, force: true });
  console.log(`Deleted ${org}/${repo}.`);
} else {
  if (!(await repoExists(repo))) {
    console.log(`Creating ${org}/${repo} with the app and the backlog...`);
    await createRepo(repo);
    await putFiles(repo, app);
    for (const issue of Object.values(backlog)) await openIssue(repo, issue.title, issue.body);
  }
  const tunnel = await sharedTunnel();
  const port = process.env.PORT ?? String(await freePort());
  const service = spawn(resolve(root, "target/debug/service"), {
    env: { ...process.env, CODE_HOST: "github", PORT: port, WEBHOOK_PORT: String(tunnel.port), DATA_DIR: data },
    stdio: "inherit",
  });
  console.log(`
Repo:      https://github.com/${org}/${repo}/issues
Dashboard: http://localhost:${port}

Mention @${process.env.GITHUB_APP_SLUG} on any issue to start. Ctrl-C stops the service; the repo and database stay.
`);
  process.on("SIGINT", () => service.kill("SIGTERM"));
  const [code] = await once(service, "exit");
  process.exit(code ?? 1);
}
