// Optional notice of a newer version (Einstellungen → Neue Versionen; off by default, per device). Asks GitHub's
// API for the latest release – a plain request, nothing about the user or the data. The window's CSP allows
// only this address besides the program itself.
const LATEST = "https://api.github.com/repos/Leunami52/dienstwerk/releases/latest";

export interface UpdateInfo {
  version: string;
  url: string;
}

/** `2.10.0` is newer than `2.9.1`; a leading `v` and suffixes like `-rc1` don't count. */
export function newer(candidate: string, current: string): boolean {
  const parts = (v: string) => (v.replace(/^v/, "").split(/[-+]/)[0] ?? "").split(".").map((p) => Number.parseInt(p, 10) || 0);
  const [a, b] = [parts(candidate), parts(current)];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const d = (a[i] ?? 0) - (b[i] ?? 0);
    if (d !== 0) return d > 0;
  }
  return false;
}

/** The latest release if it is newer than `current`; `null` otherwise. Throws when GitHub can't be reached. */
export async function newerRelease(current: string, fetcher: typeof fetch = fetch): Promise<UpdateInfo | null> {
  const response = await fetcher(LATEST, { headers: { Accept: "application/vnd.github+json" } });
  if (!response.ok) throw new Error(`GitHub antwortet mit ${response.status}`);
  const release = (await response.json()) as { tag_name?: string; html_url?: string };
  const version = (release.tag_name ?? "").replace(/^v/, "");
  return version && newer(version, current) ? { version, url: release.html_url ?? "" } : null;
}
