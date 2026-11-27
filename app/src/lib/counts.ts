// Running counts (decision D4): every list numbers exactly what it shows, chronologically from 1. The fixed
// number (the "Nr." of the paper records) stays stored and appears on hover and on detail pages.

/** Sort key of a row: compared element by element (ISO dates and `HH:MM` times compare as text). */
export type Key = readonly (string | number)[];

/** Hint for the column header. */
export const COUNT_HINT = "Laufende Nummer in dieser Ansicht (chronologisch) – die feste Nr. erscheint beim Darüberfahren";

function compare(a: Key, b: Key): number {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const x = a[i] ?? "";
    const y = b[i] ?? "";
    if (x < y) return -1;
    if (x > y) return 1;
  }
  return 0;
}

/** The count of each row (same order as `rows`): 1 for the earliest by `key`; equal keys keep their order. */
export function runningCounts<T>(rows: readonly T[], key: (row: T) => Key): number[] {
  const order = rows.map((row, index) => ({ key: key(row), index }));
  order.sort((a, b) => compare(a.key, b.key) || a.index - b.index);
  const counts = new Array<number>(rows.length);
  order.forEach((entry, position) => (counts[entry.index] = position + 1));
  return counts;
}

/** Services: by date, start time (none first), then the fixed number. */
export const serviceKey = (r: { date: string; start_time: string; number: number }): Key => [r.date, r.start_time, r.number];
