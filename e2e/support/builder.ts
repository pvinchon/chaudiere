import { createHash } from "node:crypto";
import { basename } from "node:path";

export const inWorktree = (root: string) => root.includes("/.claude/worktrees/");

export const databaseFor = (root: string) =>
  inWorktree(root) ? `chaudiere_${basename(root).toLowerCase().replace(/[^a-z0-9]/g, "_")}` : "chaudiere";

export const repoPrefixFor = (root: string) =>
  `t-${createHash("sha256").update(root).digest("hex").slice(0, 6)}-`;

if (import.meta.main) {
  const [what, root] = process.argv.slice(2);
  const answers: Record<string, (root: string) => string> = { database: databaseFor, prefix: repoPrefixFor };
  console.log(answers[what](root));
}
