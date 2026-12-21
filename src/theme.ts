/** Colour themes in Opcje → Motyw. The colours live in styles.css under html[data-theme]. */
export const THEMES = ["green", "orange", "blue", "thebat"] as const;
export type Theme = (typeof THEMES)[number];
const KEY = "batmail.theme";

/** Reads a stored value, falling back to green, the original look. */
export function parseTheme(raw: string | null | undefined): Theme {
  return THEMES.find((id) => id === raw) ?? "green";
}

let current: Theme = (() => { try { return parseTheme(localStorage.getItem(KEY)); } catch { return "green"; } })();

export const currentTheme = (): Theme => current;

/** Applies the saved theme at start. */
export function initTheme(): void {
  document.documentElement.dataset.theme = current;
}

export function setTheme(theme: Theme): void {
  current = theme;
  try { localStorage.setItem(KEY, theme); } catch { /* storage unavailable */ }
  initTheme();
}
