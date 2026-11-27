// Colour theme of this device: `auto` follows the system, `light` / `dark` override it (Pico's data-theme).
import { invoke } from "@tauri-apps/api/core";

export type Theme = "auto" | "light" | "dark";
const KEY = "dienstwerk.theme";

export function isTheme(value: unknown): value is Theme {
  return value === "auto" || value === "light" || value === "dark";
}

export function applyTheme(theme: Theme): void {
  if (theme === "auto") delete document.documentElement.dataset["theme"];
  else document.documentElement.dataset["theme"] = theme;
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    // storage blocked: the setting file on the Rust side stays the reference
  }
}

/** At start: the last theme right away (no flash), then the stored setting of this device. */
export function initTheme(): void {
  try {
    const cached = localStorage.getItem(KEY);
    if (isTheme(cached)) applyTheme(cached);
  } catch {
    // ignore
  }
  invoke<string>("get_theme").then((t) => applyTheme(isTheme(t) ? t : "auto"), () => undefined);
}

export async function chooseTheme(theme: Theme): Promise<void> {
  const stored = await invoke<string>("set_theme", { theme });
  applyTheme(isTheme(stored) ? stored : "auto");
}

export function currentTheme(): Theme {
  const t = document.documentElement.dataset["theme"];
  return isTheme(t) ? t : "auto";
}
