// POP3 dispatcher (Account menu in The Bat!): what waits on the server, chosen message by message.
import { html, SafeHtml } from "./lib/html";
import { locale, t } from "./i18n";
import { confirmed } from "./lib/confirm";

export interface RemoteMessage {
  uidl: string; size: number; from_name: string; from_email: string; subject: string; date_ts: number;
  here: "new" | "downloaded" | "skipped";
}
export type Wish = "download" | "delete" | "download_delete" | "skip";
export interface Order { uidl: string; wish: Wish }
export interface Dispatched { downloaded: number; deleted: number; skipped: number; missing: number; unreadable: number }
export interface DispatcherApi {
  list(email: string): Promise<RemoteMessage[]>;
  peek(email: string, uidl: string): Promise<string | null>;
  dispatch(email: string, orders: Order[]): Promise<Dispatched>;
}

export interface Marks { get: boolean; del: boolean; skip: boolean }
const wishOf = (m: Marks): Wish | null => (m.get && m.del ? "download_delete" : m.get ? "download" : m.del ? "delete" : m.skip ? "skip" : null);

export function ordersOf(marks: Map<string, Marks>): Order[] {
  return [...marks].flatMap(([uidl, m]) => { const wish = wishOf(m); return wish ? [{ uidl, wish }] : []; });
}

/** Which boxes make sense: nothing is downloaded twice, and only new mail can be skipped. */
export const allowed = (m: RemoteMessage): Marks => ({ get: m.here !== "downloaded", del: true, skip: m.here === "new" });

/** Messages that would be gone everywhere: deleted on the server without a copy here. */
export const lostBy = (orders: Order[], list: RemoteMessage[]): RemoteMessage[] =>
  list.filter((m) => m.here !== "downloaded" && orders.some((o) => o.uidl === m.uidl && o.wish === "delete"));

export const sizeText = (n: number): string => (n >= 1048576 ? `${(n / 1048576).toLocaleString(locale(), { maximumFractionDigits: 1 })} MB` : `${Math.max(1, Math.round(n / 1024))} kB`);
const errorText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const COLUMNS = ["get", "del", "skip"] as const;

/** Opens the dispatcher; `changed` runs after every session that may have brought mail. */
export function openDispatcher(email: string, api: DispatcherApi, changed: (r: Dispatched) => Promise<void>): void {
  if (document.getElementById("dispatcher")) return;
  let list: RemoteMessage[] = [];
  let marks = new Map<string, Marks>();
  let busy = false;
  const button = "px-3 py-1.5 rounded border border-slate-300 bg-white hover:bg-slate-100 font-medium disabled:opacity-40";
  const box = document.createElement("div");
  box.id = "dispatcher";
  box.className = "fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4";
  box.innerHTML = html`<div role="dialog" aria-modal="true" aria-labelledby="pd-title" class="bg-white text-slate-800 rounded-lg shadow-xl w-full max-w-5xl max-h-full flex flex-col p-4 gap-3 text-xs">
    <h2 id="pd-title" class="text-sm font-semibold text-slate-900">${t("pd.title", { email })}</h2>
    <p class="text-slate-500">${t("pd.note")}</p>
    <label class="flex items-center gap-2"><input id="pd-new" type="checkbox" /> ${t("pd.onlyNew")}</label>
    <div class="h-80 overflow-auto border border-slate-200 rounded">
      <table class="w-full"><thead class="sticky top-0 bg-slate-100 text-slate-600"><tr>
        ${COLUMNS.map((c) => html`<th class="p-1.5 font-medium whitespace-nowrap"><label class="flex flex-col items-center gap-1">${t(`pd.${c}`)}<input type="checkbox" data-all="${c}" /></label></th>`)}
        <th class="p-1.5 text-left font-medium">${t("pd.from")}</th><th class="p-1.5 text-left font-medium">${t("pd.subject")}</th>
        <th class="p-1.5 text-left font-medium">${t("pd.date")}</th><th class="p-1.5 text-right font-medium">${t("pd.size")}</th><th class="p-1.5 text-left font-medium">${t("pd.here")}</th><th></th>
      </tr></thead><tbody id="pd-rows"></tbody></table>
    </div>
    <pre id="pd-peek" class="hidden max-h-40 overflow-auto whitespace-pre-wrap border border-slate-200 rounded p-2"></pre>
    <p id="pd-status" class="min-h-[1rem] text-slate-600" role="status"></p>
    <div class="flex gap-2 justify-end">
      <button id="pd-refresh" class="${button}">${t("pd.refresh")}</button>
      <button id="pd-close" class="${button}">${t("pd.close")}</button>
      <button id="pd-run" class="px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white font-medium disabled:opacity-40">${t("pd.run")}</button>
    </div>
  </div>`.value;
  document.body.append(box);
  const $ = <T extends HTMLElement>(id: string): T => box.querySelector<T>(`#${id}`)!;
  const status = (text: string, bad = false): void => { $("pd-status").textContent = text; $("pd-status").classList.toggle("text-red-600", bad); };
  const shown = (): RemoteMessage[] => ($<HTMLInputElement>("pd-new").checked ? list.filter((m) => m.here === "new") : list);

  const draw = (): void => {
    const rows = shown();
    $("pd-rows").innerHTML = rows.length ? rows.map((m) => {
      const can = allowed(m), is = marks.get(m.uidl)!;
      return html`<tr class="border-t border-slate-200">
        ${COLUMNS.map((c) => html`<td class="p-1.5 text-center"><input type="checkbox" data-mark="${c}" data-uidl="${m.uidl}" aria-label="${t(`pd.${c}`)}: ${m.subject}" ${new SafeHtml(`${is[c] ? "checked" : ""} ${can[c] ? "" : "disabled"}`)} /></td>`)}
        <td class="p-1.5 max-w-[12rem] truncate" title="${m.from_email}">${m.from_name || m.from_email || "?"}</td>
        <td class="p-1.5 max-w-[20rem] truncate" title="${m.subject}">${m.subject || t(m.from_email ? "comp.noSubject" : "pd.noHeader")}</td>
        <td class="p-1.5 whitespace-nowrap">${m.date_ts ? new Date(m.date_ts * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" }) : ""}</td>
        <td class="p-1.5 text-right whitespace-nowrap">${sizeText(m.size)}</td>
        <td class="p-1.5 whitespace-nowrap ${m.here === "new" ? "font-semibold" : "text-slate-500"}">${t(`pd.is.${m.here}`)}</td>
        <td class="p-1.5"><button data-peek="${m.uidl}" class="underline text-sky-600">${t("pd.peek")}</button></td></tr>`.value;
    }).join("") : html`<tr><td colspan="9" class="p-3 text-slate-500">${busy ? "" : t("pd.none")}</td></tr>`.value;
    for (const all of box.querySelectorAll<HTMLInputElement>("[data-all]")) {
      const c = all.dataset.all as keyof Marks, may = rows.filter((m) => allowed(m)[c]);
      all.disabled = !may.length;
      all.checked = may.length > 0 && may.every((m) => marks.get(m.uidl)![c]);
    }
    $<HTMLButtonElement>("pd-run").disabled = busy || !ordersOf(marks).length;
    $<HTMLButtonElement>("pd-refresh").disabled = $<HTMLButtonElement>("pd-close").disabled = busy;
  };
  const mark = (m: RemoteMessage, c: keyof Marks, on: boolean): void => {
    if (!allowed(m)[c]) return;
    const is = marks.get(m.uidl)!;
    is[c] = on;
    // Skipping means leaving the message alone, so it excludes the other two.
    if (on && c === "skip") is.get = is.del = false;
    else if (on) is.skip = false;
  };
  const session = async (text: string, run: () => Promise<void>): Promise<void> => {
    if (busy) return;
    busy = true;
    status(text);
    draw();
    try { await run(); } catch (e) { status(errorText(e), true); } finally { busy = false; draw(); }
  };
  const read = async (): Promise<void> => {
    list = await api.list(email);
    marks = new Map(list.map((m) => [m.uidl, { get: false, del: false, skip: false }]));
  };
  const close = (): void => {
    if (busy) return;
    document.removeEventListener("keydown", onKey, true);
    box.remove();
  };
  const onKey = (e: KeyboardEvent): void => {
    e.stopPropagation();
    if (e.key === "Escape") { e.preventDefault(); close(); }
  };
  document.addEventListener("keydown", onKey, true);

  box.addEventListener("change", (e) => {
    const el = e.target as HTMLInputElement;
    if (el.dataset.mark) mark(list.find((m) => m.uidl === el.dataset.uidl)!, el.dataset.mark as keyof Marks, el.checked);
    else if (el.dataset.all) for (const m of shown()) mark(m, el.dataset.all as keyof Marks, el.checked);
    draw();
  });
  $("pd-rows").addEventListener("click", (e) => {
    const uidl = (e.target as HTMLElement).closest<HTMLElement>("[data-peek]")?.dataset.peek;
    if (uidl) void session(t("pd.reading"), async () => {
      const text = await api.peek(email, uidl);
      $("pd-peek").classList.remove("hidden");
      $("pd-peek").textContent = text?.trim() || t("pd.noPeek");
      status("");
    });
  });
  $("pd-refresh").addEventListener("click", () => void session(t("pd.reading"), async () => { await read(); status(t("pd.count", { n: list.length })); }));
  $("pd-close").addEventListener("click", close);
  $("pd-run").addEventListener("click", async () => {
    const orders = ordersOf(marks);
    const deleted = orders.filter((o) => o.wish === "delete" || o.wish === "download_delete").length;
    const lost = lostBy(orders, list).length;
    if (deleted && !await confirmed(t("pd.confirm", { n: deleted }) + (lost ? `\n\n${t("pd.confirmLost", { n: lost })}` : ""))) return;
    void session(t("pd.working"), async () => {
      const r = await api.dispatch(email, orders);
      const done = t("pd.done", { downloaded: r.downloaded, deleted: r.deleted }) + (r.unreadable ? ` ${t("pd.unreadable", { n: r.unreadable })}` : "");
      await changed(r);
      await read();
      status(done, r.unreadable > 0);
    });
  });
  void session(t("pd.reading"), async () => { await read(); status(t("pd.count", { n: list.length })); });
}
