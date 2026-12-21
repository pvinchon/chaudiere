import { defineConfig } from "@playwright/test";

export default defineConfig({
  forbidOnly: Boolean(process.env.CI),
  timeout: 120_000,
  expect: { timeout: 10_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  use: { video: "on", trace: "retain-on-failure" },
  projects: [
    { name: "e2e", testDir: "tests" },
    { name: "live-setup", testDir: "live", testMatch: /\.setup\.ts$/ },
    { name: "live", testDir: "live", testIgnore: /\.setup\.ts$/, dependencies: ["live-setup"] },
  ],
});
