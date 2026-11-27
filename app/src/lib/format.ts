// German display formats used across the window.

/** Local date and time of a stored UTC timestamp: `27.11.2026, 10:15`. */
export function localTime(utc: string | null | undefined): string {
  if (!utc) return "–";
  const date = new Date(utc);
  if (Number.isNaN(date.getTime())) return utc;
  return date.toLocaleString("de-AT", { dateStyle: "medium", timeStyle: "short" });
}
