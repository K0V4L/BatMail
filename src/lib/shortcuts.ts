// Keyboard: the shortcuts of The Bat! next to the macOS ones. Ctrl of The Bat! is ⌘ or ⌃ here.

export type Command =
  | "getMail" | "sendQueued" | "new" | "reply" | "replyAll" | "replySelection" | "replyNoQuote" | "forward" | "editAsNew" | "source"
  | "search" | "finder" | "contacts" | "rules" | "send" | "saveDraft" | "close"
  | "delete" | "markRead" | "markUnread" | "star" | "park" | "selectAll" | "nextUnread" | "prevUnread"
  | "print" | "expand" | "collapse"
  | "up" | "down" | "first" | "last";

type Keys = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey">;

/** Commands on the message list: not while typing, writing a message or in a dialog. */
export const LIST_COMMANDS: ReadonlySet<Command> = new Set<Command>([
  "delete", "markRead", "markUnread", "star", "park", "selectAll", "nextUnread", "prevUnread", "expand", "collapse", "up", "down", "first", "last",
]);

/** `+` joins modifiers in the order mod, alt, shift. */
const KEYS: Record<string, Command> = {
  "f2": "getMail", "mod+shift+n": "getMail", "shift+f2": "sendQueued",
  "mod+n": "new",
  "mod+r": "reply", "mod+f5": "reply", "mod+shift+r": "replyAll", "mod+shift+f5": "replyAll",
  "f4": "replySelection", "shift+f4": "replyNoQuote",
  "mod+j": "forward", "shift+f5": "forward", "alt+f6": "editAsNew",
  "mod+f": "search", "f7": "finder", "mod+shift+f": "finder", "f9": "source", "mod+p": "print", "f8": "contacts", "mod+shift+s": "rules",
  "mod+enter": "send", "mod+s": "saveDraft", "escape": "close",
  "delete": "delete", "backspace": "delete", "mod+backspace": "delete",
  "mod+m": "markRead", "mod+u": "markUnread", "mod+g": "star", "mod+shift+j": "park", "mod+a": "selectAll",
  "mod+alt+arrowright": "nextUnread", "mod+alt+arrowleft": "prevUnread",
  // Open and close a thread.
  "arrowright": "expand", "arrowleft": "collapse",
  "arrowup": "up", "arrowdown": "down", "home": "first", "end": "last",
  // Shift extends the selection.
  "shift+arrowup": "up", "shift+arrowdown": "down", "shift+home": "first", "shift+end": "last",
};

export function shortcutFor(e: Keys): Command | null {
  const mods = [e.metaKey || e.ctrlKey ? "mod" : "", e.altKey ? "alt" : "", e.shiftKey ? "shift" : ""].filter(Boolean);
  return KEYS[[...mods, e.key.toLowerCase()].join("+")] ?? null;
}
