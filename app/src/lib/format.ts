// German display formats used across the window.

/** Cents as German euros, written like the Rust side: `1.234,50 €`, `-5,00 €`. */
export function euro(cents: number): string {
  const abs = Math.abs(Math.round(cents));
  const euros = String(Math.floor(abs / 100)).replace(/\B(?=(\d{3})+(?!\d))/g, ".");
  return `${cents < 0 ? "-" : ""}${euros},${String(abs % 100).padStart(2, "0")} €`;
}

/** Local date and time of a stored UTC timestamp: `27.11.2026, 10:15`. */
export function localTime(utc: string | null | undefined): string {
  if (!utc) return "–";
  const date = new Date(utc);
  if (Number.isNaN(date.getTime())) return utc;
  return date.toLocaleString("de-AT", { dateStyle: "medium", timeStyle: "short" });
}
