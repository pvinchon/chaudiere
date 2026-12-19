#!/usr/bin/env node
import { randomUUID } from "node:crypto";
import { appendFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const arg = (name) => {
  const at = process.argv.indexOf(name);
  return at === -1 ? undefined : process.argv[at + 1];
};

const prompt = arg("-p") ?? "";
const model = arg("--model");
const resumed = arg("--resume");
const sessionId = resumed ?? randomUUID();
const folder = join(process.env.HOME, ".claude", "projects", "fake");
const transcript = join(folder, `${sessionId}.jsonl`);
mkdirSync(folder, { recursive: true });
const earlier = existsSync(transcript) ? readFileSync(transcript, "utf8").trim().split("\n").length : 0;
appendFileSync(transcript, `${JSON.stringify({ prompt })}\n`);

const response = await fetch(`${process.env.ANTHROPIC_BASE_URL}/v1/messages`, {
  method: "POST",
  headers: {
    "content-type": "application/json",
    "x-api-key": process.env.ANTHROPIC_API_KEY,
    "x-fake-agent-token": process.env.ANTHROPIC_API_KEY,
  },
  body: JSON.stringify({ model }),
});
if (!response.ok) {
  console.error(`the proxy answered ${response.status}`);
  process.exit(1);
}

const environment = Object.keys(process.env).sort().join(", ");
const result = [
  `Fake agent on ${model}, turn ${earlier + 1} of this session.`,
  `Environment: ${environment}.`,
  `Last line of the prompt I read: ${prompt.trim().split("\n").at(-3)}`,
].join("\n\n");
console.log(JSON.stringify({ type: "result", is_error: false, result, session_id: sessionId }));
