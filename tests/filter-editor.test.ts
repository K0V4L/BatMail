import { describe, expect, it } from "vitest";
import { actionChoices, conditionOf, deletes } from "../src/filter-editor";
import type { FilterDef } from "../src/lib/types";

describe("filter editor", () => {
  it("offers programs only where they can run, but shows a filter that has one", () => {
    const has = (current: string, can: boolean) => actionChoices(current, can).some(([type]) => type === "run_program");
    expect([has("star", true), has("star", false), has("run_program", false)]).toEqual([true, false, true]);
  });
  it("keeps what was typed when the field changes to another text field", () => {
    const old = { type: "text", field: "subject", op: "regex", value: "^RE", negate: true } as const;
    expect(conditionOf("from", old)).toEqual({ type: "text", field: "from", op: "regex", value: "^RE", negate: true });
    expect(conditionOf("header", old)).toMatchObject({ field: "header", header: "", value: "^RE" });
  });
  it("starts size and age with sensible values", () => {
    expect(conditionOf("size")).toEqual({ type: "size", cmp: "over", kb: 1024 });
    expect(conditionOf("age")).toEqual({ type: "age", cmp: "over", days: 30 });
  });
  it("names only switched-on filters that delete", () => {
    const f = (type: "delete" | "delete_from_server" | "star", enabled?: boolean): FilterDef => ({ id: "x", conditions: [], actions: [{ type }], enabled });
    expect([f("delete"), f("delete_from_server"), f("star"), f("delete", false)].map(deletes)).toEqual([true, true, false, false]);
  });
});
