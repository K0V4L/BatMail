import { describe, expect, it } from "vitest";
import { DEFAULT_WIDTHS, MIN_READER, MIN_WIDTHS, fitWidths, parseWidths, resizePane } from "../src/panes";

describe("pane widths", () => {
  it("reads saved widths and falls back to the defaults", () => {
    expect(parseWidths('{"tree":240,"list":500}')).toEqual({ tree: 240, list: 500 });
    expect(parseWidths('{"tree":"x"}')).toEqual(DEFAULT_WIDTHS);
    expect(parseWidths('{"tree":5,"list":400}')).toEqual({ tree: MIN_WIDTHS.tree, list: 400 });
    for (const bad of [null, "", "{", "7", "[]"]) expect(parseWidths(bad)).toEqual(DEFAULT_WIDTHS);
  });

  it("keeps the chosen widths while they fit and narrows the list first", () => {
    expect(fitWidths({ tree: 300, list: 500 }, 1280)).toEqual({ tree: 300, list: 500 });
    expect(fitWidths({ tree: 300, list: 500 }, 960)).toEqual({ tree: 300, list: 960 - MIN_READER - 300 });
    expect(fitWidths({ tree: 500, list: 500 }, 960)).toEqual({ tree: 960 - MIN_READER - MIN_WIDTHS.list, list: MIN_WIDTHS.list });
    expect(fitWidths({ tree: 500, list: 500 }, 500)).toEqual(MIN_WIDTHS);
  });

  it("moves one border within the minimums", () => {
    const now = { tree: 288, list: 352 };
    expect(resizePane(now, "tree", 350.4, 1280)).toEqual({ tree: 350, list: 352 });
    expect(resizePane(now, "tree", 10, 1280)).toEqual({ tree: MIN_WIDTHS.tree, list: 352 });
    expect(resizePane(now, "list", 5000, 1280)).toEqual({ tree: 288, list: 1280 - MIN_READER - 288 });
  });
});
