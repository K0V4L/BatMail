import { describe, expect, it } from "vitest";
import { applySettings, backupFileName, collectSettings } from "../src/lib/backup";

class MemoryStorage {
  private m = new Map<string, string>();
  get length() { return this.m.size; }
  key(i: number) { return [...this.m.keys()][i] ?? null; }
  getItem(k: string) { return this.m.get(k) ?? null; }
  setItem(k: string, v: string) { this.m.set(k, v); }
  removeItem(k: string) { this.m.delete(k); }
}

describe("backup settings", () => {
  it("collects only StormBOX keys", () => {
    const s = new MemoryStorage();
    s.setItem("batmail.lang", "en");
    s.setItem("batmail.config", "{\"a\":1}");
    s.setItem("other.app", "x");
    expect(JSON.parse(collectSettings(s))).toEqual({ "batmail.config": "{\"a\":1}", "batmail.lang": "en" });
  });
  it("restores the backup's settings and drops ones it does not have", () => {
    const s = new MemoryStorage();
    s.setItem("batmail.zoom", "150");
    s.setItem("other.app", "x");
    const n = applySettings(s, JSON.stringify({ "batmail.lang": "en", "evil.key": "y", "batmail.bad": 5 }));
    expect(n).toBe(1);
    expect(s.getItem("batmail.lang")).toBe("en");
    expect(s.getItem("batmail.zoom")).toBeNull();
    expect(s.getItem("evil.key")).toBeNull();
    expect(s.getItem("other.app")).toBe("x");
  });
  it("keeps current settings when the backup has none or is malformed", () => {
    const s = new MemoryStorage();
    s.setItem("batmail.lang", "en");
    expect(applySettings(s, "not json")).toBe(0);
    expect(applySettings(s, "[]")).toBe(0);
    expect(s.getItem("batmail.lang")).toBe("en");
  });
  it("names the file by date", () => {
    expect(backupFileName(new Date(2026, 11, 5))).toBe("StormBOX-2026-12-05.bmbk");
  });
});
