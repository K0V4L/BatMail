import { describe, expect, it } from "vitest";
import { replyRecipients } from "../src/lib/reply";
import { afterRemoval, nextUnread, range } from "../src/lib/selection";
import { LIST_COMMANDS, shortcutFor } from "../src/lib/shortcuts";
import { quote } from "../src/lib/templates";

const key = (k: string, m: Partial<Record<"metaKey" | "ctrlKey" | "shiftKey" | "altKey", boolean>> = {}) =>
  ({ key: k, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...m });

describe("selecting messages", () => {
  const ids = [5, 9, 2, 7];
  it("takes a range in list order, whichever way it is drawn", () => {
    expect(range(ids, 9, 7)).toEqual([9, 2, 7]);
    expect(range(ids, 7, 9)).toEqual([9, 2, 7]);
    expect(range(ids, null, 2)).toEqual([2]);
    expect(range(ids, 1, 2)).toEqual([2]);
  });
  it("moves on to the next message after deleting, or back at the end", () => {
    expect(afterRemoval(ids, new Set([5, 2]))).toBe(7);
    expect(afterRemoval(ids, new Set([2, 7]))).toBe(9);
    expect(afterRemoval(ids, new Set(ids))).toBeNull();
  });
  it("finds unread messages both ways and wraps round", () => {
    const rows = [{ id: 1, seen: false }, { id: 2, seen: true }, { id: 3, seen: false }];
    expect(nextUnread(rows, 1, 1)).toBe(3);
    expect(nextUnread(rows, 3, 1)).toBe(1);
    expect(nextUnread(rows, 1, -1)).toBe(3);
    expect(nextUnread(rows, null, 1)).toBe(1);
    expect(nextUnread(rows, null, -1)).toBe(3);
    expect(nextUnread([{ id: 1, seen: false }], 1, 1)).toBeNull();
    expect(nextUnread([], null, 1)).toBeNull();
  });
});

describe("shortcuts", () => {
  it("takes the keys of The Bat! and of macOS", () => {
    expect(shortcutFor(key("F2"))).toBe("getMail");
    expect(shortcutFor(key("F9"))).toBe("source");
    expect(shortcutFor(key("F2", { shiftKey: true }))).toBe("sendQueued");
    expect(shortcutFor(key("F5", { ctrlKey: true, shiftKey: true }))).toBe("replyAll");
    expect(shortcutFor(key("R", { metaKey: true, shiftKey: true }))).toBe("replyAll");
    expect(shortcutFor(key("Enter", { metaKey: true }))).toBe("send");
    expect(shortcutFor(key("ArrowRight", { metaKey: true, altKey: true }))).toBe("nextUnread");
  });
  it("leaves other combinations alone", () => {
    expect(shortcutFor(key("Delete", { shiftKey: true }))).toBeNull();
    expect(shortcutFor(key("a"))).toBeNull();
    expect(shortcutFor(key("Enter"))).toBeNull();
  });
  it("never deletes or selects mail while typing", () => {
    for (const k of [key("Backspace"), key("a", { metaKey: true }), key("Home")]) expect(LIST_COMMANDS.has(shortcutFor(k)!)).toBe(true);
  });
});

describe("reply recipients", () => {
  const own = new Set(["me@x.pl"]);
  const m = { from_email: "anna@x.pl", to: ["Ja <me@x.pl>", "Jan <jan@x.pl>"], cc: ["Ewa <ewa@x.pl>", "ANNA@x.pl"] };
  it("keeps Cc in Cc", () => {
    expect(replyRecipients(m, own, true)).toEqual({ to: ["anna@x.pl", "jan@x.pl"], cc: ["ewa@x.pl"] });
    expect(replyRecipients(m, own, false)).toEqual({ to: ["anna@x.pl"], cc: [] });
  });
  it("answers my own message to the people it went to", () => {
    // Reply-To replaces the sender, but not when I answer my own message.
    expect(replyRecipients({ ...m, reply_to: ["Biuro <biuro@x.pl>"] }, own, false)).toEqual({ to: ["biuro@x.pl"], cc: [] });
    expect(replyRecipients({ from_email: "me@x.pl", to: ["jan@x.pl"], cc: ["ewa@x.pl"] }, own, true)).toEqual({ to: ["jan@x.pl"], cc: ["ewa@x.pl"] });
    expect(replyRecipients({ from_email: "me@x.pl", to: ["me@x.pl"], cc: [] }, own, false)).toEqual({ to: ["me@x.pl"], cc: [] });
  });
});

it("quotes nothing when there is nothing to quote", () => expect(quote("\n")).toBe(""));
