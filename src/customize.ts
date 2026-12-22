// Options > Keyboard shortcuts and Options > Toolbar.
import { html } from "./lib/html";
import { t, type Key } from "./i18n";
import { assign, CHANGEABLE, comboOf, customKeys, keysOf, ownerOf, pretty, refusal, setCustomKeys, unassign, type Command, type Custom } from "./lib/shortcuts";
import { DEFAULT_TOOLBAR, loadToolbar, saveToolbar, toolOf, TOOLS, type ToolbarSettings, type ToolId } from "./toolbar";

const NAMES: Partial<Record<Command, Key>> = {
  getMail: "m.getMail", sendQueued: "m.sendQueued", new: "m.newMessage", reply: "m.reply", replyAll: "m.replyAll", replySelection: "m.replySelection", replyNoQuote: "m.replyNoQuote", forward: "m.forward",
  markRead: "m.markRead", markUnread: "m.markUnread", selectAll: "m.selectAll", nextUnread: "m.nextUnread", prevUnread: "m.prevUnread", print: "pr.menu", source: "m.source",
  finder: "fd.menu", contacts: "tab.contacts", rules: "tab.rules",
};
const nameOf = (c: Command): string => t(NAMES[c] ?? (`sk.${c}` as Key));
const BUTTON = "px-3 py-1.5 rounded border border-slate-300 bg-white hover:bg-slate-100 font-medium disabled:opacity-40";
const PRIMARY = "px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white font-medium";

/** A window over the page; `onKey` sees every key first and says if it used it. */
function dialog(id: string, title: string, note: string, onKey: (e: KeyboardEvent) => boolean): { body: HTMLElement; footer: HTMLElement; status: HTMLElement; close: () => void } {
  const box = document.createElement("div");
  box.id = id;
  box.className = "fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4";
  box.innerHTML = html`<div role="dialog" aria-modal="true" aria-labelledby="${id}-title" class="bg-white text-slate-800 rounded-lg shadow-xl w-full max-w-xl max-h-full flex flex-col p-4 gap-3 text-xs">
    <h2 id="${id}-title" class="text-sm font-semibold text-slate-900">${title}</h2><p class="text-slate-500">${note}</p>
    <div class="overflow-y-auto border border-slate-200 rounded min-h-0"></div><p class="min-h-[1rem] text-slate-600" role="status"></p><div class="flex gap-2 justify-end"></div></div>`.value;
  document.body.append(box);
  const [, , body, status, footer] = box.firstElementChild!.children as unknown as HTMLElement[];
  const keys = (e: KeyboardEvent): void => {
    e.stopPropagation();
    if (onKey(e)) e.preventDefault();
    else if (e.key === "Escape") { e.preventDefault(); close(); }
  };
  const close = (): void => { document.removeEventListener("keydown", keys, true); box.remove(); };
  document.addEventListener("keydown", keys, true);
  return { body, footer, status, close };
}

/** Changes work at once; `changed` redraws the texts that name a key. */
export function openShortcuts(changed: () => void): void {
  if (document.getElementById("shortcuts")) return;
  let waiting: Command | null = null;
  const set = (custom: Custom): void => { setCustomKeys(custom); changed(); };
  const { body, footer, status, close } = dialog("shortcuts", t("sk.title"), t("sk.note"), (e) => {
    if (!waiting) return false;
    if (e.key === "Escape") { waiting = null; draw(); return true; }
    const combo = comboOf(e);
    if (combo === null) return true;
    const no = refusal(combo, waiting), key = pretty(combo);
    if (no) { status.textContent = t(`sk.${no}`, { key }); return true; }
    const owner = ownerOf(combo, customKeys());
    status.textContent = owner && owner !== waiting ? t("sk.taken", { key, name: nameOf(owner) }) : "";
    set(assign(customKeys(), waiting, combo));
    waiting = null;
    draw();
    return true;
  });
  const draw = (): void => {
    body.innerHTML = CHANGEABLE.map((c) => {
      const keys = keysOf(c, customKeys());
      return html`<div data-command="${c}" class="flex items-center gap-2 px-3 py-1.5 border-b border-slate-200">
        <span class="flex-1">${nameOf(c)}</span>
        ${keys.length ? keys.map((k) => html`<button data-drop="${k}" title="${t("sk.remove", { key: pretty(k) })}" aria-label="${t("sk.remove", { key: pretty(k) })}" class="px-1.5 py-0.5 rounded border border-slate-300 bg-slate-100">${pretty(k)} ✕</button>`) : html`<span class="text-slate-400">${t("sk.none")}</span>`}
        <button data-add class="underline text-sky-600">${t(waiting === c ? "sk.press" : "sk.add")}</button></div>`.value;
    }).join("");
  };
  body.addEventListener("click", (e) => {
    const el = e.target as HTMLElement, command = el.closest<HTMLElement>("[data-command]")?.dataset.command as Command | undefined;
    if (!command) return;
    const drop = el.closest<HTMLElement>("[data-drop]")?.dataset.drop;
    if (drop) set(unassign(customKeys(), command, drop));
    waiting = !drop && el.closest("[data-add]") ? command : null;
    status.textContent = "";
    // The clicked button is about to be redrawn; without a focused one every key still comes here.
    draw();
  });
  footer.innerHTML = html`<button data-reset class="${BUTTON} mr-auto">${t("sk.reset")}</button><button data-close class="${PRIMARY}">${t("sk.close")}</button>`.value;
  footer.querySelector("[data-reset]")!.addEventListener("click", () => { waiting = null; status.textContent = ""; set({}); draw(); });
  footer.querySelector("[data-close]")!.addEventListener("click", close);
  draw();
}

interface Row { id: ToolId; on: boolean; line: boolean }
/** The buttons on the bar in their order, then the others; a line belongs to the button before it. */
export function rowsOf(s: ToolbarSettings): Row[] {
  const rows: Row[] = [];
  for (const x of s.items) if (x === "|") rows[rows.length - 1].line = true; else rows.push({ id: x, on: true, line: false });
  for (const id of Object.keys(TOOLS) as ToolId[]) if (!rows.some((r) => r.id === id)) rows.push({ id, on: false, line: false });
  return rows;
}
export const itemsOf = (rows: Row[]): ToolbarSettings["items"] => rows.filter((r) => r.on).flatMap((r) => (r.line ? [r.id, "|" as const] : [r.id]));

export function openToolbarSettings(changed: () => void): void {
  if (document.getElementById("toolbar-settings")) return;
  const now = loadToolbar();
  let rows = rowsOf(now), labels = now.labels;
  const { body, footer, close } = dialog("toolbar-settings", t("tc.title"), t("tc.note"), () => false);
  const draw = (): void => {
    body.innerHTML = rows.map((r, i) => {
      const name = t(toolOf(r.id).name);
      return html`<div data-row="${i}" class="flex items-center gap-2 px-3 py-1.5 border-b border-slate-200">
        <label class="flex-1 flex items-center gap-2"><input type="checkbox" data-on ${r.on ? "checked" : ""} /> ${name}</label>
        <label class="flex items-center gap-1 text-slate-500"><input type="checkbox" data-after aria-label="${t("tc.line", { name })}" ${r.line ? "checked" : ""} ${r.on ? "" : "disabled"} /> ${t("tc.lineShort")}</label>
        <button data-move="-1" aria-label="${t("tc.up", { name })}" class="${BUTTON} py-0.5" ${i ? "" : "disabled"}>↑</button>
        <button data-move="1" aria-label="${t("tc.down", { name })}" class="${BUTTON} py-0.5" ${i < rows.length - 1 ? "" : "disabled"}>↓</button></div>`.value;
    }).join("");
    footer.querySelector<HTMLInputElement>("[data-labels]")!.checked = labels;
  };
  footer.innerHTML = html`<label class="mr-auto flex items-center gap-2"><input type="checkbox" data-labels /> ${t("tc.labels")}</label>
    <button data-reset class="${BUTTON}">${t("tc.reset")}</button><button data-cancel class="${BUTTON}">${t("tc.cancel")}</button><button data-save class="${PRIMARY}">${t("tc.save")}</button>`.value;
  const rowOf = (el: EventTarget | null): number => Number((el as HTMLElement).closest<HTMLElement>("[data-row]")?.dataset.row ?? -1);
  body.addEventListener("change", (e) => {
    const el = e.target as HTMLInputElement, r = rows[rowOf(el)];
    if ("on" in el.dataset) r.on = el.checked; else r.line = el.checked;
    draw();
  });
  body.addEventListener("click", (e) => {
    const move = Number((e.target as HTMLElement).closest<HTMLElement>("[data-move]")?.dataset.move ?? 0), i = rowOf(e.target);
    if (!move || !rows[i + move]) return;
    [rows[i], rows[i + move]] = [rows[i + move], rows[i]];
    draw();
    body.querySelector<HTMLElement>(`[data-row="${i + move}"] [data-move="${move}"]`)?.focus();
  });
  footer.querySelector("[data-labels]")!.addEventListener("change", (e) => { labels = (e.target as HTMLInputElement).checked; });
  footer.querySelector("[data-reset]")!.addEventListener("click", () => { rows = rowsOf(DEFAULT_TOOLBAR); labels = DEFAULT_TOOLBAR.labels; draw(); });
  footer.querySelector("[data-cancel]")!.addEventListener("click", close);
  footer.querySelector("[data-save]")!.addEventListener("click", () => { saveToolbar({ items: itemsOf(rows), labels }); changed(); close(); });
  draw();
}
