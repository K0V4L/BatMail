// SmartBat: the notepad of The Bat!. Notes live in the database, next to the mail.
import { html } from "./lib/html";
import { locale, t } from "./i18n";
import { confirmed } from "./lib/confirm";

export interface Note { id: number; body: string; updated_ts: number }
export interface NotesApi {
  list(): Promise<Note[]>;
  save(id: number | null, body: string): Promise<number>;
  remove(id: number): Promise<void>;
}

/** The first line that says something. */
export const noteTitle = (body: string): string => body.split("\n").map((l) => l.trim()).find(Boolean)?.slice(0, 80) ?? t("nb.empty");

export function matching(notes: Note[], query: string): Note[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return notes.filter((n) => words.every((w) => n.body.toLowerCase().includes(w)));
}

const SAVE_AFTER_MS = 800;

/** Opens the notepad. `mail` starts a message with the note's text. */
export async function openNotes(api: NotesApi, mail: (title: string, body: string) => void): Promise<void> {
  if (document.getElementById("notes")) return;
  let notes = await api.list();
  let current: Note | null = notes[0] ?? null;
  const box = document.createElement("div");
  box.id = "notes";
  box.className = "fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4";
  const button = "px-3 py-1.5 rounded border border-slate-300 bg-white hover:bg-slate-100 font-medium disabled:opacity-40";
  box.innerHTML = html`<div role="dialog" aria-modal="true" aria-labelledby="notes-title" class="bg-white text-slate-800 rounded-lg shadow-xl w-full max-w-3xl h-[32rem] max-h-full flex flex-col p-4 gap-3 text-xs">
    <h2 id="notes-title" class="text-sm font-semibold text-slate-900">${t("nb.title")}</h2>
    <div class="flex-1 min-h-0 flex gap-3">
      <div class="w-56 flex flex-col gap-2 min-h-0">
        <input id="notes-find" type="search" placeholder="${t("nb.find")}" aria-label="${t("nb.find")}" class="bg-white border border-slate-300 rounded px-2 py-1" />
        <ul id="notes-list" class="flex-1 overflow-y-auto border border-slate-200 rounded"></ul>
      </div>
      <textarea id="notes-text" aria-label="${t("nb.text")}" placeholder="${t("nb.write")}" class="flex-1 resize-none bg-white border border-slate-300 rounded p-2 leading-relaxed"></textarea>
    </div>
    <p id="notes-status" class="text-red-600 empty:hidden" role="status"></p>
    <div class="flex gap-2">
      <button id="notes-new" class="${button}">${t("nb.new")}</button>
      <button id="notes-delete" class="${button}">${t("nb.delete")}</button>
      <button id="notes-mail" class="${button}">${t("nb.mail")}</button>
      <button id="notes-close" class="${button} ml-auto">${t("nb.close")}</button>
    </div>
  </div>`.value;
  document.body.append(box);
  const $ = <T extends HTMLElement>(id: string): T => box.querySelector<T>(`#${id}`)!;
  const text = $<HTMLTextAreaElement>("notes-text"), find = $<HTMLInputElement>("notes-find");
  const failed = (e: unknown): void => { $("notes-status").textContent = t("nb.failed", { e: e instanceof Error ? e.message : String(e) }); };

  let timer: ReturnType<typeof setTimeout> | undefined;
  let dirty = false;
  /** Saves go one after another, so a new note is never added twice. */
  let saving: Promise<void> = Promise.resolve();
  const save = (): Promise<void> => {
    clearTimeout(timer);
    if (!dirty || !current) return saving;
    dirty = false;
    const note = current, body = note.body;
    saving = saving.then(async () => {
      // An empty note that was never saved leaves nothing behind.
      if (!note.id && !body.trim()) return;
      try {
        note.id = await api.save(note.id || null, body);
        note.updated_ts = Math.floor(Date.now() / 1000);
        $("notes-status").textContent = "";
      } catch (e) {
        dirty = true;
        failed(e);
      }
    });
    return saving;
  };
  const drawList = (): void => {
    const shown = matching(notes, find.value);
    $("notes-list").innerHTML = shown.length ? shown.map((n) => html`<li><button data-note="${notes.indexOf(n)}" aria-current="${n === current}" class="w-full text-left px-2 py-1.5 border-b border-slate-200 ${n === current ? "bg-blue-600 text-white" : "hover:bg-slate-100"}">
      <span class="block truncate font-medium">${noteTitle(n.body)}</span><span class="block opacity-70">${new Date(n.updated_ts * 1000).toLocaleDateString(locale())}</span></button></li>`.value).join("")
      : html`<li class="p-2 text-slate-500">${t(notes.length ? "nb.notFound" : "nb.none")}</li>`.value;
    $<HTMLButtonElement>("notes-delete").disabled = $<HTMLButtonElement>("notes-mail").disabled = !current;
  };
  const show = (note: Note | null): void => {
    void save();
    current = note;
    text.value = note?.body ?? "";
    drawList();
  };
  const add = (body = ""): Note => {
    const note = { id: 0, body, updated_ts: Math.floor(Date.now() / 1000) };
    notes = [note, ...notes.filter((n) => n.id || n.body.trim())];
    return note;
  };
  const close = async (): Promise<boolean> => {
    await save();
    if (dirty && !await confirmed(t("nb.confirmLose"))) return false;
    document.removeEventListener("keydown", onKey, true);
    box.remove();
    return true;
  };
  const onKey = (e: KeyboardEvent): void => {
    // The shortcuts of the message list do not work under the notepad.
    e.stopPropagation();
    if (e.key === "Escape") { e.preventDefault(); void close(); }
  };
  document.addEventListener("keydown", onKey, true);

  text.addEventListener("input", () => {
    if (!current) { current = add(); }
    current.body = text.value;
    dirty = true;
    clearTimeout(timer);
    timer = setTimeout(() => void save(), SAVE_AFTER_MS);
    drawList();
  });
  find.addEventListener("input", drawList);
  $("notes-list").addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-note]");
    if (b) { show(notes[Number(b.dataset.note)]); text.focus(); }
  });
  $("notes-new").addEventListener("click", () => { find.value = ""; show(null); show(add()); text.focus(); });
  $("notes-delete").addEventListener("click", async () => {
    const note = current;
    if (!note || (note.body.trim() && !await confirmed(t("nb.confirmDelete", { title: noteTitle(note.body) })))) return;
    dirty = false;
    clearTimeout(timer);
    try {
      await saving;
      if (note.id) await api.remove(note.id);
    } catch (e) { failed(e); return; }
    notes = notes.filter((n) => n !== note);
    show(notes[0] ?? null);
  });
  $("notes-mail").addEventListener("click", async () => {
    const note = current;
    if (note && (await close())) mail(noteTitle(note.body), note.body);
  });
  $("notes-close").addEventListener("click", () => void close());
  show(current);
  text.focus();
}
