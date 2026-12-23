import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/** Window zoom steps for Widok → Powiększ / Pomniejsz and ⌘+ / ⌘−, in percent. */
export const ZOOM_LEVELS = [100, 110, 125, 150, 175] as const;
export type ZoomLevel = (typeof ZOOM_LEVELS)[number];
const KEY = "batmail.zoom";

/** Reads a stored value, falling back to 100% for anything that is not one of the levels. */
export function parseZoom(raw: string | null | undefined): ZoomLevel {
  const n = Number(raw);
  return (ZOOM_LEVELS as readonly number[]).includes(n) ? (n as ZoomLevel) : 100;
}

/** The neighbouring level, staying at the ends of the list. */
export function stepZoom(current: ZoomLevel, dir: 1 | -1): ZoomLevel {
  const i = ZOOM_LEVELS.indexOf(current);
  return ZOOM_LEVELS[Math.min(Math.max(i + dir, 0), ZOOM_LEVELS.length - 1)];
}

let current: ZoomLevel = (() => { try { return parseZoom(localStorage.getItem(KEY)); } catch { return 100; } })();

export const currentZoom = (): ZoomLevel => current;

/** Scales the whole window: the native webview zoom in the app, CSS zoom in a plain browser. */
export async function setZoom(level: ZoomLevel): Promise<void> {
  current = level;
  try { localStorage.setItem(KEY, String(level)); } catch { /* storage unavailable */ }
  if (isTauri()) {
    try { await getCurrentWebview().setZoom(level / 100); return; } catch (e) { console.warn("setZoom failed, using CSS zoom", e); }
  }
  document.documentElement.style.setProperty("zoom", level === 100 ? "" : String(level / 100));
}

/** Applies the saved level at start and handles Cmd/Ctrl + =, -, 0 like Safari. */
export function initZoom(): void {
  if (current !== 100) void setZoom(current);
  document.addEventListener("keydown", (e) => {
    if (!(e.metaKey || e.ctrlKey) || e.altKey) return;
    if (e.key === "=" || e.key === "+") { e.preventDefault(); void setZoom(stepZoom(current, 1)); }
    else if (e.key === "-" || e.key === "_") { e.preventDefault(); void setZoom(stepZoom(current, -1)); }
    else if (e.key === "0") { e.preventDefault(); void setZoom(100); }
  });
}
