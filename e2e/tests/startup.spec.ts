import { expect, test } from "@playwright/test";
import { once } from "node:events";
import { createServer } from "node:http";
import { freePort, startService } from "../support/service.ts";

test("a service whose port was taken starts on a new one", async () => {
  const holder = createServer((_, response) => response.writeHead(404).end()).listen(0, "127.0.0.1");
  await once(holder, "listening");
  const address = holder.address();
  if (!address || typeof address === "string") throw new Error("no port");
  let picks = 0;
  const pickPort = async () => (picks++ === 0 ? address.port : freePort());
  try {
    const service = await startService({ pickPort });
    try {
      expect(picks).toBe(2);
      expect(service.port).not.toBe(address.port);
    } finally {
      await service.stop();
    }
  } finally {
    holder.close();
  }
});

test("a service that crashes on startup for any other reason is not started again", async () => {
  let picks = 0;
  const pickPort = () => {
    picks++;
    return freePort();
  };
  await expect(startService({ env: { CODE_HOST: "nowhere" }, pickPort })).rejects.toThrow("exited before it was healthy");
  expect(picks).toBe(1);
});
