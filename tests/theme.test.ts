import { describe, expect, it } from "vitest";
import { folderIcon } from "../src/folder-icons";
import { THEMES, parseTheme } from "../src/theme";

describe("theme", () => {
  it("parses stored themes and falls back to green", () => {
    for (const id of THEMES) expect(parseTheme(id)).toBe(id);
    expect(parseTheme(null)).toBe("green");
    expect(parseTheme("neon")).toBe("green");
    // Removed themes: a setting or backup that still names one gets the default.
    expect(parseTheme("thebat")).toBe("green");
    expect(parseTheme("orange")).toBe("green");
  });
});

describe("folder icons", () => {
  it("draws every folder in the current text colour", () => {
    for (const l of ["INBOX", "SENT", "TRASH", "Klienci", "constructor"]) expect(folderIcon(l).value).toContain('stroke="currentColor"');
    expect(folderIcon("INBOX").value).not.toBe(folderIcon("Klienci").value);
    expect(folderIcon("constructor").value).toBe(folderIcon("Klienci").value);
  });
});
