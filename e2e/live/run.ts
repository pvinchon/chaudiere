import { randomBytes } from "node:crypto";
import { repoPrefixFor } from "../support/builder.ts";
import { root } from "../support/service.ts";

export const prefix = repoPrefixFor(root);
export const runId = randomBytes(3).toString("hex");
export const repoName = (label: string) => `${prefix}${runId}-${label}`;
