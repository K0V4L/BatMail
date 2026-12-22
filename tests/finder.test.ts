import { describe, expect, it } from "vitest";
import { finderFrom, loadVirtual, saveVirtual, savedId, savedLabel, UNIFIED, valuesOf } from "../src/lib/finder";
import { mockBackend } from "../src/lib/mock-db";

const memory = () => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};

describe("message finder", () => {
  it("leaves out empty fields", () => {
    expect(finderFrom({ text: "  ", from: "", account: "", label: "", since: "", until: "", min: "", max: "", unread: false })).toEqual({});
  });

  it("counts the last day whole and gives the same fields back", () => {
    const values = { ...valuesOf({}), from: "anna", since: "2026-03-01", until: "2026-03-29", min: "10", unread: true, account: "2" };
    const f = finderFrom(values);
    expect(f.since).toBe(new Date(2026, 2, 1).getTime() / 1000);
    expect(f.until).toBe(new Date(2026, 2, 30).getTime() / 1000);
    expect(f).toMatchObject({ from: "anna", min_size: 10240, unread: true, account: 2 });
    expect(valuesOf(f)).toEqual(values);
  });

  it("keeps virtual folders and ignores broken storage", () => {
    const s = memory();
    saveVirtual([{ id: "a", name: "Faktury", finder: { subject: "faktura" } }], s);
    expect(loadVirtual(s)).toEqual([{ id: "a", name: "Faktury", finder: { subject: "faktura" } }]);
    s.setItem("batmail.virtualFolders", "{oops");
    expect(loadVirtual(s)).toEqual([]);
    s.setItem("batmail.virtualFolders", '[{"id":1},null]');
    expect(loadVirtual(s)).toEqual([]);
  });

  it("tells saved folders from other labels", () => {
    expect(savedId(savedLabel("x"))).toBe("x");
    expect(savedId(UNIFIED)).toBeNull();
  });

  it("finds in the demo mailbox what it counts", async () => {
    const f = { unread: true };
    const rows = await mockBackend.findMessages(f, "", { sort: "date", desc: true, only: "all", limit: 1000 });
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.every((r) => !r.seen)).toBe(true);
    expect(await mockBackend.countFound([f])).toEqual([{ total: rows.length, unread: rows.length }]);
  });
});
