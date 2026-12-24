/**
 * Mail accounts other than Gmail (Account > New… in The Bat!): IMAP/SMTP with a login and
 * password. Pure helpers for the wizard; the dialog itself lives in main.ts.
 */

export type Security = "tls" | "starttls";
/** Incoming protocol. POP3 leaves the mail on the server and downloads only new messages. */
export type Incoming = "imap" | "pop3";

export interface MailAccount {
  email: string;
  name: string;
  imap_host: string;
  imap_port: number;
  imap_security: Security;
  smtp_host: string;
  smtp_port: number;
  smtp_security: Security;
  /** Login for both servers; empty means "same as the address". */
  username: string;
  /** Protocol of the incoming server (`imap_host`/`imap_port` hold its address). */
  incoming: Incoming;
  /** POP3: larger messages (MB) wait on the server for the dispatcher; 0 is no limit. */
  max_mb: number;
}
export interface MailAccountView extends MailAccount { has_password: boolean }
export interface Preset {
  provider: string;
  imap_host: string; imap_port: number; imap_security: Security;
  smtp_host: string; smtp_port: number; smtp_security: Security;
  /** "" | "app_password" | "oauth_only" | "gmail" | "guess" */
  note: string;
}
export interface TestResult { imap_ok: boolean; imap: string; smtp_ok: boolean; smtp: string }
export interface AccountSync {
  email: string; added: number; refreshed: number; skipped: number; folders: number;
  /** Changes made here (read, star, deleting) that reached the server. */
  pushed: number;
  /** Local copies removed because the message was deleted on the server. */
  removed: number;
  /** New messages over the size limit, left on the server. */
  too_big?: number;
  /** Older mail of the first download is still missing; the next check goes on with it. */
  more?: boolean;
  error: string;
}

/** Usual port for each kind of encryption. */
export const DEFAULT_PORTS = { imap: { tls: 993, starttls: 143 }, pop3: { tls: 995, starttls: 110 }, smtp: { tls: 465, starttls: 587 } } as const;

/**
 * When the encryption changes, the port follows if it still holds the other mode's usual
 * value (or is empty); a port the user typed on purpose is kept.
 */
export function portForSecurity(kind: "imap" | "pop3" | "smtp", security: Security, current: string): number {
  const ports = DEFAULT_PORTS[kind];
  const n = Number(current);
  // Switching IMAP <-> POP3 also replaces the other protocol's usual ports.
  const incoming = kind === "smtp" ? [] : [...Object.values(DEFAULT_PORTS.imap), ...Object.values(DEFAULT_PORTS.pop3)];
  const usual = [...(Object.values(ports) as number[]), ...incoming];
  return !current.trim() || usual.includes(n) ? ports[security] : n;
}

/** Parses a port field; NaN-safe, 0 when not a port (the backend refuses 0 with a clear message). */
export function parsePort(raw: string): number {
  const n = Number(raw.trim());
  return Number.isInteger(n) && n > 0 && n <= 65535 ? n : 0;
}

/** Alias id of an account in the identity list (sidebar and composer "From"). */
export const aliasId = (email: string) => `__acct_${email.toLowerCase()}`;

/** Totals of a mail check over every account; errors are listed per account. */
export function summarize(results: AccountSync[]): { added: number; errors: string[] } {
  return {
    added: results.reduce((n, r) => n + r.added, 0),
    errors: results.filter((r) => r.error).map((r) => `${r.email}: ${r.error}`),
  };
}

/** Address domain, lower-case, or "" while the address is incomplete. */
export function domainOf(email: string): string {
  const d = email.trim().split("@")[1]?.trim().toLowerCase() ?? "";
  return d.includes(".") ? d : "";
}

/**
 * Server name after switching the protocol: the usual `imap.` / `pop.` / `pop3.` prefix follows,
 * anything else is left for the user to check.
 */
export function hostForProtocol(incoming: Incoming, host: string): string {
  const h = host.trim();
  if (incoming === "pop3" && /^imap\./i.test(h)) return h.replace(/^imap\./i, "pop3.");
  if (incoming === "imap" && /^pop3?\./i.test(h)) return h.replace(/^pop3?\./i, "imap.");
  return h;
}
