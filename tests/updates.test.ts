import { describe, expect, it } from "vitest";
import { formatBytes } from "../src/updates";

describe("formatBytes", () => {
  it("formats download sizes", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2 KB");
    expect(formatBytes(5 * 1024 * 1024 + 300 * 1024)).toBe("5.3 MB");
  });
});
