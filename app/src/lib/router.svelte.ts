// Which page the window shows (no URLs needed in a desktop app – just the current page and its parameter).
import { clearNotes } from "./notes.svelte";

export type Page = "services" | "service" | "trash" | "datasets" | "catalog" | "venue" | "payer"
  | "requests" | "request" | "request-new" | "payments" | "payment" | "payment-new";

/** `version` changes on every navigation, so going to the open page again reloads it. */
export const route = $state<{ page: Page; id: string | null; version: number }>({ page: "services", id: null, version: 0 });

/** Go to a page; notes of the previous page are cleared unless `keepNotes`. */
export function navigate(page: Page, id: string | null = null, keepNotes = false): void {
  if (!keepNotes) clearNotes();
  route.page = page;
  route.id = id;
  route.version += 1;
  window.scrollTo(0, 0);
}
