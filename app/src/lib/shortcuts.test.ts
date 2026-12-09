import { describe, expect, it } from "vitest";
import { actionFor, helpSection, nextZoom, type Keys } from "./shortcuts";

const k = (key: string, mods: Partial<Keys> = {}): Keys => ({
  key, code: mods.code ?? "", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods,
});

describe("shortcuts", () => {
  it("maps the keys", () => {
    expect(actionFor(k("F11"), true)).toEqual({ kind: "fullscreen" });
    expect(actionFor(k("F1"), false)).toEqual({ kind: "help" });
    expect(actionFor(k("Escape"), true)).toEqual({ kind: "cancel" });
    expect(actionFor(k("s", { ctrlKey: true }), true)).toEqual({ kind: "save" });
    expect(actionFor(k("N", { ctrlKey: true }), false)).toEqual({ kind: "new-service" });
    expect(actionFor(k("f", { ctrlKey: true }), false)).toEqual({ kind: "search" });
    expect(actionFor(k("1", { altKey: true, code: "Digit1" }), false)).toEqual({ kind: "go", page: "overview" });
    expect(actionFor(k("5", { altKey: true, code: "Digit5" }), true)).toEqual({ kind: "go", page: "catalog" });
    expect(actionFor(k("6", { altKey: true, code: "Digit6" }), false)).toBeNull();
    expect(actionFor(k("+", { ctrlKey: true }), false)).toEqual({ kind: "zoom", step: 1 });
    expect(actionFor(k("0", { ctrlKey: true }), false)).toEqual({ kind: "zoom", step: 0 });
    expect(actionFor(k("a"), false)).toBeNull();
  });

  it("leaves undo in text fields to the field", () => {
    expect(actionFor(k("z", { ctrlKey: true }), false)).toEqual({ kind: "undo" });
    expect(actionFor(k("Z", { ctrlKey: true, shiftKey: true }), false)).toEqual({ kind: "redo" });
    expect(actionFor(k("y", { ctrlKey: true }), false)).toEqual({ kind: "redo" });
    expect(actionFor(k("z", { ctrlKey: true }), true)).toBeNull();
    expect(actionFor(k("y", { ctrlKey: true }), true)).toBeNull();
  });

  it("zooms in steps and finds the help", () => {
    expect(nextZoom(100, 1)).toBe(110);
    expect(nextZoom(175, 1)).toBe(175);
    expect(nextZoom(80, -1)).toBe(80);
    expect(nextZoom(150, 0)).toBe(100);
    expect(nextZoom(97, 1)).toBe(110);
    expect(helpSection("request-new")).toBe("regeln");
    expect(helpSection("import")).toBe("csv");
  });
});
