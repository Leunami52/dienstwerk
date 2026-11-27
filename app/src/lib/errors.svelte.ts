// Errors for the error banner: unexpected failures are shown, never swallowed.
import { error as logError } from "@tauri-apps/plugin-log";
import { messageOf } from "./api";

export const errors = $state<{ list: string[] }>({ list: [] });

export function reportError(error: unknown): void {
  const text = messageOf(error);
  if (!errors.list.includes(text)) {
    errors.list.push(text);
  }
  logError(`Fehler im Fenster: ${text}`).catch(() => undefined);
}

export function dismissErrors(): void {
  errors.list = [];
}
