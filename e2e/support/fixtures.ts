import { test as base } from "@playwright/test";
import { type Service, startService } from "./service.ts";

export const test = base.extend<{ service: Service }>({
  service: async ({}, use) => {
    const service = await startService();
    await use(service);
    await service.stop();
  },
});

export { expect } from "@playwright/test";
