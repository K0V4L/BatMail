// Visual editor for Sorting Office filters. It edits `config.filters` in place and reports changes,
// so the JSON view stays the single source of truth.
import { html, SafeHtml } from "./lib/html";
import { t, type Key } from "./i18n";
import type { FilterAction, FilterCondition, FilterDef } from "./lib/types";

const FIELDS: [string, Key][] = [["from", "fe.from"], ["recipients", "fe.recipients"], ["subject", "fe.subject"], ["body", "fe.body"], ["has_attachment", "fe.attachment"]];
const OPS: [string, Key][] = [["contains", "fe.contains"], ["equals", "fe.equals"], ["starts_with", "fe.startsWith"], ["ends_with", "fe.endsWith"]];
const ACTIONS: [string, Key][] = [["add_label", "fe.addLabel"], ["remove_label", "fe.removeLabel"], ["mark_read", "fe.markRead"], ["star", "fe.star"], ["set_color", "fe.setColor"]];
export const COLORS: [string, Key][] = [["green", "fe.c.green"], ["blue", "fe.c.blue"], ["red", "fe.c.red"], ["yellow", "fe.c.yellow"], ["purple", "fe.c.purple"], ["gray", "fe.c.gray"]];

/** Option labels are dictionary keys, shown in the current language. */
const select = (cls: string, opts: [string, Key][], value: string, attrs: string): SafeHtml =>
  html`<select class="${cls} bg-white border border-slate-300 rounded px-1.5 py-1" ${new SafeHtml(attrs)}>${opts.map(([v, l]) => html`<option value="${v}" ${v === value ? "selected" : ""}>${t(l)}</option>`)}</select>`;

function conditionRow(c: FilterCondition, fi: number, ci: number): SafeHtml {
  const at = `data-f="${fi}" data-c="${ci}"`;
  const field = c.type === "has_attachment" ? "has_attachment" : c.field;
  const rest = c.type === "has_attachment"
    ? select("", [["true", "fe.withAttachment"], ["false", "fe.withoutAttachment"]], String(c.value !== false), `${at} data-k="attach"`)
    : html`${select("", OPS, c.op, `${at} data-k="op"`)}
        <input type="text" value="${c.value}" placeholder="${t("fe.value")}" aria-label="${t("fe.valueAria")}" class="flex-1 min-w-0 bg-white border border-slate-300 rounded px-2 py-1" ${new SafeHtml(`${at} data-k="value"`)} />
        <label class="flex items-center gap-1 text-slate-500"><input type="checkbox" ${c.negate ? "checked" : ""} ${new SafeHtml(`${at} data-k="negate"`)} /> ${t("fe.not")}</label>`;
  return html`<div class="flex items-center gap-1.5">
    ${select("", FIELDS, field, `${at} data-k="field"`)}${rest}
    <button type="button" class="px-1.5 text-slate-400 hover:text-red-600" aria-label="${t("fe.delCond")}" ${new SafeHtml(`data-del-cond data-f="${fi}" data-c="${ci}"`)}>✕</button>
  </div>`;
}

function actionRow(a: FilterAction, fi: number, ai: number): SafeHtml {
  const at = `data-f="${fi}" data-a="${ai}"`;
  let param: SafeHtml = html``;
  if (a.type === "add_label" || a.type === "remove_label") {
    param = html`<input type="text" value="${a.label}" placeholder="${t("fe.labelName")}" aria-label="${t("fe.labelAria")}" class="flex-1 min-w-0 bg-white border border-slate-300 rounded px-2 py-1" ${new SafeHtml(`${at} data-k="label"`)} />`;
  } else if (a.type === "set_color") {
    param = select("", COLORS, a.color, `${at} data-k="color"`);
  }
  return html`<div class="flex items-center gap-1.5">
    ${select("", ACTIONS, a.type, `${at} data-k="atype"`)}${param}
    <button type="button" class="px-1.5 text-slate-400 hover:text-red-600" aria-label="${t("fe.delAct")}" ${new SafeHtml(`data-del-act data-f="${fi}" data-a="${ai}"`)}>✕</button>
  </div>`;
}

function filterCard(f: FilterDef, fi: number, total: number): SafeHtml {
  return html`<li class="border border-slate-200 rounded-lg p-2.5 space-y-2 bg-white">
    <div class="flex items-center gap-2">
      <input type="checkbox" ${f.enabled === false ? "" : "checked"} aria-label="${t("fe.enabled")}" ${new SafeHtml(`data-f="${fi}" data-k="enabled"`)} />
      <input type="text" value="${f.name ?? ""}" placeholder="${t("fe.name")}" aria-label="${t("fe.name")}" class="flex-1 font-semibold bg-white border border-slate-300 rounded px-2 py-1" ${new SafeHtml(`data-f="${fi}" data-k="name"`)} />
      <button type="button" class="px-1.5 text-slate-500 hover:text-slate-900 disabled:opacity-30" aria-label="${t("fe.up")}" ${fi === 0 ? "disabled" : ""} ${new SafeHtml(`data-move="-1" data-f="${fi}"`)}>↑</button>
      <button type="button" class="px-1.5 text-slate-500 hover:text-slate-900 disabled:opacity-30" aria-label="${t("fe.down")}" ${fi === total - 1 ? "disabled" : ""} ${new SafeHtml(`data-move="1" data-f="${fi}"`)}>↓</button>
      <button type="button" class="px-1.5 text-slate-400 hover:text-red-600" aria-label="${t("fe.delFilter")}" ${new SafeHtml(`data-del-filter data-f="${fi}"`)}>🗑</button>
    </div>
    <div class="flex items-center gap-1.5 text-slate-600">${t("fe.if")}
      ${select("", [["all", "fe.all"], ["any", "fe.any"]], f.mode ?? "all", `data-f="${fi}" data-k="mode"`)} ${t("fe.conditions")}</div>
    <div class="space-y-1.5 pl-3">${f.conditions.map((c, ci) => conditionRow(c, fi, ci))}
      <button type="button" class="text-blue-700 hover:underline" ${new SafeHtml(`data-add-cond data-f="${fi}"`)}>${t("fe.addCond")}</button></div>
    <div class="text-slate-600">${t("fe.then")}</div>
    <div class="space-y-1.5 pl-3">${f.actions.map((a, ai) => actionRow(a, fi, ai))}
      <button type="button" class="text-blue-700 hover:underline" ${new SafeHtml(`data-add-act data-f="${fi}"`)}>${t("fe.addAct")}</button></div>
    <label class="flex items-center gap-1.5 text-slate-600"><input type="checkbox" ${f.stop ? "checked" : ""} ${new SafeHtml(`data-f="${fi}" data-k="stop"`)} /> ${t("fe.stop")}</label>
  </li>`;
}

function uniqueId(filters: FilterDef[]): string {
  let n = filters.length + 1;
  while (filters.some((f) => f.id === `filtr_${n}`)) n++;
  return `filtr_${n}`;
}

/** Calls `onChange` after every edit; re-renders only when the structure changes. */
export function mountFilterEditor(root: HTMLElement, getFilters: () => FilterDef[], onChange: () => void): { render: () => void } {
  const render = () => {
    const filters = getFilters();
    root.innerHTML = filters.map((f, i) => filterCard(f, i, filters.length).value).join("") ||
      `<li class="text-slate-400">${t("fe.none")}</li>`;
  };
  const edit = (fn: (filters: FilterDef[]) => void, rerender: boolean) => { fn(getFilters()); onChange(); if (rerender) render(); };

  root.addEventListener("input", (e) => {
    const t = e.target as HTMLInputElement | HTMLSelectElement;
    if (t.tagName === "SELECT" || t.type === "checkbox") return; // handled by "change"
    applyField(t, false);
  });
  root.addEventListener("change", (e) => applyField(e.target as HTMLInputElement | HTMLSelectElement, true));

  function applyField(t: HTMLInputElement | HTMLSelectElement, rerender: boolean): void {
    const k = t.dataset.k;
    if (!k || t.dataset.f === undefined) return;
    const fi = Number(t.dataset.f), ci = Number(t.dataset.c), ai = Number(t.dataset.a);
    const checked = (t as HTMLInputElement).checked;
    edit((filters) => {
      const f = filters[fi];
      if (!f) return;
      const c = f.conditions[ci], a = f.actions[ai];
      switch (k) {
        case "enabled": f.enabled = checked; break;
        case "name": f.name = t.value; break;
        case "mode": f.mode = t.value as "all" | "any"; break;
        case "stop": f.stop = checked; break;
        case "field":
          f.conditions[ci] = t.value === "has_attachment"
            ? { type: "has_attachment", value: true }
            : { type: "text", field: t.value as never, op: c?.type === "text" ? c.op : "contains", value: c?.type === "text" ? c.value : "" };
          break;
        case "op": if (c?.type === "text") c.op = t.value as never; break;
        case "value": if (c?.type === "text") c.value = t.value; break;
        case "negate": if (c?.type === "text") c.negate = checked; break;
        case "attach": if (c?.type === "has_attachment") c.value = t.value === "true"; break;
        case "atype":
          f.actions[ai] = t.value === "add_label" || t.value === "remove_label" ? { type: t.value, label: a && "label" in a ? a.label : "" }
            : t.value === "set_color" ? { type: "set_color", color: "green" }
            : { type: t.value as "mark_read" | "star" };
          break;
        case "label": if (a && "label" in a) a.label = t.value; break;
        case "color": if (a?.type === "set_color") a.color = t.value; break;
      }
    }, rerender && ["field", "atype", "mode"].includes(k));
  }

  root.addEventListener("click", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("button");
    if (!el) return;
    const fi = Number(el.dataset.f);
    if ("delFilter" in el.dataset) edit((fs) => { fs.splice(fi, 1); }, true);
    else if ("delCond" in el.dataset) edit((fs) => { fs[fi]?.conditions.splice(Number(el.dataset.c), 1); }, true);
    else if ("delAct" in el.dataset) edit((fs) => { fs[fi]?.actions.splice(Number(el.dataset.a), 1); }, true);
    else if ("addCond" in el.dataset) edit((fs) => { fs[fi]?.conditions.push({ type: "text", field: "subject", op: "contains", value: "" }); }, true);
    else if ("addAct" in el.dataset) edit((fs) => { fs[fi]?.actions.push({ type: "star" }); }, true);
    else if (el.dataset.move) {
      const to = fi + Number(el.dataset.move);
      edit((fs) => { if (to >= 0 && to < fs.length) [fs[fi], fs[to]] = [fs[to], fs[fi]]; }, true);
    }
  });

  return { render };
}

export function newFilter(filters: FilterDef[]): FilterDef {
  return { id: uniqueId(filters), name: t("fe.newName"), enabled: true, mode: "all", conditions: [{ type: "text", field: "subject", op: "contains", value: "" }], actions: [{ type: "add_label", label: "" }] };
}
