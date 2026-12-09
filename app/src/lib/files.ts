// Opening generated files, showing them in the file manager, and writing e-mails with the mail program.
import { openPath, openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { addNote } from "./notes.svelte";

export async function openFile(path: string): Promise<void> {
  try {
    await openPath(path);
  } catch (e) {
    addNote("error", `Die Datei konnte nicht geöffnet werden: ${String(e)}`);
  }
}

export async function showInFolder(path: string): Promise<void> {
  try {
    await revealItemInDir(path);
  } catch (e) {
    addNote("error", `Der Ordner konnte nicht geöffnet werden: ${String(e)}`);
  }
}

/** Opens a web page in the browser. */
export async function openLink(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (e) {
    addNote("error", `Die Seite konnte nicht geöffnet werden: ${String(e)}`);
  }
}

/** Opens the mail program with a new message (`mailto:` link). */
export async function openMail(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (e) {
    addNote("error", `Das E-Mail-Programm konnte nicht geöffnet werden: ${String(e)}`);
  }
}

/** A `mailto:` link to one or more addresses (comma-separated), optionally with subject and text. */
export function mailtoUrl(to: string, subject = "", body = ""): string {
  const recipients = to.split(",").map((a) => a.trim()).filter(Boolean).map(encodeURIComponent).join(",");
  const params = [subject && `subject=${encodeURIComponent(subject)}`, body && `body=${encodeURIComponent(body)}`].filter(Boolean);
  return `mailto:${recipients}${params.length ? `?${params.join("&")}` : ""}`;
}
