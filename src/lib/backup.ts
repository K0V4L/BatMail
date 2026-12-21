/**
 * Interface settings carried in a backup (Tools > Backup, as in The Bat!). Everything BatMail
 * keeps in localStorage under `batmail.*`: templates, signatures, filters, folder colours,
 * language, zoom, theme, selection transparency. The mailbox itself is copied by the Rust side.
 */
export const SETTINGS_PREFIX = "batmail.";
export const BACKUP_EXTENSION = "bmbk";

type KeyValueStore = Pick<Storage, "length" | "key" | "getItem" | "setItem" | "removeItem">;

function ownKeys(storage: KeyValueStore): string[] {
  const keys: string[] = [];
  for (let i = 0; i < storage.length; i++) {
    const k = storage.key(i);
    if (k?.startsWith(SETTINGS_PREFIX)) keys.push(k);
  }
  return keys.sort();
}

export function collectSettings(storage: KeyValueStore): string {
  const out: Record<string, string> = {};
  for (const k of ownKeys(storage)) out[k] = storage.getItem(k) ?? "";
  return JSON.stringify(out);
}

/** Replaces the `batmail.*` settings with the backup's; other keys are left alone. */
export function applySettings(storage: KeyValueStore, json: string): number {
  let parsed: unknown;
  try { parsed = JSON.parse(json || "{}"); } catch { return 0; }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return 0;
  const entries = Object.entries(parsed).filter((e): e is [string, string] => e[0].startsWith(SETTINGS_PREFIX) && typeof e[1] === "string");
  for (const k of ownKeys(storage)) storage.removeItem(k);
  for (const [k, v] of entries) storage.setItem(k, v);
  return entries.length;
}

export function backupFileName(now: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `BatMail-${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}.${BACKUP_EXTENSION}`;
}
