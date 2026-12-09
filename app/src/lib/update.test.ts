import { describe, expect, it } from "vitest";
import { newer, newerRelease } from "./update";

describe("newer", () => {
  it("compares versions by number", () => {
    expect(newer("2.10.0", "2.9.1")).toBe(true);
    expect(newer("v2.2.0", "2.1.0")).toBe(true);
    expect(newer("2.1.0", "2.1.0")).toBe(false);
    expect(newer("2.1.0-rc1", "2.1.0")).toBe(false);
    expect(newer("2.1", "2.1.0")).toBe(false);
    expect(newer("", "2.1.0")).toBe(false);
  });
});

describe("newerRelease", () => {
  const answer = (body: unknown, status = 200) =>
    (async () => new Response(JSON.stringify(body), { status })) as unknown as typeof fetch;
  it("reports only a newer release", async () => {
    const found = await newerRelease("2.1.0", answer({ tag_name: "v2.2.0", html_url: "https://example.org/r" }));
    expect(found).toEqual({ version: "2.2.0", url: "https://example.org/r" });
    expect(await newerRelease("2.2.0", answer({ tag_name: "v2.2.0" }))).toBeNull();
  });
  it("fails when GitHub answers with an error", async () => {
    await expect(newerRelease("2.1.0", answer({}, 403))).rejects.toThrow("403");
  });
});
