import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-opener", () => ({ openPath: vi.fn(), openUrl: vi.fn(), revealItemInDir: vi.fn() }));
vi.mock("./notes.svelte", () => ({ addNote: vi.fn() }));

import { mailtoUrl } from "./files";

describe("mailto links", () => {
  it("address one or several recipients", () => {
    expect(mailtoUrl("pfarre@beispiel.at")).toBe("mailto:pfarre%40beispiel.at");
    expect(mailtoUrl("a@b.at, c@d.at")).toBe("mailto:a%40b.at,c%40d.at");
  });

  it("encode subject and text (umlauts, spaces, line breaks)", () => {
    expect(mailtoUrl("a@b.at", "Muster - Q3/2026", "Grüß Gott,\nanbei")).toBe(
      "mailto:a%40b.at?subject=Muster%20-%20Q3%2F2026&body=Gr%C3%BC%C3%9F%20Gott%2C%0Aanbei",
    );
  });
});
