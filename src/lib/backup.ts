/**
 * Interface settings carried in a backup (Tools > Backup, as in The Bat!). Everything StormBox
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

/** Filter actions that send, delete or print mail, write files or start programs (see filters.rs). */
const OUTWARD_ACTIONS = new Set(["forward", "redirect", "auto_reply", "export", "save_attachments", "run_program", "delete", "delete_from_server", "print"]);
const CONFIG_KEY = "batmail.config";

/**
 * Restores a backup's settings like `applySettings`, then switches off every Sorting Office
 * filter that sends or deletes mail, prints, writes files or runs a program. A backup file can come from anyone:
 * restored as it is, a planted "forward everything" filter would quietly send each new message
 * away. The user turns such filters back on in the filter editor after looking at them.
 * Returns how many settings were restored and the names of the filters switched off.
 */
export function applyRestoredSettings(storage: KeyValueStore, json: string): { applied: number; disabled: string[] } {
  const applied = applySettings(storage, json);
  const disabled: string[] = [];
  const raw = storage.getItem(CONFIG_KEY);
  if (!raw) return { applied, disabled };
  let config: { filters?: unknown };
  try { config = JSON.parse(raw); } catch { return { applied, disabled }; }
  if (!config || typeof config !== "object" || !Array.isArray(config.filters)) return { applied, disabled };
  for (const f of config.filters as { id?: unknown; name?: unknown; enabled?: unknown; actions?: unknown }[]) {
    if (!f || typeof f !== "object" || f.enabled === false) continue;
    const outward = Array.isArray(f.actions) && f.actions.some((a) => !!a && typeof a === "object" && OUTWARD_ACTIONS.has(String((a as { type?: unknown }).type)));
    if (!outward) continue;
    f.enabled = false;
    disabled.push(String(f.name || f.id || "?"));
  }
  if (disabled.length) storage.setItem(CONFIG_KEY, JSON.stringify(config));
  return { applied, disabled };
}

export function backupFileName(now: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `StormBOX-${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}.${BACKUP_EXTENSION}`;
}
