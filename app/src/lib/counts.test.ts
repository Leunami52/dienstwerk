import { describe, expect, it } from "vitest";
import { runningCounts, serviceKey } from "./counts";

describe("running counts", () => {
  it("count chronologically whatever the display order", () => {
    const rows = [
      { date: "2026-09-13", start_time: "09:30", number: 7 },
      { date: "2025-04-20", start_time: "10:00", number: 2 },
      { date: "2025-04-20", start_time: "05:30", number: 9 },
    ];
    expect(runningCounts(rows, serviceKey)).toEqual([3, 2, 1]);
  });

  it("number exactly what is shown, from 1", () => {
    const rows = [{ date: "2026-01-01", start_time: "", number: 40 }, { date: "2026-02-01", start_time: "", number: 41 }];
    expect(runningCounts(rows, serviceKey)).toEqual([1, 2]);
    expect(runningCounts([], serviceKey)).toEqual([]);
  });

  it("a service without time comes before timed ones of the day; equal keys keep their order", () => {
    const rows = [
      { date: "2026-03-01", start_time: "08:00", number: 1 },
      { date: "2026-03-01", start_time: "", number: 2 },
    ];
    expect(runningCounts(rows, serviceKey)).toEqual([2, 1]);
    expect(runningCounts(["b", "a", "a"], (s) => [s])).toEqual([3, 1, 2]);
  });

  it("unknown dates (empty) come first", () => {
    expect(runningCounts([{ d: "2026-05-01" }, { d: "" }], (p) => [p.d])).toEqual([2, 1]);
  });
});
