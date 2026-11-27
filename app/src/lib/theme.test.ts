import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve("dark")) }));
// (the tests run in Node: just the parts of the DOM the module touches)
const store = new Map<string, string>();
vi.stubGlobal("document", { documentElement: { dataset: {} as Record<string, string> } });
vi.stubGlobal("localStorage", { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v) });

import { applyTheme, chooseTheme, currentTheme, isTheme } from "./theme";

describe("theme", () => {
  beforeEach(() => applyTheme("auto"));

  it("recognises the three themes", () => {
    expect(["auto", "light", "dark", "blau", null].map(isTheme)).toEqual([true, true, true, false, false]);
  });

  it("sets and removes Pico's data-theme", () => {
    applyTheme("light");
    expect(document.documentElement.dataset["theme"]).toBe("light");
    expect(currentTheme()).toBe("light");
    applyTheme("auto");
    expect(document.documentElement.dataset["theme"]).toBeUndefined();
    expect(currentTheme()).toBe("auto");
    expect(store.get("dienstwerk.theme")).toBe("auto");
  });

  it("applies what the Rust side stored", async () => {
    await chooseTheme("dark");
    expect(currentTheme()).toBe("dark");
  });
});
