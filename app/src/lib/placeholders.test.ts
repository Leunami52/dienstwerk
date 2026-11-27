import { describe, expect, it } from "vitest";
import { fill } from "./placeholders";

describe("placeholders", () => {
  const values = [["surname", "Muster"], ["period", "Q3/2026"]] as const;
  it("fills known ones and keeps unknown ones", () => {
    expect(fill("{surname} - {period}", values)).toBe("Muster - Q3/2026");
    expect(fill("{nope} {surname} {", values)).toBe("{nope} Muster {");
  });
});
