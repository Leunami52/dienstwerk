// Months for the bar chart: amount and number of services per month (overview and services list).
import { euro } from "./format";
import type { ServiceRow } from "./generated/ServiceRow";

export interface Month {
  /** `2026-04` */
  key: string;
  /** "Apr" */
  label: string;
  year: string;
  count: number;
  cents: number;
  total: string;
  paid: string;
  requested: string;
  /** Not requested yet (open or on a draft). */
  open: string;
}

export const MONTHS_SHORT = ["Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];

type Row = Pick<ServiceRow, "date" | "fee_cents" | "status">;

/**
 * The months of these services: January to December if they are all of one year, else from the first to the last
 * month with a service. Months without services are included (as empty ones), so the distances are right.
 */
export function monthsOf(rows: Row[]): Month[] {
  if (rows.length === 0) return [];
  const keys = rows.map((r) => r.date.slice(0, 7)).sort();
  const index = (key: string): number => Number(key.slice(0, 4)) * 12 + Number(key.slice(5, 7)) - 1;
  let [from, to] = [index(keys[0] ?? ""), index(keys.at(-1) ?? "")];
  if (Math.floor(from / 12) === Math.floor(to / 12)) {
    from = Math.floor(from / 12) * 12;
    to = from + 11;
  }
  const byMonth = new Map<string, Row[]>();
  for (const r of rows) {
    const key = r.date.slice(0, 7);
    const list = byMonth.get(key);
    if (list) list.push(r);
    else byMonth.set(key, [r]);
  }
  const months: Month[] = [];
  for (let i = from; i <= to; i++) {
    const year = String(Math.floor(i / 12)).padStart(4, "0");
    const key = `${year}-${String((i % 12) + 1).padStart(2, "0")}`;
    const list = byMonth.get(key) ?? [];
    const sum = (...status: string[]): number =>
      list.filter((r) => status.length === 0 || status.includes(r.status)).reduce((s, r) => s + r.fee_cents, 0);
    months.push({
      key, label: MONTHS_SHORT[i % 12] ?? "", year, count: list.length, cents: sum(), total: euro(sum()),
      paid: euro(sum("paid")), requested: euro(sum("requested")), open: euro(sum("open", "draft")),
    });
  }
  return months;
}

/** "2026" or "2025–2026". */
export function yearSpan(months: Month[]): string {
  const [first, last] = [months[0]?.year ?? "", months.at(-1)?.year ?? ""];
  return first === last ? first : `${first}–${last}`;
}

/**
 * Labels under the bars, in two lines: up to two years each month by name (with the year under the first one and
 * each January), beyond that only the years, at January – and at the first month if there is room before the next.
 */
export function axisLabels(months: Month[]): { label: string; sub: string }[] {
  const several = months.length > 12 || new Set(months.map((m) => m.year)).size > 1;
  const isJanuary = (m: Month): boolean => m.key.endsWith("-01");
  const untilJanuary = months.findIndex(isJanuary);
  const roomAtStart = untilJanuary < 0 || untilJanuary === 0 || untilJanuary >= months.length / 20;
  return months.map((m, i) => {
    const year = isJanuary(m) || (i === 0 && roomAtStart) ? m.year : "";
    if (!several) return { label: m.label, sub: "" };
    return months.length <= 24 ? { label: m.label, sub: year } : { label: year, sub: "" };
  });
}
