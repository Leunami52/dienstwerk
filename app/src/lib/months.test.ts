import { describe, expect, it } from "vitest";
import { axisLabels, monthsOf, yearSpan } from "./months";

const row = (date: string, fee_cents = 2000, status = "open") => ({ date, fee_cents, status });

describe("monthsOf", () => {
  it("shows the whole year for services of one year", () => {
    const months = monthsOf([row("2026-04-05"), row("2026-04-12", 2500, "paid"), row("2026-12-24", 0, "settled")]);
    expect(months.map((m) => m.label).join(" ")).toBe("Jän Feb Mär Apr Mai Jun Jul Aug Sep Okt Nov Dez");
    expect(months[3]).toMatchObject({ key: "2026-04", count: 2, cents: 4500, total: "45,00 €", paid: "25,00 €", open: "20,00 €" });
    expect(months[11]).toMatchObject({ count: 1, cents: 0 });
    expect(months[0]).toMatchObject({ count: 0, cents: 0 });
    expect(yearSpan(months)).toBe("2026");
  });
  it("runs from the first to the last month over several years, with the empty months between", () => {
    const months = monthsOf([row("2027-02-07"), row("2025-11-02")]);
    expect(months.map((m) => m.key)).toEqual(["2025-11", "2025-12", ...Array.from({ length: 12 }, (_, i) => `2026-${String(i + 1).padStart(2, "0")}`), "2027-01", "2027-02"]);
    expect(months.reduce((n, m) => n + m.count, 0)).toBe(2);
    expect(yearSpan(months)).toBe("2025–2027");
  });
  it("is empty without services", () => {
    expect(monthsOf([])).toEqual([]);
    expect(yearSpan([])).toBe("");
  });
});

describe("axisLabels", () => {
  it("names every month up to two years, then only the years", () => {
    const two = axisLabels(monthsOf([row("2025-11-02"), row("2026-02-01")]));
    expect(two).toEqual([{ label: "Nov", sub: "2025" }, { label: "Dez", sub: "" }, { label: "Jän", sub: "2026" }, { label: "Feb", sub: "" }]);
    const many = axisLabels(monthsOf([row("2024-12-01"), row("2027-12-01")]));
    expect(many.map((l) => l.label).filter(Boolean)).toEqual(["2025", "2026", "2027"]);
    expect(axisLabels(monthsOf([row("2026-05-01")])).every((l) => l.sub === "")).toBe(true);
  });
});
