import { type BrowserContext, test as base } from "@playwright/test";
import { createCipheriv, createHash, randomBytes } from "node:crypto";

export const FAKE_SECRET = "fake";

const DAY = 24 * 60 * 60;

type Session = { login?: string; repo?: string; access?: number; left?: number };

function sessionCookie(secret: string, { login = "writer", repo = "acme/app", access = 3600, left = 14 * DAY }: Session) {
  const key = createHash("sha512").update("chaudiere sessions").update(secret).digest().subarray(32);
  const nonce = randomBytes(12);
  const cipher = createCipheriv("aes-256-gcm", key, nonce).setAAD(Buffer.from("session"));
  const now = Math.floor(Date.now() / 1000);
  const provider = secret === FAKE_SECRET ? "fake" : "github";
  const session = JSON.stringify({ login, provider, repo, access_until: now + access, until: now + left });
  return Buffer.concat([nonce, cipher.update(session), cipher.final(), cipher.getAuthTag()]).toString("base64");
}

export async function signIn(context: BrowserContext, session: Session = {}, secret = FAKE_SECRET) {
  const value = sessionCookie(secret, session);
  await context.addCookies(["127.0.0.1", "localhost"].map((domain) => ({ name: "session", value, domain, path: "/" })));
}

export const signedInWith = (secret: string) =>
  base.extend<{ signedIn: boolean }>({
    signedIn: [true, { option: true }],
    context: async ({ context, signedIn }, use) => {
      if (signedIn) await signIn(context, {}, secret);
      await use(context);
    },
  });
