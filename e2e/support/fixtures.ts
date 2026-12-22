import { healthyRepo, seedRepo } from "./fake-host.ts";
import { type Service, startService } from "./service.ts";
import { FAKE_SECRET, signedInWith } from "./session.ts";

export const test = signedInWith(FAKE_SECRET).extend<{ service: Service; repoPaths: string[] }>({
  repoPaths: [healthyRepo, { option: true }],
  service: async ({ repoPaths }, use) => {
    const service = await startService();
    await seedRepo(service, repoPaths);
    await use(service);
    await service.stop();
  },
});

export { expect } from "@playwright/test";
