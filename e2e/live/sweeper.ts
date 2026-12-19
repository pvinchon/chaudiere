import { deleteRepo, listRepos } from "./github.ts";

export const LEFTOVER_AGE_MS = 2 * 60 * 60 * 1000;

export async function sweep(prefix: string, maxAgeMs: number, now = Date.now()) {
  const leftovers = (await listRepos())
    .filter((repo) => repo.name.startsWith(prefix))
    .filter((repo) => now - Date.parse(repo.created_at) > maxAgeMs)
    .map((repo) => repo.name);
  for (const name of leftovers) await deleteRepo(name);
  return leftovers;
}
