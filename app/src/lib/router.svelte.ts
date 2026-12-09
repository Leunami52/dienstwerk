// Which page the window shows (no URLs needed in a desktop app – just the current page and its parameter).
import type { ServiceFilter } from "./generated/ServiceFilter";
import type { ServiceFormDto } from "./generated/ServiceFormDto";
import { clearNotes } from "./notes.svelte";

export type Page = "services" | "service" | "trash" | "datasets" | "catalog" | "venue" | "payer"
  | "requests" | "request" | "request-new" | "payments" | "payment" | "payment-new"
  | "overview" | "settings" | "profile" | "sync" | "checkouts" | "checkout" | "import" | "help";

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

/** New requests for a quarter; `advance` also before it is over (the page's parameter is `2026-Q4` or `2026-Q4:advance`). */
export function newRequests(quarterKey: string, advance: boolean): void {
  navigate("request-new", advance ? `${quarterKey}:advance` : quarterKey);
}

let focusEntry = false;

/** Ctrl+N: the services page with the cursor in the date field of a new service. */
export function newService(): void {
  focusEntry = true;
  navigate("services");
}

/** Whether the services page should put the cursor into the entry form (once). */
export function takeFocusEntry(): boolean {
  const wanted = focusEntry;
  focusEntry = false;
  return wanted;
}

let presetIds: string[] | null = null;

/** Open the new-request or new-payment page with these services (ticked in the services list). */
export function withServices(page: "request-new" | "payment-new", ids: string[]): void {
  presetIds = ids;
  navigate(page);
}

/** The services handed over by `withServices` (once; empty = none). */
export function takeServiceIds(): string[] {
  const ids = presetIds ?? [];
  presetIds = null;
  return ids;
}

let copied: ServiceFormDto | null = null;

/** A new service with the fields of this one (the date is today's again, for typing the new one). */
export function copyService(form: ServiceFormDto): void {
  copied = { ...form, number: "", change_number: false };
  focusEntry = true;
  navigate("services");
}

/** The service handed over by `copyService` (once). */
export function takeCopiedService(): ServiceFormDto | null {
  const form = copied;
  copied = null;
  return form;
}

let servicesPreset: Partial<ServiceFilter> | null = null;

/** Show the services list with these filters (links from the overview). */
export function showServices(preset: Partial<ServiceFilter>): void {
  servicesPreset = preset;
  navigate("services");
}

/** The filters handed over by `showServices` (once). */
export function takeServicesPreset(): Partial<ServiceFilter> {
  const preset = servicesPreset ?? {};
  servicesPreset = null;
  return preset;
}
