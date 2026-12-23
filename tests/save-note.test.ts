// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { t } from "../src/i18n";
import { showSaveState, writeSettings } from "../src/save-note";

describe("save note", () => {
  it("reports whether the settings were kept", () => {
    const kept: Record<string, string> = {};
    expect(writeSettings({ setItem: (k, v) => { kept[k] = v; } }, "c", { a: 1 })).toBe(true);
    expect(kept).toEqual({ c: "{\"a\":1}" });
    expect(writeSettings({ setItem: () => { throw new Error("QuotaExceededError"); } }, "c", {})).toBe(false);
  });
  it("never leaves the saved text or colour after a failed write", () => {
    const el = document.createElement("span");
    showSaveState(el, "saved");
    expect(el.textContent).toBe(t("rules.saved"));
    showSaveState(el, "failed");
    expect(el.textContent).toBe(t("rules.saveFailed"));
    expect(el.dataset.i18n).toBe("rules.saveFailed");
    expect(el.className).toContain("text-red-400");
    expect(el.className).not.toContain("emerald");
  });
});
