// Notes after actions (like the flash messages of 1.x), optionally with an undo button.
export interface Note {
  id: number;
  kind: "info" | "success" | "warning" | "error";
  text: string;
  undo?: { label: string; run: () => Promise<void> };
}

let next = 1;
export const notes = $state<{ list: Note[] }>({ list: [] });

export function addNote(kind: Note["kind"], text: string, undo?: Note["undo"]): void {
  notes.list.push({ id: next++, kind, text, ...(undo ? { undo } : {}) });
}

export function addNotes(list: { kind: string; text: string }[]): void {
  for (const n of list) {
    const kind = (["info", "success", "warning", "error"].includes(n.kind) ? n.kind : "info") as Note["kind"];
    addNote(kind, n.text);
  }
}

export function dismissNote(id: number): void {
  notes.list = notes.list.filter((n) => n.id !== id);
}

export function clearNotes(): void {
  notes.list = [];
}
