// The toolbar under the menu: which buttons it has and in what order. The eight buttons of the
// default bar are in index.html (other code uses their ids); the rest are made here when chosen.
import { t, type Key } from "./i18n";
import { hintFor, type Command } from "./lib/shortcuts";

/** Buttons by id: name, icon (for those made here) and the command whose key the tooltip shows. */
export const TOOLS = {
  getMail: { name: "tb.getMail", title: "tb.getMail.title", command: "getMail" },
  sendQueued: { name: "tc.sendQueued", icon: "⇪", command: "sendQueued" },
  new: { name: "tb.new", title: "tb.new.title", command: "new" },
  reply: { name: "tb.reply", title: "tb.reply.title", command: "reply" },
  replyAll: { name: "tb.replyAll", title: "tb.replyAll.title", command: "replyAll" },
  forward: { name: "tb.forward", title: "tb.forward.title", command: "forward" },
  deleteServer: { name: "tc.deleteServer", title: "msg.deleteServerTitle" },
  delete: { name: "tc.delete", icon: "⌫", command: "delete" },
  markRead: { name: "tc.markRead", icon: "✓", command: "markRead" },
  star: { name: "tc.star", icon: "☆", command: "star" },
  park: { name: "tc.park", icon: "⚑", command: "park" },
  nextUnread: { name: "tc.nextUnread", icon: "⇥", command: "nextUnread" },
  print: { name: "tc.print", icon: "⎙", command: "print" },
  source: { name: "tc.source", icon: "≡", command: "source" },
  finder: { name: "tc.finder", icon: "⌕", command: "finder" },
  contacts: { name: "tc.contacts", icon: "☷", command: "contacts" },
  notes: { name: "tc.notes", icon: "❏", command: "notes" },
  lock: { name: "tc.lock", icon: "⊘", command: "lock" },
  import: { name: "tb.import", title: "tb.import.title" },
  export: { name: "tb.export", title: "tb.export.title" },
} as const satisfies Record<string, { name: Key; title?: Key; icon?: string; command?: Command }>;
export type ToolId = keyof typeof TOOLS;
type Tool = { name: Key; title?: Key; icon?: string; command?: Command };
export const toolOf = (id: ToolId): Tool => TOOLS[id];
/** Buttons made here that work on the chosen messages. */
export const NEEDS_MESSAGE: readonly ToolId[] = ["delete", "markRead", "star", "park", "print", "source"];

export interface ToolbarSettings {
  /** Buttons in order; "|" is a line. */
  items: (ToolId | "|")[];
  labels: boolean;
}
export const DEFAULT_TOOLBAR: ToolbarSettings = {
  items: ["getMail", "|", "new", "|", "reply", "replyAll", "forward", "deleteServer", "|", "import", "export"], labels: true,
};

const KEY = "batmail.toolbar";
/** Unknown and repeated buttons are dropped, as are lines at the ends or next to each other. */
export function parseToolbar(json: string | null): ToolbarSettings {
  let raw: { items?: unknown; labels?: unknown } | null = null;
  try { raw = JSON.parse(json ?? "null"); } catch { /* the default below */ }
  if (!raw || !Array.isArray(raw.items)) return structuredClone(DEFAULT_TOOLBAR);
  const items: ToolbarSettings["items"] = [];
  for (const x of raw.items as unknown[]) {
    if (x === "|" ? items.length > 0 && items.at(-1) !== "|" : typeof x === "string" && Object.hasOwn(TOOLS, x) && !items.includes(x as ToolId)) items.push(x as ToolId | "|");
  }
  if (items.at(-1) === "|") items.pop();
  return { items, labels: raw.labels !== false };
}
export const loadToolbar = (): ToolbarSettings => parseToolbar(localStorage.getItem(KEY));
export const saveToolbar = (s: ToolbarSettings): void => localStorage.setItem(KEY, JSON.stringify(s));

export const buttonFor = (id: ToolId): HTMLButtonElement | null => document.querySelector(`#toolbar [data-tool="${id}"]`);

function make(id: ToolId, run: (command: Command) => void): HTMLButtonElement {
  const tool = toolOf(id), b = document.createElement("button");
  b.className = "tool-btn disabled:opacity-40";
  b.dataset.tool = id;
  b.disabled = NEEDS_MESSAGE.includes(id);
  const icon = Object.assign(document.createElement("span"), { className: "act-icon own-glyph text-lg leading-none", textContent: tool.icon ?? "" });
  icon.setAttribute("aria-hidden", "true");
  b.append(icon, document.createElement("span"));
  b.addEventListener("click", () => run(tool.command!));
  return b;
}

/** Puts the chosen buttons on the bar, before the status texts, with names and keys as they are now. */
export function renderToolbar(run: (command: Command) => void): void {
  const bar = document.getElementById("toolbar");
  if (!bar) return;
  const { items, labels } = loadToolbar();
  bar.classList.toggle("no-labels", !labels);
  bar.querySelectorAll("[data-line]").forEach((x) => x.remove());
  for (const b of bar.querySelectorAll<HTMLElement>("[data-tool]")) b.classList.toggle("hidden", !items.includes(b.dataset.tool as ToolId));
  const end = document.getElementById("import-file");
  for (const id of items) {
    if (id === "|") {
      const line = Object.assign(document.createElement("span"), { className: "w-px h-6 bg-slate-300 mx-1" });
      line.dataset.line = "";
      bar.insertBefore(line, end);
      continue;
    }
    const tool = toolOf(id), b = buttonFor(id) ?? make(id, run), key = tool.command ? hintFor(tool.command) : "";
    b.title = t(tool.title ?? tool.name) + (key ? ` (${key})` : "");
    if (tool.icon) b.lastElementChild!.textContent = t(tool.name);
    if (!labels) b.setAttribute("aria-label", t(tool.name)); else b.removeAttribute("aria-label");
    bar.insertBefore(b, end);
  }
}
