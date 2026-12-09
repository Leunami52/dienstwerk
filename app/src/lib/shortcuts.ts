// Keyboard shortcuts of the window (the list in Help → Tastenkürzel). `actionFor` only decides; App.svelte acts.
import type { Page } from "./router.svelte";

export type Action =
  | { kind: "fullscreen" }
  | { kind: "undo" }
  | { kind: "redo" }
  | { kind: "new-service" }
  | { kind: "save" }
  | { kind: "search" }
  | { kind: "go"; page: Page }
  | { kind: "cancel" }
  | { kind: "help" }
  | { kind: "zoom"; step: -1 | 0 | 1 };

export interface Keys {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** Alt+1 … Alt+5: the first five menu entries. */
export const MENU: Page[] = ["overview", "services", "requests", "payments", "catalog"];

/** The action for a key press; `inText`: the focus is in a text field (there Ctrl+Z undoes typing, as everywhere). */
export function actionFor(e: Keys, inText: boolean): Action | null {
  const ctrl = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  if (e.key === "F11") return { kind: "fullscreen" };
  if (e.key === "F1") return { kind: "help" };
  if (e.key === "Escape") return { kind: "cancel" };
  if (e.altKey && !ctrl) {
    const digit = /^Digit([1-5])$/.exec(e.code);
    const page = digit ? MENU[Number(digit[1]) - 1] : undefined;
    return page ? { kind: "go", page } : null;
  }
  if (!ctrl) return null;
  if (key === "+" || key === "=" || e.code === "NumpadAdd") return { kind: "zoom", step: 1 };
  if (key === "-" || e.code === "NumpadSubtract") return { kind: "zoom", step: -1 };
  if (key === "0" || e.code === "Numpad0") return { kind: "zoom", step: 0 };
  if (key === "s") return { kind: "save" };
  if (key === "n" && !e.shiftKey) return { kind: "new-service" };
  if (key === "f") return { kind: "search" };
  if (inText) return null;
  if (key === "z") return { kind: e.shiftKey ? "redo" : "undo" };
  if (key === "y") return { kind: "redo" };
  return null;
}

/** Text size steps in percent (Ctrl+Plus / Ctrl+Minus, Ctrl+0 = 100 %). */
export const ZOOM_STEPS = [80, 90, 100, 110, 125, 150, 175];

export function nextZoom(current: number, step: -1 | 0 | 1): number {
  if (step === 0) return 100;
  const i = ZOOM_STEPS.indexOf(current);
  const at = i < 0 ? ZOOM_STEPS.indexOf(100) : i;
  return ZOOM_STEPS[Math.min(ZOOM_STEPS.length - 1, Math.max(0, at + step))] ?? 100;
}

const ZOOM_KEY = "dienstwerk.zoom";

export function savedZoom(): number {
  const value = Number(localStorage.getItem(ZOOM_KEY));
  return ZOOM_STEPS.includes(value) ? value : 100;
}

export function applyZoom(percent: number): void {
  document.documentElement.style.setProperty("--pico-font-size", `${percent}%`);
  localStorage.setItem(ZOOM_KEY, String(percent));
}

/** The help section that fits a page (F1). */
export function helpSection(page: Page): string | null {
  if (page.startsWith("request") || page === "overview") return "regeln";
  if (page === "sync" || page === "datasets") return "geraete";
  if (page === "import") return "csv";
  if (page === "settings" || page === "profile" || page === "checkouts" || page === "checkout") return "daten";
  return "start";
}
