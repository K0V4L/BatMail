/** Folder renaming outside the database: filters and templates name folders too. */
import type { FilterDef } from "./types";

/** `label` after renaming the folder `old` to `name`, with the folders nested in it. */
export function renamedLabel(label: string, old: string, name: string, delimiter: string): string {
  if (label === old) return name;
  return label.startsWith(old + delimiter) ? name + label.slice(old.length) : label;
}

/** Points filter actions and per-folder templates at the renamed folders. */
export function renameInConfig(config: { filters?: unknown[]; folder_templates?: Record<string, unknown> }, renamed: (label: string) => string): void {
  for (const f of (config.filters ?? []) as FilterDef[]) {
    for (const a of f.actions ?? []) if ("label" in a) a.label = renamed(a.label);
  }
  if (config.folder_templates) {
    config.folder_templates = Object.fromEntries(Object.entries(config.folder_templates).map(([l, v]) => [renamed(l), v]));
  }
}
