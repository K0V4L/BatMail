import { expect, it } from "vitest";
import { backupStamp, fromLocalInput, nextMorning, toLocalInput } from "../src/lib/when";

it("reads and writes local times", () => {
  const d = new Date(2026, 11, 23, 8, 5, 9);
  expect(toLocalInput(d)).toBe("2026-12-23T08:05");
  expect(fromLocalInput("2026-12-23T08:05")).toBe(new Date(2026, 11, 23, 8, 5).getTime() / 1000);
  expect(fromLocalInput("")).toBeNull();
  expect(backupStamp(d)).toBe("2026-12-23-080509");
  expect(toLocalInput(nextMorning(new Date(2026, 11, 31, 23, 0)))).toBe("2027-01-01T08:00");
});
