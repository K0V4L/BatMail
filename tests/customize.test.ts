// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";
import { assign, comboOf, keysOf, parseCustom, pretty, refusal, setCustomKeys, shortcutFor } from "../src/lib/shortcuts";
import { DEFAULT_TOOLBAR, parseToolbar, renderToolbar, saveToolbar } from "../src/toolbar";
import { itemsOf, openShortcuts, openToolbarSettings, rowsOf } from "../src/customize";

const key = (k: string, more: KeyboardEventInit = {}) => new KeyboardEvent("keydown", { key: k, cancelable: true, ...more });
const q = <T extends HTMLElement>(css: string) => document.querySelector<T>(css)!;

beforeEach(() => {
  setCustomKeys({});
  localStorage.clear();
  document.body.innerHTML = '<div id="toolbar"><button id="btn-reply" data-tool="reply"><span></span><span>Odpowiedz</span></button><input id="import-file" /></div>';
});

describe("own shortcuts", () => {
  it("moves a key from one command to another", () => {
    const custom = assign({}, "star", "mod+n");
    expect(shortcutFor(key("n", { metaKey: true }), custom)).toBe("star");
    expect(keysOf("new", custom)).toEqual([]);
    expect(keysOf("star", custom)).toEqual(["mod+g", "mod+n"]);
  });
  it("refuses keys that would get in the way of writing or moving", () => {
    expect(refusal("a", "new")).toBe("typing");
    expect(refusal("alt+n", "new")).toBe("typing");
    expect(refusal("backspace", "new")).toBe("typing");
    expect(refusal("backspace", "delete")).toBeNull();
    expect(refusal("mod+c", "star")).toBe("reserved");
    expect(refusal("mod+a", "new")).toBe("reserved");
    expect(refusal("mod+a", "selectAll")).toBeNull();
    expect(refusal("arrowup", "star")).toBe("fixed");
    expect(refusal("shift+f6", "new")).toBeNull();
    expect(refusal("mod+alt+n", "new")).toBeNull();
  });
  it("reads letters typed with Option, and leaves AltGr alone", () => {
    expect(comboOf(key("ń", { metaKey: true, altKey: true, code: "KeyN" }))).toBe("mod+alt+n");
    expect(comboOf(key("Shift", { shiftKey: true }))).toBeNull();
    expect(comboOf({ key: "ą", ctrlKey: true, altKey: true, metaKey: false, shiftKey: false, code: "KeyA", getModifierState: (m) => m === "AltGraph" })).toBeNull();
    expect([pretty("mod+shift+n"), pretty("f9"), pretty("mod+alt+arrowright"), pretty("mod++")]).toEqual(["⇧⌘N", "F9", "⌥⌘→", "⌘+"]);
  });
  it("ignores damaged settings", () => {
    expect(parseCustom("{")).toEqual({});
    expect(parseCustom('{"new":["x","mod+e",5],"close":["mod+e"],"bad":["mod+e"]}')).toEqual({ new: ["mod+e"] });
  });
  it("records the pressed keys in the window and saves them", () => {
    openShortcuts(() => undefined);
    q('[data-command="lock"] [data-add]').click();
    document.dispatchEvent(key("x"));
    expect(q("#shortcuts [role=status]").textContent).toContain("X");
    document.dispatchEvent(key("l", { metaKey: true, shiftKey: true }));
    expect(q('[data-command="lock"]').textContent).toContain("⇧⌘L");
    expect(shortcutFor(key("L", { ctrlKey: true, shiftKey: true }))).toBe("lock");
    expect(JSON.parse(localStorage.getItem("batmail.shortcuts")!)).toEqual({ lock: ["mod+shift+l"] });
    q('[data-command="lock"] [data-drop]').click();
    expect(shortcutFor(key("L", { ctrlKey: true, shiftKey: true }))).toBeNull();
    q("#shortcuts [data-close]").click();
    expect(q("#shortcuts")).toBeNull();
  });
});

describe("own toolbar", () => {
  it("keeps the settings readable", () => {
    expect(parseToolbar(null)).toEqual(DEFAULT_TOOLBAR);
    expect(parseToolbar('{"items":["|","new","|","|","toString","new","print","|"],"labels":false}')).toEqual({ items: ["new", "|", "print"], labels: false });
    expect(itemsOf(rowsOf(DEFAULT_TOOLBAR))).toEqual(DEFAULT_TOOLBAR.items);
  });
  it("shows the chosen buttons in order and runs their commands", () => {
    const ran: string[] = [];
    saveToolbar({ items: ["finder", "|", "reply", "print"], labels: true });
    renderToolbar((c) => ran.push(c));
    renderToolbar((c) => ran.push(c));
    expect([...document.querySelectorAll<HTMLElement>("#toolbar [data-tool], #toolbar [data-line]")].map((b) => b.dataset.tool ?? "|")).toEqual(["finder", "|", "reply", "print"]);
    q('[data-tool="finder"]').click();
    expect(ran).toEqual(["finder"]);
    expect(q('[data-tool="finder"]').title).toContain("F7");
    saveToolbar({ items: ["print"], labels: false });
    renderToolbar(() => undefined);
    expect(q("#btn-reply").classList.contains("hidden")).toBe(true);
    expect(q("#toolbar").classList.contains("no-labels")).toBe(true);
  });
  it("changes the order in the window", () => {
    openToolbarSettings(() => undefined);
    q('[data-row="1"] [data-move="-1"]').click();
    q("#toolbar-settings [data-save]").click();
    expect(JSON.parse(localStorage.getItem("batmail.toolbar")!).items.slice(0, 3)).toEqual(["new", "|", "getMail"]);
  });
});
