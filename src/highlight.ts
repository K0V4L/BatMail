/** Transparency of the selection bars in the folder and message lists (Widok → Przezroczystość), in percent. */
export const TRANSPARENCY_LEVELS = [0, 25, 50, 75, 90, 100] as const;
export type Transparency = (typeof TRANSPARENCY_LEVELS)[number];
const KEY = "batmail.highlightTransparency";

/** Reads a stored value, falling back to 75% for anything that is not one of the levels. */
export function parseTransparency(raw: string | null | undefined): Transparency {
  return TRANSPARENCY_LEVELS.find((n) => String(n) === raw) ?? 75;
}

let current: Transparency = (() => { try { return parseTransparency(localStorage.getItem(KEY)); } catch { return 75; } })();

export const currentTransparency = (): Transparency => current;

/** Shows a level without choosing it; null goes back to the chosen one. styles.css reads --row-opacity. */
export function previewTransparency(level: Transparency | null): void {
  document.documentElement.style.setProperty("--row-opacity", String(1 - (level ?? current) / 100));
}

/** Applies the saved level at start. */
export const initTransparency = (): void => previewTransparency(null);

export function setTransparency(level: Transparency): void {
  current = level;
  try { localStorage.setItem(KEY, String(level)); } catch { /* storage unavailable */ }
  previewTransparency(null);
}
