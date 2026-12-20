import { describe, expect, it } from "vitest";
import { parseZoom, stepZoom } from "../src/zoom";

describe("zoom", () => {
  it("parses stored levels and falls back to 100%", () => {
    expect(parseZoom("125")).toBe(125);
    expect(parseZoom("175")).toBe(175);
    expect(parseZoom("130")).toBe(100);
    expect(parseZoom(null)).toBe(100);
    expect(parseZoom("abc")).toBe(100);
  });
  it("steps between neighbouring levels and stops at the ends", () => {
    expect(stepZoom(100, 1)).toBe(110);
    expect(stepZoom(110, 1)).toBe(125);
    expect(stepZoom(150, -1)).toBe(125);
    expect(stepZoom(175, 1)).toBe(175);
    expect(stepZoom(100, -1)).toBe(100);
  });
});
