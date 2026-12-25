import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

export const APP_KEYS = [
  "GITHUB_APP_ID",
  "GITHUB_APP_SLUG",
  "GITHUB_APP_CLIENT_ID",
  "GITHUB_APP_CLIENT_SECRET",
  "GITHUB_APP_PRIVATE_KEY",
  "GITHUB_WEBHOOK_SECRET",
  "SESSION_SECRET",
];

const gitDir = execFileSync("git", ["rev-parse", "--git-common-dir"], { encoding: "utf8" }).trim();
export const file = join(dirname(resolve(gitDir)), process.env.SETTINGS_FILE || "mise.local.toml");

const pattern = (key: string) => new RegExp(`^${key}[ \\t]*=[ \\t]*('''[^]*?'''|"""[^]*?"""|"[^"\\n]*"|'[^'\\n]*')[^\\n]*(\\n|$)`, "m");
const contents = () => (existsSync(file) ? readFileSync(file, "utf8") : "");

export function setting(key: string) {
  const quoted = contents().match(pattern(key))?.[1];
  return quoted?.replace(/^('''|"""|"|')\n?([^]*)\1$/, "$2");
}

export function save(settings: Record<string, string>) {
  if (Object.entries(settings).every(([key, value]) => setting(key) === value)) return;
  if (Object.keys(settings).some((key) => setting(key) !== undefined)) remove(Object.keys(settings));
  const lines = Object.entries(settings).map(([key, value]) => `${key} = ${value.includes("\n") ? `'''\n${value.trimEnd()}\n'''` : `"${value}"`}\n`);
  const before = contents() || "[env]\n";
  writeFileSync(file, `${before.replace(/\n?$/, "\n")}${lines.join("")}`, { mode: 0o600 });
}

export function remove(keys: string[]) {
  writeFileSync(file, keys.reduce((text, key) => text.replace(pattern(key), ""), contents()));
}

export function fail(message: string): never {
  console.error(message);
  process.exit(1);
}
