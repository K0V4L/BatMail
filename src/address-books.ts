// Dialogs of the address books: shared books, moving a contact, LDAP directories.
import { t } from "./i18n";
import type { ContactDetails } from "./lib/types";
import type { Security } from "./lib/accounts";
import { formDialog } from "./security";

export interface AddressBook { id: number; /** Empty for the account's own book. */ name: string; shared: boolean; contacts: number }
export interface Directory { id: number; name: string; host: string; port: number; security: Security; base: string; user: string; suggest: boolean }
export interface FoundPerson { name: string; email: string; note: string; details: ContactDetails }
export interface BooksApi {
  list(): Promise<AddressBook[]>;
  save(id: number | null, name: string): Promise<number>;
  remove(id: number): Promise<void>;
  transfer(contact: number, to: number, keep: boolean): Promise<number>;
  directories(): Promise<Directory[]>;
  saveDirectory(directory: Directory, password: string): Promise<number>;
  removeDirectory(id: number): Promise<void>;
  search(directory: number, query: string): Promise<FoundPerson[]>;
  suggest(query: string): Promise<FoundPerson[]>;
}

/** What the list shows: a book by id (null: the account's own) or an LDAP directory. */
export type Source = { book: number | null } | { directory: number };
export const sourceValue = (s: Source): string => ("directory" in s ? `ldap:${s.directory}` : s.book === null ? "" : String(s.book));
export function sourceOf(value: string): Source {
  if (value.startsWith("ldap:")) return { directory: Number(value.slice(5)) };
  return { book: value ? Number(value) : null };
}
export const bookName = (b: AddressBook): string => (b.shared ? b.name : t("bo.own"));
export const LDAP_PORT: Record<Security, number> = { tls: 636, starttls: 389 };

/** Adds or renames a shared book; resolves to its id, or null when cancelled. */
export async function editBook(api: BooksApi, book: AddressBook | null): Promise<number | null> {
  let id: number | null = null;
  const v = await formDialog({
    title: t(book ? "bo.rename" : "bo.new"), note: book ? undefined : t("bo.newNote"), submit: t("bo.save"),
    fields: [{ id: "name", label: t("bo.name"), type: "text", value: book?.name, autofocus: true }],
    check: async (x) => { id = await api.save(book?.id ?? null, String(x.name)); return null; },
  });
  return v && id;
}

/** Moves or copies a contact to another book; resolves to true when it happened. */
export async function transferContact(api: BooksApi, contact: number, from: number, books: AddressBook[]): Promise<boolean> {
  const targets = books.filter((b) => b.id !== from);
  const v = await formDialog({
    title: t("bo.move"), note: t("bo.moveNote"), submit: t("bo.moveRun"),
    fields: [
      { id: "to", label: t("bo.to"), type: "select", options: targets.map((b): [string, string] => [String(b.id), bookName(b)]) },
      { id: "keep", label: t("bo.keep"), type: "checkbox" },
    ],
    check: async (x) => { await api.transfer(contact, Number(x.to), !!x.keep); return null; },
  });
  return v !== null;
}

/** Adds or changes an LDAP directory; resolves to its id, or null when cancelled. */
export async function editDirectory(api: BooksApi, d: Directory | null): Promise<number | null> {
  let id: number | null = null;
  const v = await formDialog({
    title: t(d ? "ld.edit" : "ld.new"), note: t("ld.note"), submit: t("ld.save"),
    fields: [
      { id: "name", label: t("ld.name"), type: "text", value: d?.name, autofocus: true },
      { id: "host", label: t("ld.host"), type: "text", value: d?.host },
      { id: "security", label: t("ma.security"), type: "select", options: [["tls", "SSL/TLS (636)"], ["starttls", "STARTTLS (389)"]], value: d?.security ?? "tls" },
      { id: "port", label: t("ld.port"), type: "number", value: d ? String(d.port) : "" },
      { id: "base", label: t("ld.base"), type: "text", value: d?.base },
      { id: "user", label: t("ld.user"), type: "text", value: d?.user },
      { id: "password", label: t(d?.user ? "ld.passwordKeep" : "ld.password"), type: "password" },
      { id: "suggest", label: t("ld.suggest"), type: "checkbox", value: d?.suggest },
    ],
    check: async (x) => {
      const security = String(x.security) as Security;
      const port = String(x.port).trim() ? Number(x.port) : LDAP_PORT[security];
      if (!Number.isInteger(port) || port < 1 || port > 65535) return t("ma.badPort");
      id = await api.saveDirectory({ id: d?.id ?? 0, name: String(x.name), host: String(x.host).trim(), port, security, base: String(x.base), user: String(x.user).trim(), suggest: !!x.suggest }, String(x.password));
      return null;
    },
  });
  return v && id;
}
