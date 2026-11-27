// Date and time fields: always TT.MM.JJJJ and 24-hour HH:MM (port of the 1.x app.js). Shorthand is completed
// when leaving the field: "6.1." → 06.01.<this year>, "6.1.25" → 06.01.2025, "930" → 09:30.
const pad = (n: string): string => n.padStart(2, "0");

export function normDate(value: string, year = new Date().getFullYear()): string {
  const s = value.trim();
  let m = s.match(/^(\d{1,2})\.(\d{1,2})\.?(\d{2}|\d{4})?$/);
  if (m) {
    const y = m[3] ? (m[3].length === 2 ? `20${m[3]}` : m[3]) : String(year);
    return `${pad(m[1] ?? "")}.${pad(m[2] ?? "")}.${y}`;
  }
  m = s.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  return m ? `${m[3]}.${m[2]}.${m[1]}` : value;
}

export function normTime(value: string): string {
  const s = value.trim().toLowerCase().replace("uhr", "").trim();
  let m = s.match(/^(\d{1,2})[:.h](\d{2})$/) ?? s.match(/^(\d{1,2})(\d{2})$/);
  if (m) return `${pad(m[1] ?? "")}:${m[2]}`;
  m = s.match(/^(\d{1,2})$/);
  return m ? `${pad(m[1] ?? "")}:00` : value;
}

/** TT.MM.JJJJ → JJJJ-MM-TT (for the calendar), empty if not a full German date. */
export function isoOf(german: string): string {
  const m = german.match(/^(\d{2})\.(\d{2})\.(\d{4})$/);
  return m ? `${m[3]}-${m[2]}-${m[1]}` : "";
}
