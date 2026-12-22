import { signedInWith } from "../support/session.ts";

export const test = signedInWith(process.env.SESSION_SECRET ?? "");

export { expect } from "@playwright/test";
