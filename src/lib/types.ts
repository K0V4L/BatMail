// Mirrors crates/batmail-core/src/signatures.rs (serde field names).

import type { Templates } from "./templates";

export type ComposeAction = "compose" | "reply" | "reply_all" | "forward";
export type Placement = "above_quote" | "below_quote";

export interface Alias { email: string; name: string; role?: string; phone?: string }
export interface QuickTemplate { name: string; text: string }
export interface Signature { name: string; text: string; html: string }
export interface RuleMatch {
  alias_id?: string;
  actions?: ComposeAction[];
  recipient_domains_exclude?: string[];
  all_recipients_match_domain?: string[];
}
export interface Rule {
  id: string;
  priority: number;
  enabled?: boolean;
  match?: RuleMatch;
  apply: { signature_id: string; placement?: Placement };
}
export interface SignatureConfig {
  globals?: Record<string, string>;
  aliases: Record<string, Alias>;
  signatures: Record<string, Signature>;
  rules?: Rule[];
  default_signature_id?: string;
  /** Message templates with %Macros, per compose action. */
  templates?: Templates;
  /** Per-account overrides of `templates`, keyed by alias id; missing actions fall back to `templates`. */
  alias_templates?: Record<string, Partial<Templates>>;
  /** Per-folder (label) templates, like folder templates in The Bat!; they win over account templates. */
  folder_templates?: Record<string, Partial<Templates>>;
  /** Per-contact templates keyed by address (`anna@klient.pl`) or domain (`@klient.pl`); they win over all others. */
  contact_templates?: Record<string, Partial<Templates>>;
  /** Quick Templates: inserted by name (type the name and press ⌃Space) or with %QInclude="name". */
  quick_templates?: QuickTemplate[];
  /** Sorting Office filters; evaluated by the Rust core (see crates/batmail-core/src/filters.rs). */
  filters?: unknown[];
}
export interface FilterReport { processed: number; changed: number; skipped_effects?: number; /** Deleted on the server. */ to_delete?: number[] }
/** Result of a Sorting Office event (new mail, read, replied), see src-tauri/src/sorting_office.rs. */
export interface EventReport {
  deleted: number;
  /** Messages for the window to print. */
  print: number[];
  processed: number; changed: number; captured: number; sent: number; files: number; programs: number; skipped: number; errors: string[];
}
export interface Approved { folders: string[]; programs: string[]; /** For %Put, %Cookie and %AttachFile in templates. */ files?: string[] }
export interface ComposeContext { alias_id: string; action: ComposeAction; recipients: string[] }
export interface ResolvedSignature {
  rule_id: string | null;
  signature_id: string;
  placement: Placement;
  text: string;
  html: string;
}

// Mirrors crates/batmail-core/src/store.rs.
export interface MessageRow {
  id: number;
  account_id: number;
  gm_thrid: number;
  from_name: string;
  from_email: string;
  subject: string;
  date_ts: number;
  snippet: string;
  has_attachments: boolean;
  seen: boolean;
  starred: boolean;
  color: string | null;
  parked: boolean;
  /** In the local Trash ("Delete locally"); can be restored. */
  trashed?: boolean;
  /** 1 high, 0 normal, -1 low. */
  priority?: number;
  /** Approximate size in bytes. */
  size: number;
}
/** Order, tab and length of the message list; applied in this order. */
export interface ListView { sort: "date" | "from" | "subject"; desc: boolean; only: "all" | "unread" | "flagged" | "parked"; limit: number; /** Threads kept together, oldest message first in each. */ threads?: boolean }
export interface AccountInfo { id: number; email: string; display_name: string }
export interface GmailStatus { client_id: string; has_secret: boolean; email: string; connected: boolean; mark_seen_on_server: boolean }
export interface SyncSummary { folder: string; added: number; refreshed: number; skipped: number; marked_seen: number; more?: boolean }
export interface LabelInfo { label: string; total: number; unread: number }
export interface StoredMessage {
  id: number;
  account_id: number;
  gm_thrid: number;
  rfc_message_id: string;
  references: string[];
  subject: string;
  from_name: string;
  from_email: string;
  to: string[];
  cc: string[];
  date_ts: number;
  body_text: string;
  /** The text/html part, if the message has one. */
  body_html?: string | null;
  has_attachments: boolean;
  seen: boolean;
  starred: boolean;
  /** Addresses from Reply-To; empty: reply to the sender. */
  reply_to?: string[];
  /** 1 high, 0 normal, -1 low. */
  priority?: number;
  /** Who asked for a read receipt; empty when nobody did or it was answered. */
  receipt_to?: string;
}
/** A message not (known to be) sent; `to` holds everyone who gets it. */
export interface OutboxEntry { id: number; subject: string; to: string[]; status: "pending" | "sending" | "failed" | "uncertain"; error: string;
  /** Goes out by itself at this time. */
  send_at?: number | null;
  /** Can be opened in the composer and changed. */
  editable?: boolean }
export interface Reminder { message_id: number; account_id: number; from_name: string; from_email: string; subject: string; due_ts: number; note: string; notified: boolean }
export interface DueReport { sent: number; failed: number; errors: string[] }
export interface AutoBackupStatus { folder: string | null; days: number; keep: number; last_ts: number; has_password: boolean; due: boolean }
export interface MessageSource {
  text: string;
  /** False: rebuilt from the local copy, because the original could not be read. */
  original: boolean;
  /** Why the server did not give the original. */
  reason: string;
  size: number;
  truncated: boolean;
}
export interface SendDraft {
  from_name: string; from_email: string; to: string[]; cc: string[];
  /** Hidden recipients: on the envelope only, never in the headers. */
  bcc: string[]; subject: string;
  body_text: string; body_html: string; in_reply_to: string | null; references: string[];
  attachments: { filename: string; content_type: string; content_base64: string }[];
  /** 1 high, 0 normal, -1 low. */
  priority: number;
  request_receipt: boolean;
  /** Unix time to send it at; none: now. */
  send_at?: number | null;
  /** Draft kept until a message sent later is gone. */
  draft_id?: number | null;
  /** OpenPGP or S/MIME signing/encryption (done in Rust when sending). */
  security?: { scheme: "pgp" | "smime"; sign: boolean; encrypt: boolean } | null;
}
/** `warning`: sent, but the server's Sent folder has no copy, and why. */
export interface DeliveryResult { id: number; status: string; error: string; warning?: string }
export interface AttachmentInfo { id: number; filename: string; content_type: string; size: number; available: boolean; risky: boolean; content_id?: string | null }
export interface AttachmentList { state: string; items: AttachmentInfo[] }
export interface ImportReport { found: number; added: number; duplicates: number; skipped: number }
export interface Contact { name: string; email: string; count: number; saved: boolean }
/** Contact fields beyond name, primary address and note (crates/batmail-core/src/addressbook.rs). */
export interface ContactDetails {
  first_name: string; last_name: string; nickname: string;
  /** Additional addresses; the primary one is `email` of the contact. */
  emails: string[];
  phone_work: string; phone_home: string; phone_mobile: string;
  company: string; job_title: string;
  street: string; city: string; postal_code: string; region: string; country: string;
  website: string;
  /** YYYY-MM-DD */
  birthday: string;
}
export interface SavedContact {
  id: number; name: string; email: string; note: string;
  details: ContactDetails;
  /** data:image/…;base64,… or empty */
  photo: string;
  /** Ids of the groups the contact belongs to. */
  groups: number[];
}
export type ContactInput = Omit<SavedContact, "id">;
/** A group of contacts (mailing list). `hidden`: members go to Bcc when writing to the group. */
export interface ContactGroup { id: number; name: string; note: string; hidden: boolean; members: number[] }
export interface ContactImportReport { found: number; added: number; updated: number; unchanged: number; skipped: number; groups: number }
export type ContactFormat = "vcf" | "csv" | "ldif";
export type MessageFormat = "eml" | "mbox" | "csv";
export type ExportScope = { kind: "messages"; ids: number[] } | { kind: "label"; label: string } | { kind: "all" };
export interface Exported { count: number; path: string }

// Sorting Office filter definitions, mirroring crates/batmail-core/src/filters.rs.
export type FilterField = "from" | "recipients" | "subject" | "body" | "header";
export type FilterOp = "contains" | "equals" | "starts_with" | "ends_with" | "regex";
export type FilterCondition =
  | { type: "text"; field: FilterField; op: FilterOp; value: string; negate?: boolean; /** Name of the header, for `field: "header"`. */ header?: string }
  | { type: "has_attachment"; value?: boolean }
  /** Over: larger or older; under: smaller or newer. */
  | { type: "size"; cmp: "over" | "under"; kb: number }
  | { type: "age"; cmp: "over" | "under"; days: number }
  | { type: "group"; mode: "all" | "any"; conditions: FilterCondition[] };
export type FilterAction =
  | { type: "add_label"; label: string }
  | { type: "remove_label"; label: string }
  | { type: "move_to"; label: string }
  | { type: "copy_to"; label: string }
  | { type: "delete" }
  | { type: "delete_from_server" }
  | { type: "print" }
  | { type: "mark_read" }
  | { type: "star" }
  | { type: "set_color"; color: string }
  | { type: "mark_unread" }
  | { type: "park" }
  | { type: "forward"; to: string; note?: string }
  | { type: "redirect"; to: string }
  | { type: "auto_reply"; subject?: string; text: string }
  | { type: "capture_address" }
  | { type: "export"; folder: string }
  | { type: "save_attachments"; folder: string }
  | { type: "run_program"; path: string };
/** What folders mean in the account shown: Gmail labels, IMAP folders, or only StormBox's own. */
export type FolderMode = "gmail" | "imap" | "local";
/** When a filter runs, like the filter groups of The Bat!'s Sorting Office. */
export type FilterCategory = "incoming" | "outgoing" | "read" | "replied";
export interface FilterDef {
  id: string;
  name?: string;
  enabled?: boolean;
  mode?: "all" | "any";
  /** Default: incoming. */
  category?: FilterCategory;
  conditions: FilterCondition[];
  actions: FilterAction[];
  stop?: boolean;
  /** Runs only when the user starts the filters by hand. */
  manual?: boolean;
}

/** Result of "delete from server". `done: false` means it is queued for the next mail check. */
export interface ServerDelete { done: boolean; to_trash: boolean; error: string }
