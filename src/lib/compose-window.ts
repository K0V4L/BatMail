// The composer in a window of its own. The window loads the same page with `?compose=<draft>` and
// shows only the composer; the message travels between windows as a draft in the database.
import { invoke, isTauri } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface ComposeTarget {
  draft: number;
  /** Nobody wrote anything yet: closing the window leaves no draft behind. */
  fresh: boolean;
  /** Where %Cursor puts the caret in a plain text (code points). */
  caret: number | null;
}

export function composeTarget(search: string): ComposeTarget | null {
  const params = new URLSearchParams(search);
  const draft = Number(params.get("compose"));
  if (!Number.isInteger(draft) || draft <= 0) return null;
  const caret = params.get("caret");
  return { draft, fresh: params.get("fresh") === "1", caret: caret !== null && /^\d+$/.test(caret) ? Number(caret) : null };
}

const KEY = "batmail.composeWindow";
/** Always write in a separate window. */
export const ownWindow = (): boolean => isTauri() && localStorage.getItem(KEY) === "1";
export const setOwnWindow = (on: boolean): void => localStorage.setItem(KEY, on ? "1" : "0");

/** What a composer window tells the main one, which then redraws its folders and list. */
export interface ComposerNews { text: string; bad: boolean }

export const composerWindows = {
  available: isTauri,
  open: (target: ComposeTarget): Promise<void> => invoke("open_composer", { ...target }),
  /** Brings the window with this draft to the front; false when there is none. */
  focus: (draft: number): Promise<boolean> => (isTauri() ? invoke("focus_composer", { draft }) : Promise.resolve(false)),
  count: (): Promise<number> => (isTauri() ? invoke("count_composers") : Promise.resolve(0)),
  tell: (news: ComposerNews): Promise<void> => emit("composer-news", news),
  onNews: (run: (news: ComposerNews) => void): void => { if (isTauri()) void listen<ComposerNews>("composer-news", (e) => run(e.payload)); },
  /** `ask` runs when the user closes this window; it closes the window itself when it may go. */
  onClose: (ask: () => Promise<void>): void => {
    void getCurrentWindow().onCloseRequested((e) => { e.preventDefault(); void ask(); });
  },
  leave: (): Promise<void> => getCurrentWindow().destroy(),
  setTitle: (title: string): void => { void getCurrentWindow().setTitle(title).catch(() => undefined); },
};
