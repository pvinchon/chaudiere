import { test as setup } from "@playwright/test";
import { prefix } from "./run.ts";
import { LEFTOVER_AGE_MS, sweep } from "./sweeper.ts";

setup("sweep this builder's leftover repos", async () => {
  await sweep(prefix, LEFTOVER_AGE_MS);
});
