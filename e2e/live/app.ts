import { createSign } from "node:crypto";

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run live tests through make live`);
  return value;
};

export function appJwt(id = env("GITHUB_APP_ID"), key = env("GITHUB_APP_PRIVATE_KEY")) {
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const now = Math.floor(Date.now() / 1000);
  const body = `${encode({ alg: "RS256", typ: "JWT" })}.${encode({ iat: now - 60, exp: now + 540, iss: id })}`;
  const signature = createSign("RSA-SHA256").update(body).sign(key, "base64url");
  return `${body}.${signature}`;
}

async function call(path: string, token: string, init: RequestInit = {}) {
  const response = await fetch(`https://api.github.com${path}`, {
    ...init,
    headers: { authorization: `Bearer ${token}`, accept: "application/vnd.github+json" },
  });
  if (!response.ok) throw new Error(`${init.method ?? "GET"} ${path}: ${response.status} ${await response.text()}`);
  return response.json();
}

export async function appToken() {
  const jwt = appJwt();
  const installation = await call(`/orgs/${env("TEST_ORG")}/installation`, jwt);
  const { token } = await call(`/app/installations/${installation.id}/access_tokens`, jwt, { method: "POST" });
  return token as string;
}

export async function putFiles(repo: string, files: Record<string, string>) {
  const token = await appToken();
  for (const [path, content] of Object.entries(files)) {
    const url = `/repos/${env("TEST_ORG")}/${repo}/contents/${path}`;
    const sha = await call(url, token).then((file) => file.sha, () => undefined);
    await call(url, token, {
      method: "PUT",
      body: JSON.stringify({ message: `Add ${path}`, content: Buffer.from(content).toString("base64"), sha }),
    });
  }
}

export async function pointWebhookAt(url: string) {
  await call("/app/hook/config", appJwt(), {
    method: "PATCH",
    body: JSON.stringify({ url, content_type: "json", secret: env("GITHUB_WEBHOOK_SECRET"), insecure_ssl: "0" }),
  });
}
