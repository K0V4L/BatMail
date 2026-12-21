import { splitRecipients } from "./signatures";
import type { ContactDetails, ContactGroup, SavedContact } from "./types";

export const emptyDetails = (): ContactDetails => ({
  first_name: "", last_name: "", nickname: "", emails: [], phone_work: "", phone_home: "", phone_mobile: "",
  company: "", job_title: "", street: "", city: "", postal_code: "", region: "", country: "", website: "", birthday: "",
});

const fold = (s: string) => s.replace(/[łŁ]/g, "l").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
const addressOf = (r: string) => (r.match(/<([^>]+)>/)?.[1] ?? r).trim().toLowerCase();

/** Groups whose name has a word starting with `prefix` (accent-insensitive), for the recipient field. */
export function matchingGroups(groups: ContactGroup[], prefix: string): ContactGroup[] {
  const q = fold(prefix.trim());
  if (!q) return [];
  return groups.filter((g) => g.members.length > 0 && fold(g.name).split(/[^a-z0-9]+/).some((w) => w.startsWith(q)));
}

/** Primary addresses of the group's members, in book order. */
export function groupAddresses(group: ContactGroup, contacts: SavedContact[]): string[] {
  return contacts.filter((c) => group.members.includes(c.id)).map((c) => c.email);
}

/** Adds addresses to a recipient field, skipping those already there and the `skip` ones. */
export function addRecipients(field: string, emails: string[], skip: Set<string> = new Set()): string {
  const present = splitRecipients(field);
  const have = new Set([...present.map(addressOf), ...[...skip].map((s) => s.toLowerCase())]);
  const added = emails.filter((e) => { const k = e.toLowerCase(); if (have.has(k)) return false; have.add(k); return true; });
  return [...present, ...added].join(", ");
}

/**
 * Where a group's members go when it is picked in "To": a hidden group to Bcc (the members do
 * not see each other, The Bat!'s mass mailing), an open one to To. The typed group name is removed.
 */
export function applyGroup(
  fields: { to: string; bcc: string },
  group: ContactGroup,
  contacts: SavedContact[],
  own: Set<string>,
): { to: string; bcc: string } {
  const parts = fields.to.split(/([,;])/);
  parts[parts.length - 1] = "";
  const to = parts.join("").replace(/[,;\s]+$/, "");
  const emails = groupAddresses(group, contacts);
  if (group.hidden) {
    // Someone already in To is not added to Bcc a second time.
    return { to, bcc: addRecipients(fields.bcc, emails, new Set([...own, ...splitRecipients(to).map(addressOf)])) };
  }
  return { to: addRecipients(to, emails, own), bcc: fields.bcc };
}

/** Text shown for a contact in the list: name, else "first last", else the address. */
export function contactLabel(c: SavedContact): string {
  return c.name || [c.details.first_name, c.details.last_name].filter(Boolean).join(" ") || c.email;
}

/** Initials for a contact without a photo. */
export function initials(c: SavedContact): string {
  const words = contactLabel(c).replace(/@.*/, "").split(/[\s._-]+/).filter(Boolean);
  return (words.length > 1 ? words[0][0] + words[words.length - 1][0] : (words[0] ?? "?").slice(0, 2)).toUpperCase();
}

/** One address per line or separated by commas/semicolons. */
export function parseExtraEmails(text: string): string[] {
  return text.split(/[\n,;]/).map((s) => s.trim()).filter(Boolean);
}
