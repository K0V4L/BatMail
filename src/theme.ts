/** Colour themes in Widok → Motywy. The colours live in styles.css (retro: retro.css) under html[data-theme]. */
export const THEMES = ["green", "orange", "blue", "thebat", "retro"] as const;
export type Theme = (typeof THEMES)[number];
const KEY = "batmail.theme";

/** Reads a stored value, falling back to green, the original look. */
export function parseTheme(raw: string | null | undefined): Theme {
  return THEMES.find((id) => id === raw) ?? "green";
}

let current: Theme = (() => { try { return parseTheme(localStorage.getItem(KEY)); } catch { return "green"; } })();

export const currentTheme = (): Theme => current;

/** Shows a theme without choosing it; null goes back to the chosen one. */
export function previewTheme(theme: Theme | null): void {
  document.documentElement.dataset.theme = theme ?? current;
}

/** Applies the saved theme at start. */
export const initTheme = (): void => previewTheme(null);

export function setTheme(theme: Theme): void {
  current = theme;
  try { localStorage.setItem(KEY, theme); } catch { /* storage unavailable */ }
  previewTheme(null);
}
