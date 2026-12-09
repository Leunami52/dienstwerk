import { describe, expect, it } from "vitest";
import { euro, localTime } from "./format";

describe("localTime", () => {
  it("shows missing times as a dash and keeps unreadable ones", () => {
    expect(localTime(null)).toBe("–");
    expect(localTime("kein Datum")).toBe("kein Datum");
  });
  it("formats a UTC timestamp in German", () => {
    expect(localTime("2026-11-27T10:15:00.000Z")).toMatch(/27\.11\.2026/);
  });
});

describe("euro", () => {
  it("writes amounts like the Rust side", () => {
    expect(euro(6000)).toBe("60,00 €");
    expect(euro(123450)).toBe("1.234,50 €");
    expect(euro(100000000)).toBe("1.000.000,00 €");
    expect(euro(-500)).toBe("-5,00 €");
    expect(euro(5)).toBe("0,05 €");
  });
});
