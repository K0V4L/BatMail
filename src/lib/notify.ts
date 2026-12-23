// Notifications about new mail and the number on the Dock icon.

export type NotifyMode = "full" | "count" | "off";
export interface NotifySettings { mode: NotifyMode; sound: boolean; badge: boolean }
export interface Arrivals { count: number; newest: { from: string; subject: string }[] }

const KEY = "batmail.notify";
export const DEFAULT_NOTIFY: NotifySettings = { mode: "full", sound: true, badge: true };

export function parseNotify(raw: string | null): NotifySettings {
  try {
    const v = (JSON.parse(raw ?? "null") ?? {}) as Partial<NotifySettings>;
    return {
      mode: v.mode === "count" || v.mode === "off" ? v.mode : "full",
      sound: v.sound !== false,
      badge: v.badge !== false,
    };
  } catch { return { ...DEFAULT_NOTIFY }; }
}
export const loadNotify = (): NotifySettings => parseNotify(localStorage.getItem(KEY));
export const saveNotify = (s: NotifySettings): void => localStorage.setItem(KEY, JSON.stringify(s));

const clip = (s: string, n: number) => ([...s].length > n ? `${[...s].slice(0, n - 1).join("")}…` : s);

/** One message: its sender and subject. More: how many, and the newest of them. Null: nothing to say. */
export function notificationText(
  a: Arrivals, mode: NotifyMode, words: { count: (n: number) => string; noSubject: string },
): { title: string; body: string } | null {
  if (mode === "off" || a.count <= 0) return null;
  if (mode === "count" || !a.newest.length) return { title: "StormBox", body: words.count(a.count) };
  const subject = (s: string) => clip(s || words.noSubject, 100);
  if (a.count === 1) return { title: clip(a.newest[0].from, 60), body: subject(a.newest[0].subject) };
  const lines = a.newest.map((m) => `${clip(m.from, 40)}: ${subject(m.subject)}`);
  return { title: words.count(a.count), body: lines.join("\n") + (a.count > lines.length ? "\n…" : "") };
}
