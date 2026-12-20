/** "Check for updates" window: asks GitHub Releases for a newer signed build, downloads it and restarts. */
import { isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

const AUTO_KEY = "batmail.updates.auto";
const RELEASES_URL = "https://github.com/K0V4L/BatMail/releases";

export const autoCheckEnabled = (): boolean => localStorage.getItem(AUTO_KEY) !== "off";
export function setAutoCheck(on: boolean): void {
  localStorage.setItem(AUTO_KEY, on ? "on" : "off");
}

export async function appVersion(): Promise<string> {
  return isTauri() ? getVersion() : "dev";
}

/** Human-readable size, used for the download progress line. */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

interface Dialog {
  root: HTMLDialogElement;
  status: HTMLElement;
  notes: HTMLElement;
  bar: HTMLProgressElement;
  actions: HTMLElement;
}

let dialog: Dialog | null = null;
let busy = false;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  e.textContent = text;
  return e;
}

function getDialog(): Dialog {
  if (dialog) return dialog;
  const root = el("dialog", "update-dialog");
  root.setAttribute("aria-label", "Aktualizacje BatMail");
  const title = el("h2", "text-sm font-semibold text-slate-800 mb-2", "Aktualizacje BatMail");
  const status = el("p", "text-xs text-slate-600 mb-2");
  status.setAttribute("role", "status");
  const notes = el("pre", "hidden text-xs text-slate-600 bg-slate-100 rounded p-2 mb-2 max-h-48 overflow-y-auto whitespace-pre-wrap");
  const bar = el("progress", "hidden w-full mb-2");
  bar.max = 1;
  const actions = el("div", "flex justify-end gap-2 mt-2");
  root.append(title, status, notes, bar, actions);
  root.addEventListener("cancel", (e) => { if (busy) e.preventDefault(); });
  document.body.appendChild(root);
  dialog = { root, status, notes, bar, actions };
  return dialog;
}

function button(label: string, primary: boolean, run: () => void): HTMLButtonElement {
  const b = el("button", primary
    ? "px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white text-xs font-medium"
    : "px-3 py-1.5 rounded bg-slate-200 hover:bg-slate-300 text-slate-800 text-xs", label);
  b.type = "button";
  b.addEventListener("click", run);
  return b;
}

function show(text: string, buttons: HTMLButtonElement[], notes = ""): void {
  const d = getDialog();
  d.status.textContent = text;
  d.notes.textContent = notes;
  d.notes.classList.toggle("hidden", !notes);
  d.actions.replaceChildren(...buttons);
  if (!d.root.open) d.root.showModal();
}

const closeBtn = (label = "Zamknij") => button(label, false, () => getDialog().root.close());

async function install(update: Update): Promise<void> {
  const d = getDialog();
  busy = true;
  let total = 0;
  let got = 0;
  show(`Pobieram BatMail ${update.version}…`, []);
  d.bar.classList.remove("hidden");
  d.bar.removeAttribute("value");
  try {
    await update.downloadAndInstall((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      if (ev.event === "Progress") {
        got += ev.data.chunkLength;
        if (total) d.bar.value = got / total;
        d.status.textContent = `Pobieram BatMail ${update.version}… ${formatBytes(got)}${total ? ` z ${formatBytes(total)}` : ""}`;
      }
      if (ev.event === "Finished") d.status.textContent = "Instaluję…";
    });
    busy = false;
    d.bar.classList.add("hidden");
    show(`Zainstalowano BatMail ${update.version}. Uruchom program ponownie, aby zacząć z niej korzystać.`, [
      closeBtn("Później"),
      button("Uruchom ponownie", true, () => void relaunch()),
    ]);
  } catch (e) {
    busy = false;
    d.bar.classList.add("hidden");
    show(`Nie udało się pobrać aktualizacji: ${e instanceof Error ? e.message : String(e)}`, [
      closeBtn(),
      button("Spróbuj ponownie", true, () => void install(update)),
    ]);
  }
}

/**
 * Checks GitHub Releases for a newer version. `quiet` (the check at startup) opens the window only
 * when there is something to install; a check from the menu always reports what it found.
 */
export async function checkForUpdates(quiet = false): Promise<void> {
  if (busy) { getDialog().root.showModal(); return; }
  if (!isTauri()) {
    if (!quiet) show("Aktualizacje działają tylko w zainstalowanej aplikacji BatMail.", [closeBtn()]);
    return;
  }
  const current = await appVersion();
  if (!quiet) show(`Sprawdzam, czy jest nowsza wersja niż ${current}…`, []);
  let update: Update | null;
  try {
    update = await check();
  } catch (e) {
    if (!quiet) {
      show(`Nie udało się sprawdzić aktualizacji: ${e instanceof Error ? e.message : String(e)}. Wydania są też na ${RELEASES_URL}`, [closeBtn()]);
    }
    return;
  }
  if (!update) {
    if (!quiet) show(`Masz najnowszą wersję BatMail (${current}).`, [closeBtn("OK")]);
    return;
  }
  const found = update;
  const date = found.date ? ` z ${found.date.slice(0, 10)}` : "";
  show(`Dostępna jest nowa wersja BatMail ${found.version}${date} (masz ${current}).`, [
    closeBtn("Nie teraz"),
    button("Pobierz i zainstaluj", true, () => void install(found)),
  ], found.body?.trim() ?? "");
}
