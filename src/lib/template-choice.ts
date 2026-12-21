// Which template a new message uses, like The Bat!: a contact's (or its domain's) template wins
// over the folder's, which wins over the account's, then the global one.
import { SIGNATURE_MARKER, type Templates } from "./templates";
import type { ComposeAction, QuickTemplate, SignatureConfig } from "./types";

export type TemplateSource = { kind: "contact" | "folder" | "alias" | "global" | "builtin"; key?: string };
export interface TemplateChoice { template: string; source: TemplateSource }

const emailOnly = (addr: string) => (addr.match(/<([^>]+)>/)?.[1] ?? addr).trim().toLowerCase();

/** `anna@klient.pl` first, then `@klient.pl`, for each recipient in order. */
function contactKeys(recipients: string[]): string[] {
  const keys: string[] = [];
  for (const r of recipients) {
    const e = emailOnly(r);
    if (!e.includes("@")) continue;
    keys.push(e, e.slice(e.indexOf("@")));
  }
  return keys;
}

export function chooseTemplate(
  config: SignatureConfig,
  action: ComposeAction,
  where: { aliasId: string; folder: string; recipients: string[] },
): TemplateChoice {
  const contacts = Object.fromEntries(Object.entries(config.contact_templates ?? {}).map(([k, v]) => [k.trim().toLowerCase(), v]));
  for (const key of contactKeys(where.recipients)) {
    const tpl = contacts[key]?.[action];
    if (tpl !== undefined) return { template: tpl, source: { kind: "contact", key } };
  }
  const folder = config.folder_templates?.[where.folder]?.[action];
  if (folder !== undefined) return { template: folder, source: { kind: "folder", key: where.folder } };
  const alias = config.alias_templates?.[where.aliasId]?.[action];
  if (alias !== undefined) return { template: alias, source: { kind: "alias", key: where.aliasId } };
  const global = config.templates?.[action as keyof Templates];
  if (global !== undefined) return { template: global, source: { kind: "global" } };
  return { template: `%Cursor\n\n${SIGNATURE_MARKER}`, source: { kind: "builtin" } };
}

/** Quick Templates by name, for %QInclude. Later duplicates do not replace earlier ones. */
export function quickTemplateMap(list: QuickTemplate[] | undefined): Record<string, string> {
  const map: Record<string, string> = {};
  for (const q of list ?? []) {
    const name = q.name.trim();
    if (name && !Object.keys(map).some((k) => k.toLowerCase() === name.toLowerCase())) map[name] = q.text;
  }
  return map;
}

/**
 * The Quick Template whose name is the word just before the caret (⌃Space in The Bat!).
 * `caret` is a UTF-16 offset as in a textarea. Returns where the name starts and the template.
 */
export function quickTemplateAt(text: string, caret: number, list: QuickTemplate[] | undefined): { start: number; template: QuickTemplate } | null {
  const word = /[^\s]+$/.exec(text.slice(0, caret))?.[0];
  if (!word) return null;
  const template = (list ?? []).find((q) => q.name.trim() !== "" && q.name.trim().toLowerCase() === word.toLowerCase());
  return template ? { start: caret - word.length, template } : null;
}
