// Opening generated files and showing them in the file manager.
import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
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
