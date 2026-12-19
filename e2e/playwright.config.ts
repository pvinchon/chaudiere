import { defineConfig } from "@playwright/test";

export default defineConfig({
  forbidOnly: Boolean(process.env.CI),
  reporter: [["list"], ["html", { open: "never" }]],
  use: { video: "on", trace: "retain-on-failure" },
  projects: [
    { name: "e2e", testDir: "tests" },
    { name: "live-setup", testDir: "live", testMatch: /\.setup\.ts$/ },
    { name: "live", testDir: "live", testIgnore: /\.setup\.ts$/, dependencies: ["live-setup"] },
  ],
});
