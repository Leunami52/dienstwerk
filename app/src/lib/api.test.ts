import { describe, expect, it } from "vitest";
import { messageOf } from "./api";

describe("messageOf", () => {
  it("takes the German message of a failed command", () => {
    expect(messageOf({ message: "Diese Anforderung gibt es nicht." })).toBe("Diese Anforderung gibt es nicht.");
  });
  it("shows anything else as text", () => {
    expect(messageOf("Verbindung verloren")).toBe("Verbindung verloren");
    expect(messageOf(new Error("kaputt"))).toBe("kaputt");
  });
});
