/** "Check for updates" window: asks GitHub Releases for a newer signed build, downloads it and restarts. */
import { isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { onLangChange, t } from "./i18n";

const AUTO_KEY = "batmail.updates.auto";
const RELEASES_URL = "https://github.com/K0V4L/StormBOX/releases";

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
  root.setAttribute("aria-label", t("up.title"));
  const title = el("h2", "text-sm font-semibold text-slate-800 mb-2", t("up.title"));
  onLangChange(() => { root.setAttribute("aria-label", t("up.title")); title.textContent = t("up.title"); });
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

const closeBtn = (label = t("up.close")) => button(label, false, () => getDialog().root.close());

async function install(update: Update): Promise<void> {
  const d = getDialog();
  busy = true;
  let total = 0;
  let got = 0;
  show(t("up.downloading", { version: update.version }), []);
  d.bar.classList.remove("hidden");
  d.bar.removeAttribute("value");
  try {
    await update.downloadAndInstall((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      if (ev.event === "Progress") {
        got += ev.data.chunkLength;
        if (total) d.bar.value = got / total;
        d.status.textContent = `${t("up.downloading", { version: update.version })} ${formatBytes(got)}${total ? t("up.of", { total: formatBytes(total) }) : ""}`;
      }
      if (ev.event === "Finished") d.status.textContent = t("up.installing");
    });
    busy = false;
    d.bar.classList.add("hidden");
    show(t("up.installed", { version: update.version }), [
      closeBtn(t("up.later")),
      button(t("up.restart"), true, () => void relaunch()),
    ]);
  } catch (e) {
    busy = false;
    d.bar.classList.add("hidden");
    show(t("up.downloadFailed", { e: e instanceof Error ? e.message : String(e) }), [
      closeBtn(),
      button(t("up.retry"), true, () => void install(update)),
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
    if (!quiet) show(t("up.onlyApp"), [closeBtn()]);
    return;
  }
  const current = await appVersion();
  if (!quiet) show(t("up.checking", { current }), []);
  let update: Update | null;
  try {
    update = await check();
  } catch (e) {
    if (!quiet) {
      show(t("up.checkFailed", { e: e instanceof Error ? e.message : String(e), url: RELEASES_URL }), [closeBtn()]);
    }
    return;
  }
  if (!update) {
    if (!quiet) show(t("up.latest", { current }), [closeBtn("OK")]);
    return;
  }
  const found = update;
  const date = found.date ? t("up.from", { date: found.date.slice(0, 10) }) : "";
  show(t("up.available", { version: found.version, date, current }), [
    closeBtn(t("up.notNow")),
    button(t("up.install"), true, () => void install(found)),
  ], found.body?.trim() ?? "");
}
