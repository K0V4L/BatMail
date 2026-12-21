import { expect, it } from "vitest";
import { TRANSPARENCY_LEVELS, parseTransparency } from "../src/highlight";

it("parses stored transparency and falls back to 75%", () => {
  for (const n of TRANSPARENCY_LEVELS) expect(parseTransparency(String(n))).toBe(n);
  expect(parseTransparency(null)).toBe(75);
  expect(parseTransparency("")).toBe(75);
  expect(parseTransparency("80")).toBe(75);
});
