import { describe, expect, it } from "vitest";
import { localTime } from "./format";

describe("localTime", () => {
  it("shows missing times as a dash and keeps unreadable ones", () => {
    expect(localTime(null)).toBe("–");
    expect(localTime("kein Datum")).toBe("kein Datum");
  });
  it("formats a UTC timestamp in German", () => {
    expect(localTime("2026-11-27T10:15:00.000Z")).toMatch(/27\.11\.2026/);
  });
});
