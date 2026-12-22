import { describe, expect, it } from "vitest";
import { composeTarget } from "../src/lib/compose-window";

describe("composer window address", () => {
  it("names the draft, and what to do with it", () => {
    expect(composeTarget("?compose=12&fresh=1&caret=5")).toEqual({ draft: 12, fresh: true, caret: 5 });
    expect(composeTarget("?compose=12&fresh=0")).toEqual({ draft: 12, fresh: false, caret: null });
  });
  it("is nothing in the main window or with a damaged address", () => {
    expect(["", "?x=1", "?compose=", "?compose=-1", "?compose=a"].map(composeTarget)).toEqual([null, null, null, null, null]);
  });
});
