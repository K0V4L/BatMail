// Keyboard: the shortcuts of The Bat! next to the macOS ones, which the user can change. Ctrl of
// The Bat! is ⌘ or ⌃ here.

export type Command =
  | "getMail" | "sendQueued" | "new" | "reply" | "replyAll" | "replySelection" | "replyNoQuote" | "forward" | "editAsNew" | "source"
  | "search" | "finder" | "contacts" | "rules" | "send" | "saveDraft" | "close"
  | "delete" | "markRead" | "markUnread" | "star" | "park" | "selectAll" | "nextUnread" | "prevUnread"
  | "print" | "notes" | "lock" | "expand" | "collapse"
  | "up" | "down" | "first" | "last";

type Keys = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey"> & Partial<Pick<KeyboardEvent, "code" | "getModifierState">>;

/** Commands on the message list: not while typing, writing a message or in a dialog. */
export const LIST_COMMANDS: ReadonlySet<Command> = new Set<Command>([
  "delete", "markRead", "markUnread", "star", "park", "selectAll", "nextUnread", "prevUnread", "expand", "collapse", "up", "down", "first", "last",
]);

/** `+` joins modifiers in the order mod, alt, shift. */
const DEFAULTS: Record<string, Command> = {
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

/** Commands whose keys can be changed, in the order they are listed. Moving in lists and Esc stay as they are. */
export const CHANGEABLE: readonly Command[] = [
  "getMail", "sendQueued", "new", "reply", "replyAll", "replySelection", "replyNoQuote", "forward", "editAsNew", "send", "saveDraft",
  "delete", "markRead", "markUnread", "star", "park", "selectAll", "nextUnread", "prevUnread", "print", "source",
  "search", "finder", "contacts", "rules", "notes", "lock",
];

/** Keys chosen by the user, by command; a command left out keeps its default ones. */
export type Custom = Partial<Record<Command, string[]>>;

const defaultKeys = (command: Command): string[] => Object.keys(DEFAULTS).filter((k) => DEFAULTS[k] === command);
export const keysOf = (command: Command, custom: Custom): string[] => custom[command] ?? defaultKeys(command);

/** The combination pressed, e.g. `mod+shift+n`; null for a modifier alone. */
export function comboOf(e: Keys): string | null {
  const key = e.key.toLowerCase();
  // AltGr types letters such as "ą".
  if (["meta", "control", "alt", "shift", "altgraph", "dead", "capslock"].includes(key) || (!e.metaKey && e.getModifierState?.("AltGraph"))) return null;
  const mods = [e.metaKey || e.ctrlKey ? "mod" : "", e.altKey ? "alt" : "", e.shiftKey ? "shift" : ""].filter(Boolean);
  // With ⌥, macOS reports the special character instead of the letter.
  const plain = e.altKey ? e.code?.match(/^(?:Key|Digit)(.)$/)?.[1].toLowerCase() : undefined;
  return [...mods, plain ?? key].join("+");
}

/** Taken by the system or by editing text everywhere. */
const RESERVED = new Set(["c", "v", "x", "z", "q", "w", "h", ",", " ", "tab", "+", "=", "-", "0"].map((k) => `mod+${k}`).concat("mod+shift+z"));

/** Edit text too, so only commands that rest while the user types may have them. */
const WHILE_NOT_TYPING = new Set(["mod+a", "mod+backspace", "mod+delete", "mod+u", "mod+b", "mod+i"]);

/** Why `command` cannot have a combination; null when it can. */
export function refusal(combo: string, command: Command): "typing" | "reserved" | "fixed" | null {
  const owner = DEFAULTS[combo];
  if (owner && !CHANGEABLE.includes(owner)) return "fixed";
  if (RESERVED.has(combo) || (WHILE_NOT_TYPING.has(combo) && !LIST_COMMANDS.has(command))) return "reserved";
  // A key without ⌘ or ⌃ would get in the way of writing, except the function keys.
  if (!combo.startsWith("mod+") && !/(?:^|\+)f\d{1,2}$/.test(combo) && owner !== command) return "typing";
  return null;
}

/** Gives `combo` to `command`, taking it from the one that has it now. */
export function assign(custom: Custom, command: Command, combo: string): Custom {
  const next: Custom = { ...custom };
  for (const c of CHANGEABLE) if (c !== command && keysOf(c, custom).includes(combo)) next[c] = keysOf(c, custom).filter((k) => k !== combo);
  next[command] = [...keysOf(command, custom).filter((k) => k !== combo), combo];
  return next;
}
export const unassign = (custom: Custom, command: Command, combo: string): Custom => ({ ...custom, [command]: keysOf(command, custom).filter((k) => k !== combo) });
export const ownerOf = (combo: string, custom: Custom): Command | null => CHANGEABLE.find((c) => keysOf(c, custom).includes(combo)) ?? null;

const SYMBOLS: Record<string, string> = {
  mod: "⌘", alt: "⌥", shift: "⇧", enter: "↩", delete: "⌦", backspace: "⌫", arrowright: "→", arrowleft: "←", arrowup: "↑", arrowdown: "↓", home: "Home", end: "End",
};
/** `mod+shift+n` as ⇧⌘N. */
export function pretty(combo: string): string {
  // ⌘M minimizes the window on a Mac, so only ⌃M gets here.
  if (combo === "mod+m") return "⌃M";
  // "+" itself may be the key.
  const parts = combo.split(/\+(?=.)/), key = parts.pop() ?? "";
  return ["alt", "shift", "mod"].filter((m) => parts.includes(m)).map((m) => SYMBOLS[m]).join("") + (SYMBOLS[key] ?? key.toUpperCase());
}

const KEY = "batmail.shortcuts";
export function parseCustom(json: string | null): Custom {
  try {
    const raw: unknown = JSON.parse(json ?? "{}");
    if (!raw || typeof raw !== "object") return {};
    return Object.fromEntries(Object.entries(raw).filter(([c, keys]) => CHANGEABLE.includes(c as Command) && Array.isArray(keys))
      .map(([c, keys]) => [c, (keys as unknown[]).filter((k): k is string => typeof k === "string" && refusal(k, c as Command) === null)]));
  } catch { return {}; }
}
let current: Custom = typeof localStorage === "undefined" ? {} : parseCustom(localStorage.getItem(KEY));
export const customKeys = (): Custom => current;
export function setCustomKeys(custom: Custom): void {
  current = custom;
  localStorage.setItem(KEY, JSON.stringify(custom));
}
// The windows with single messages follow a change made in the main one.
if (typeof window !== "undefined") window.addEventListener("storage", (e) => { if (e.key === KEY) current = parseCustom(e.newValue); });

/** The key shown next to a command in menus. */
export const hintFor = (command: Command): string => { const [first] = keysOf(command, current); return first ? pretty(first) : ""; };

export function shortcutFor(e: Keys, custom: Custom = current): Command | null {
  const combo = comboOf(e);
  if (combo === null) return null;
  const fixed = DEFAULTS[combo];
  return fixed && !CHANGEABLE.includes(fixed) ? fixed : ownerOf(combo, custom);
}
