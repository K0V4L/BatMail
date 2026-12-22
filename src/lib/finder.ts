// Message Finder and virtual folders (saved searches), as in The Bat!. The search itself is
// crates/batmail-core/src/finder.rs.

export interface Finder {
  /** Left out: all accounts. */
  account?: number;
  /** Folder; left out: all of them except Spam and Trash. */
  label?: string;
  text?: string;
  from?: string;
  to?: string;
  /** Address of the sender or a recipient: all mail exchanged with it. */
  party?: string;
  subject?: string;
  body?: string;
  /** Unix time: from, and up to (not including). */
  since?: number;
  until?: number;
  /** Bytes. */
  min_size?: number;
  max_size?: number;
  attachments?: boolean;
  unread?: boolean;
  starred?: boolean;
  /** With a reminder set. */
  reminder?: boolean;
}

export interface VirtualFolder { id: string; name: string; finder: Finder }

/** Views over several accounts. No server folder can have such a name. */
export const UNIFIED = "\\Inbox";
export const RESULTS = "\\Find";
export const REMINDERS = "\\Reminders";
const SAVED = "\\Virtual:";
export const savedLabel = (id: string): string => SAVED + id;
export const savedId = (label: string): string | null => (label.startsWith(SAVED) ? label.slice(SAVED.length) : null);

type Values = Record<string, string | boolean>;
const DAY = 86_400_000;

/** `YYYY-MM-DD` of a local day. */
function dayOf(ts: number): string {
  const d = new Date(ts * 1000);
  return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-");
}
/** Start of a local day, `days` later. */
function startOf(day: string, days = 0): number | undefined {
  const [y, m, d] = day.split("-").map(Number);
  return y && m && d ? new Date(y, m - 1, d + days).getTime() / 1000 : undefined;
}

/** Search from the dialog's fields; empty fields are left out. */
export function finderFrom(v: Values): Finder {
  const out: Finder = {};
  if (v.account) out.account = Number(v.account);
  if (v.label) out.label = String(v.label);
  for (const k of ["text", "from", "to", "party", "subject", "body"] as const) {
    const s = String(v[k] ?? "").trim();
    if (s) out[k] = s;
  }
  out.since = startOf(String(v.since ?? ""));
  // The last day counts whole.
  out.until = startOf(String(v.until ?? ""), 1);
  const kb = (s: unknown) => (String(s ?? "").trim() && Number(s) >= 0 ? Math.round(Number(s) * 1024) : undefined);
  out.min_size = kb(v.min);
  out.max_size = kb(v.max);
  for (const k of ["attachments", "unread", "starred", "reminder"] as const) if (v[k]) out[k] = true;
  return JSON.parse(JSON.stringify(out)) as Finder;
}

/** The dialog's fields for a search: the reverse of `finderFrom`. */
export const valuesOf = (f: Finder): Values => ({
  account: f.account ? String(f.account) : "", label: f.label ?? "", text: f.text ?? "", from: f.from ?? "", to: f.to ?? "", party: f.party ?? "",
  subject: f.subject ?? "", body: f.body ?? "",
  since: f.since === undefined ? "" : dayOf(f.since),
  until: f.until === undefined ? "" : dayOf(f.until - DAY / 2000),
  min: f.min_size === undefined ? "" : String(f.min_size / 1024), max: f.max_size === undefined ? "" : String(f.max_size / 1024),
  attachments: !!f.attachments, unread: !!f.unread, starred: !!f.starred, reminder: !!f.reminder,
});

const KEY = "batmail.virtualFolders";

export function loadVirtual(storage: Pick<Storage, "getItem"> = localStorage): VirtualFolder[] {
  try {
    const list = JSON.parse(storage.getItem(KEY) ?? "[]") as unknown;
    if (!Array.isArray(list)) return [];
    return (list as VirtualFolder[]).filter((v) => typeof v?.id === "string" && typeof v.name === "string" && !!v.finder && typeof v.finder === "object");
  } catch { return []; }
}

export function saveVirtual(list: readonly VirtualFolder[], storage: Pick<Storage, "setItem"> = localStorage): void {
  try { storage.setItem(KEY, JSON.stringify(list)); } catch { /* storage unavailable */ }
}
