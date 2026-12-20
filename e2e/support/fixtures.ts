import { test as base } from "@playwright/test";
import { healthyRepo, seedRepo } from "./fake-host.ts";
import { type Service, startService } from "./service.ts";

export const test = base.extend<{ service: Service; repoPaths: string[] }>({
  repoPaths: [healthyRepo, { option: true }],
  service: async ({ repoPaths }, use) => {
    const service = await startService();
    await seedRepo(service, repoPaths);
    await use(service);
    await service.stop();
  },
});

export { expect } from "@playwright/test";
