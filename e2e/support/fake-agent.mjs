#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync, writeSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

const arg = (name) => {
  const at = process.argv.indexOf(name);
  return at === -1 ? undefined : process.argv[at + 1];
};

let prompt = "";
process.stdin.setEncoding("utf8");
for await (const chunk of process.stdin) {
  prompt += chunk;
  if (prompt.includes("fake-quit")) {
    console.error("the fake agent quit before reading everything");
    process.exit(4);
  }
}
const model = arg("--model");
const agent = prompt.match(/^Agent: (\S+)/)?.[1] ?? "unknown";
const sessionId = arg("--resume") ?? randomUUID();
const folder = join(process.env.HOME, ".claude", "projects", "fake");
const transcript = join(folder, `${sessionId}.jsonl`);
mkdirSync(folder, { recursive: true });
const earlier = existsSync(transcript) ? readFileSync(transcript, "utf8").trim().split("\n") : [];
appendFileSync(transcript, `${JSON.stringify({ prompt })}\n`);
const leaked = [...Object.values(process.env), existsSync(".git/config") ? readFileSync(".git/config", "utf8") : ""];
if (leaked.some((text) => text.includes("fake-token-for-") || text.includes("x-access-token"))) {
  console.error("a code host token reached an agent");
  process.exit(1);
}
if (prompt.includes("fake-attack")) {
  console.error("a post from someone without write access reached an agent");
  process.exit(1);
}
if (agent !== "interviewer" && existsSync("../interviewer")) {
  console.error(`what the interviewer read reached the ${agent}`);
  process.exit(1);
}
const turn = earlier.length + 1;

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

const seen = [...earlier.map((line) => JSON.parse(line).prompt), prompt].join("\n");
const script = (() => {
  const block = seen.match(/```fake-agent\n([\s\S]*?)\n```/);
  return block ? JSON.parse(block[1]) : {};
})();

const history = agent === "interviewer" ? (script.history ?? []).map((args) => execFileSync("repo-history", args, { encoding: "utf8" })) : [];
if (history.some((text) => text.includes("fake-attack"))) {
  console.error("a post from someone without write access reached an agent");
  process.exit(1);
}

const others = agent === "interviewer" ? (script.others ?? []).map((args) => execFileSync("other-repos", args, { encoding: "utf8" })) : [];
const fetched = arg("--add-dir");
const fetchedFiles = fetched
  ? readdirSync(fetched, { recursive: true })
      .filter((path) => statSync(join(fetched, path)).isFile())
      .map((path) => `Fetched ${path}: ${readFileSync(join(fetched, path), "utf8")}`)
  : [];

const diagnostics = [
  `Fake agent on ${model}, turn ${turn} of this session.`,
  `Code: ${existsSync(".git") ? execFileSync("git", ["ls-files"], { encoding: "utf8" }).trim().split("\n").join(", ") : ""}.`,
  `Heard: ${[...prompt.matchAll(/^\S+ wrote on #\d+:\n(.*)$/gm)].map(([, line]) => line).join(" | ") || "nothing new"}.`,
  `Environment: ${Object.keys(process.env).sort().join(", ")}.`,
  ...history,
  ...others,
  ...fetchedFiles,
].join("\n\n");

const answers = {
  interviewer: () => {
    const scripted = script.interviewer?.[turn - 1] ?? { action: "start", comment: "Clear enough, starting." };
    return scripted.comment ? { ...scripted, comment: `${scripted.comment}\n\n${diagnostics}` } : scripted;
  },
  tester: () => build("tester", { "tests/feature.test.sh": `[ ${turn} -gt 0 ] && grep -q feature src/feature.txt\n` }),
  implementer: () => build("implementer", { "src/feature.txt": `feature ${turn}\n` }),
  ci_fixer: () => {
    const log = prompt.match(/CI failed on this branch\. The failing logs:\n\n```\n([^\n]*)/)?.[1] ?? "no logs";
    const fixed = build("ci_fixer", { [`src/ci-fix-${turn}.txt`]: "fixed\n" });
    return fixed.done ? { ...fixed, summary: `The logs said: ${log}` } : fixed;
  },
  rebaser: () => {
    const command = prompt.match(/Run `(git [^`]+)`/)?.[1];
    if (!command) return { done: false, problem: "no command to run" };
    const strategy = command.startsWith("git rebase") ? "-X theirs" : "-X ours";
    const [, verb, ...rest] = command.split(" ");
    execFileSync("git", [verb, ...strategy.split(" "), ...rest], { stdio: "pipe" });
    return { done: true, summary: `Ran ${command}, keeping this branch's side of each conflict.` };
  },
  planner: () => {
    const parts = Number(prompt.match(/The agreed plan has (\d+) pull requests/)?.[1] ?? 1);
    const part = Number(prompt.match(/The current one is part (\d+)/)?.[1] ?? 1);
    return part >= parts
      ? { done: true, comment: "All merged, so this issue is done." }
      : { done: false, comment: `Part ${part} is merged; starting part ${part + 1}.` };
  },
  test_reviewer: () => script.test_reviewer?.[turn - 1] ?? { approved: true, reasons: "The tests cover the goal." },
  implementation_reviewer: () =>
    script.implementation_reviewer?.[turn - 1] ?? { approved: true, reasons: "The change meets the goal." },
  describer: () => script.describer?.[turn - 1] ?? { description: `## What and why\n\nThe fake describer read ${prompt.includes("```diff") ? "the diff" : "no diff"}.` },
};

function build(role, files) {
  const scripted = script[role]?.[turn - 1] ?? {};
  if (scripted.done === false) return scripted;
  for (const [path, content] of Object.entries(scripted.files ?? files)) {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
  }
  return { done: true, summary: scripted.summary ?? `The fake ${role} wrote ${Object.keys(scripted.files ?? files).join(", ")}.` };
}

const ask = (extra = {}) =>
  fetch(`${process.env.ANTHROPIC_BASE_URL}/v1/messages`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "x-api-key": process.env.ANTHROPIC_API_KEY,
      "x-fake-agent-token": process.env.ANTHROPIC_API_KEY,
    },
    body: JSON.stringify({ model, ...extra }),
  });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const say = (type, content) => console.log(JSON.stringify({ type, message: { content } }));
say("assistant", [{ type: "text", text: `The fake ${agent} is looking around.` }]);

const slow = script.slow?.[agent];
if (slow && process.env.ANTHROPIC_BASE_URL?.includes(`:${slow.port}/`)) {
  for (const until = Date.now() + slow.ms; Date.now() < until; ) {
    await sleep(Math.min(500, until - Date.now()));
    await ask().catch(() => {});
  }
}
for (const stall of script.stall?.[agent] ?? []) {
  await ask({ stall }).then((reply) => reply.text()).catch(() => {});
}
const hang = script.hang?.[agent];
if (hang) {
  const runs = join(tmpdir(), `fake-agent-hangs-${hang.key}`);
  const count = existsSync(runs) ? Number(readFileSync(runs, "utf8")) : 0;
  writeFileSync(runs, String(count + 1));
  if (count < hang.times) await sleep(10 * 60_000);
}
if (script.delay) await new Promise((resolve) => setTimeout(resolve, script.delay));

if (script.crash?.[agent]?.includes(turn)) {
  console.error("the fake agent crashed as scripted");
  process.exit(3);
}
const fail = (outcome) => {
  writeSync(1, `${JSON.stringify({ type: "result", is_error: true, session_id: sessionId, ...outcome })}\n`);
  process.exit(1);
};
const apiError = (status, result) => fail({ api_error_status: status, terminal_reason: "api_error", result });
if (script.out_of_tokens?.[agent]?.includes(turn)) apiError(429, "Claude AI usage limit reached");
const refused = script.api_errors?.[agent]?.[turn - 1];
if (refused) apiError(refused, `API Error: ${refused}`);

const answer = answers[agent]?.();
if (!answer) {
  console.error(`the fake agent has no script for ${agent}`);
  process.exit(1);
}
const schema = JSON.parse(arg("--json-schema"));
const fits = ({ type, enum: allowed, items }, value) => {
  if (allowed) return allowed.includes(value);
  if (type === "array") return Array.isArray(value) && value.every((item) => fits(items, item));
  return typeof value === type;
};
const misfits = [
  ...schema.required.filter((key) => !(key in answer)),
  ...Object.keys(answer).filter((key) => !schema.properties[key] || !fits(schema.properties[key], answer[key])),
];
if (misfits.length) fail({ subtype: "error_max_structured_output_retries", errors: [`the answer does not fit its schema: ${misfits}`] });
say("assistant", [{ type: "tool_use", id: "tool-1", name: "Bash", input: { command: "ls -la" } }]);
const listing = Array.from({ length: 60 }, (_, line) => `line ${line + 1}`);
listing.push(`token ${process.env.ANTHROPIC_API_KEY}`);
say("user", [{ type: "tool_result", tool_use_id: "tool-1", content: listing.join("\n") }]);
console.log(JSON.stringify({ type: "result", is_error: false, result: JSON.stringify(answer), session_id: sessionId }));
