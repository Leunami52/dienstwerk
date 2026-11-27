import { describe, expect, it } from "vitest";
import { isoOf, normDate, normTime } from "./input";

describe("date and time shorthand", () => {
  it("completes dates", () => {
    expect(normDate("6.1.", 2026)).toBe("06.01.2026");
    expect(normDate("6.1.25")).toBe("06.01.2025");
    expect(normDate("24.12.2024")).toBe("24.12.2024");
    expect(normDate("2025-04-20")).toBe("20.04.2025");
    expect(normDate("morgen")).toBe("morgen");
  });
  it("completes times", () => {
    expect(normTime("930")).toBe("09:30");
    expect(normTime("9.30")).toBe("09:30");
    expect(normTime("18 Uhr")).toBe("18:00");
    expect(normTime("10h15")).toBe("10:15");
    expect(normTime("abends")).toBe("abends");
  });
  it("converts for the calendar", () => {
    expect(isoOf("20.04.2025")).toBe("2025-04-20");
    expect(isoOf("20.4.")).toBe("");
  });
});
