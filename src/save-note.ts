// The note in the "Signatures and rules" tab that says whether changes are kept.
// There is no Save button there: every change is written at once.

import { t } from "./i18n";

/** auto: nothing changed yet; saved / failed: result of the last write; manual: the JSON waits for its button. */
export type SaveState = "auto" | "saved" | "failed" | "manual";

const looks = {
  auto: ["rules.autosave", "text-slate-500"],
  saved: ["rules.saved", "text-emerald-500"],
  failed: ["rules.saveFailed", "text-red-400"],
  manual: ["rules.saveManual", "text-slate-500"],
} as const;

export function showSaveState(el: HTMLElement, state: SaveState): void {
  const [key, colour] = looks[state];
  // The key stays on the element, so a language switch translates the note too.
  el.dataset.i18n = key;
  el.textContent = t(key);
  el.className = `text-xs font-medium ${colour}`;
}

/** Writes the settings; false when they were not kept (storage full or unavailable). */
export function writeSettings(storage: Pick<Storage, "setItem">, key: string, value: unknown): boolean {
  try {
    storage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}
