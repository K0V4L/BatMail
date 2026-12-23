import type { AddressBook, BooksApi } from "../address-books";
import type { DispatcherApi } from "../dispatcher";
import type { Note, NotesApi } from "../notes";
import type { Finder } from "./finder";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { mockBackend, scheduleMock } from "./mock-db";
import { t } from "../i18n";
import type { Arrivals } from "./notify";
import { parseDraft, type DraftPayload, type EncodedFile, type StoredDraft } from "./drafts";
import { resolveSignatureLocal } from "./signatures";
import { expandTemplateLocal, type Expanded, type MacroContext } from "./templates";
import type { AccountSync, MailAccount, MailAccountView, Preset, TestResult } from "./accounts";
import type {
  ListView, Approved, EventReport, FilterCategory, FolderMode,
  AccountInfo, AttachmentList, ServerDelete, ComposeContext, Contact, ContactFormat, ContactGroup, ContactImportReport, ContactInput, DeliveryResult, DueReport, Reminder, AutoBackupStatus, ExportScope, Exported, MessageFormat, SendDraft, GmailStatus, SyncSummary, FilterReport, ImportReport, LabelInfo, SavedContact, MessageRow, OutboxEntry, MessageSource, ResolvedSignature, SignatureConfig, StoredMessage,
} from "./types";

export interface Backend {
  listMessages(label: string, query: string, view: ListView): Promise<MessageRow[]>;
  listLabels(): Promise<LabelInfo[]>;
  /** Messages of every account that meet a search; `query` narrows them further. */
  findMessages(finder: Finder, query: string, view: ListView): Promise<MessageRow[]>;
  countFound(finders: Finder[]): Promise<{ total: number; unread: number }[]>;
  getMessage(id: number): Promise<StoredMessage | null>;
  /** Deletes the local copy only, without contacting the mail server. */
  /** Deletes the local copy for good (used in Trash). */
  deleteLocalMessage(id: number): Promise<void>;
  /** "Delete locally": moves the message to the local Trash. */
  trashLocalMessage(id: number): Promise<void>;
  restoreFromTrash(id: number): Promise<void>;
  /** Deletes for good everything in the local Trash; returns how many. */
  emptyTrash(): Promise<number>;
  /** Explicit "delete from server": to the server's Trash (POP3: deleted), and removed here. */
  deleteMessagesOnServer(ids: number[]): Promise<ServerDelete>;
  listAttachments(id: number): Promise<AttachmentList | null>;
  saveAttachment(id: number): Promise<boolean>;
  recoverAttachments(id: number): Promise<void>;
  /** Bytes of one attachment, for the preview. */
  attachmentBytes(id: number): Promise<Uint8Array>;
  /** Opens the attachment in the default app; `confirmed` after the warning for risky files. */
  openAttachment(id: number, confirmed: boolean): Promise<void>;
  /** Asks for a folder and saves all attachments of the message there; 0 when cancelled. */
  saveAllAttachments(messageId: number): Promise<number>;
  /** Removes the local copy of an attachment (the message on the server is not changed). */
  deleteAttachment(id: number): Promise<void>;
  setMessagesSeen(ids: number[], seen: boolean): Promise<void>;
  setMessagesStarred(ids: number[], starred: boolean): Promise<void>;
  setMessagesParked(ids: number[], parked: boolean): Promise<void>;
  /** Moves messages out of the folder they are shown in; the server follows in the background. */
  moveMessages(ids: number[], from: string, to: string): Promise<number>;
  markFolderRead(label: string): Promise<number>;
  createFolder(name: string): Promise<void>;
  /** Resolves to the delimiter between folder levels (nested folders are renamed too). */
  renameFolder(label: string, name: string): Promise<string>;
  deleteFolder(label: string): Promise<void>;
  folderMode(): Promise<FolderMode>;
  /** Messages being written, kept on this computer only. */
  listDrafts(): Promise<StoredDraft[]>;
  /** `files` null keeps the attachments saved before. */
  saveDraft(id: number | null, payload: DraftPayload, files: EncodedFile[] | null): Promise<number>;
  draftFiles(id: number): Promise<EncodedFile[]>;
  deleteDraft(id: number): Promise<void>;
  outbox(): Promise<OutboxEntry[]>;
  /** Takes a message out of the outbox for good. */
  deleteQueued(id: number): Promise<void>;
  /** Takes a message back from the outbox for changes; gives the id of its draft. */
  reopenQueued(id: number): Promise<number>;
  /** Sends the messages whose time has come. */
  sendDue(): Promise<DueReport>;
  listReminders(): Promise<Reminder[]>;
  /** `due` null removes the reminder. */
  setReminder(id: number, due: number | null, note: string): Promise<void>;
  /** The system notification about the reminders due now was shown. */
  remindersNotified(): Promise<void>;
  /** The message as it came (read from the server again when it is not stored here). */
  messageSource(id: number): Promise<MessageSource>;
  /** Passes a message on unchanged; replies go to its author. */
  redirect(id: number, to: string, sender: { name: string; email: string }): Promise<DeliveryResult>;
  /** Sends the read receipt a message asks for, or (`sender` null) declines it for good. */
  answerReceipt(id: number, sender: { name: string; email: string } | null, subject: string, text: string): Promise<DeliveryResult | null>;
  /** Opens the print dialog; `title` names the job and a saved PDF. */
  print(title: string, direct?: boolean): Promise<void>;
  runFilters(filters: unknown[]): Promise<FilterReport>;
  /** What is wrong with a regular expression; null: nothing. */
  checkPattern(pattern: string): Promise<string | null>;
  importMail(data: Uint8Array, label: string): Promise<ImportReport>;
  suggestContacts(prefix: string, exclude: string[]): Promise<Contact[]>;
  /** Contacts of one book (null: the account's own), or of every book when `book` is left out. */
  listContacts(book?: number | null): Promise<SavedContact[]>;
  /** Adds to `book` (null: the account's own) or changes the contact where it is. */
  saveContact(id: number | null, contact: ContactInput, book: number | null): Promise<SavedContact>;
  deleteContact(id: number): Promise<void>;
  listGroups(book?: number | null): Promise<ContactGroup[]>;
  /** Adds (`id` null) or edits a group; `members` null keeps the current members. */
  saveGroup(id: number | null, name: string, note: string, hidden: boolean, members: number[] | null, book: number | null): Promise<ContactGroup>;
  /** Deletes the group only; its contacts stay. */
  deleteGroup(id: number): Promise<void>;
  listAccounts(): Promise<AccountInfo[]>;
  activeAccount(): Promise<number>;
  setActiveAccount(id: number): Promise<void>;
  /** Removes the account and its local data; resolves to the account shown afterwards (0: none). */
  deleteAccount(id: number): Promise<number>;
}

/** Rust store inside the app; in-memory TypeScript stand-in in a plain browser. */
const tauriBackend: Backend = {
  listMessages: (label, query, { limit, ...view }) => invoke("list_messages", { label, query: query.trim() || null, view, limit }),
  listLabels: () => invoke("list_labels"),
  findMessages: (finder, query, view) => invoke("find_messages", { finder, query, view, limit: view.limit }),
  countFound: (finders) => invoke("count_found", { finders }),
  getMessage: (id) => invoke("get_message", { id }),
  deleteLocalMessage: (id) => invoke("delete_local_message", { id }),
  trashLocalMessage: (id) => invoke("trash_local_message", { id }),
  restoreFromTrash: (id) => invoke("restore_from_trash", { id }),
  emptyTrash: () => invoke("empty_trash"),
  deleteMessagesOnServer: (ids) => invoke("delete_messages_on_server", { ids }),
  listAttachments: (messageId) => invoke("list_attachments", { messageId }),
  saveAttachment: (id) => invoke("save_attachment", { id }),
  recoverAttachments: (messageId) => invoke("recover_attachments", { messageId }),
  attachmentBytes: async (id) => new Uint8Array(await invoke<ArrayBuffer>("attachment_bytes", { id })),
  openAttachment: (id, confirmed) => invoke("open_attachment", { id, confirmed }),
  saveAllAttachments: (messageId) => invoke("save_all_attachments", { messageId }),
  deleteAttachment: (id) => invoke("delete_attachment", { id }),
  setMessagesSeen: (ids, seen) => invoke("set_messages_seen", { ids, seen }),
  setMessagesStarred: (ids, starred) => invoke("set_messages_starred", { ids, starred }),
  setMessagesParked: (ids, parked) => invoke("set_messages_parked", { ids, parked }),
  moveMessages: (ids, from, to) => invoke("move_messages", { ids, from, to }),
  markFolderRead: (label) => invoke("mark_folder_read", { label }),
  createFolder: (name) => invoke("folder_create", { name }),
  renameFolder: (label, name) => invoke("folder_rename", { label, name }),
  deleteFolder: (label) => invoke("folder_delete", { label }),
  folderMode: () => invoke("folder_mode"),
  deleteQueued: (id) => invoke("delete_queued", { id }),
  reopenQueued: (id) => invoke("reopen_queued", { id }),
  sendDue: () => invoke("send_due"),
  listReminders: () => invoke("list_reminders"),
  setReminder: (id, due, note) => invoke("set_reminder", { id, due, note }),
  remindersNotified: () => invoke("reminders_notified"),
  messageSource: (id) => invoke("message_source", { id }),
  redirect: (id, to, sender) => invoke("redirect_message", { id, to, sender }),
  answerReceipt: (id, sender, subject, text) => invoke("answer_receipt", { id, sender, subject, text }),
  print: (title, direct = false) => invoke("print_page", { title, direct }),
  listDrafts: async () => (await invoke<Parameters<typeof parseDraft>[0][]>("list_drafts")).map(parseDraft),
  saveDraft: (id, payload, files) => invoke("save_draft", { id, payloadJson: JSON.stringify(payload), filesJson: files && JSON.stringify(files) }),
  draftFiles: async (id) => JSON.parse(await invoke<string>("draft_files", { id })) as EncodedFile[],
  deleteDraft: (id) => invoke("delete_draft", { id }),
  outbox: () => invoke("outbox"),
  runFilters: (filters) => invoke("run_filters", { filters }),
  checkPattern: (pattern) => invoke("check_pattern", { pattern }),
  // A raw body avoids JSON-encoding megabytes of mbox; the label travels in a header.
  importMail: (data, label) => invoke("import_mail", data, { headers: { label: encodeURIComponent(label) } }),
  suggestContacts: (prefix, exclude) => invoke("suggest_contacts", { prefix, exclude }),
  listContacts: async (book) => invoke("list_contacts", { book: await bookId(book) }),
  saveContact: (id, contact, book) => invoke("save_contact", { id, contact, book }),
  deleteContact: (id) => invoke("delete_contact", { id }),
  listGroups: async (book) => invoke("list_contact_groups", { book: await bookId(book) }),
  saveGroup: (id, name, note, hidden, members, book) => invoke("save_contact_group", { id, name, note, hidden, members, book }),
  deleteGroup: (id) => invoke("delete_contact_group", { id }),
  listAccounts: () => invoke("list_accounts"),
  activeAccount: () => invoke("active_account"),
  setActiveAccount: (id) => invoke("set_active_account", { id }),
  deleteAccount: (id) => invoke("delete_account", { id }),
};

/** The core reads "no book" as "every book"; the account's own one has to be named. */
async function bookId(book: number | null | undefined): Promise<number | null> {
  if (book !== null) return book ?? null;
  return (await invoke<AddressBook[]>("list_books")).find((b) => !b.shared)?.id ?? null;
}

/** Address books and LDAP directories; the browser preview has only the account's own book. */
export const books: BooksApi = isTauri() ? {
  list: () => invoke("list_books"),
  save: (id, name) => invoke("save_book", { id, name }),
  remove: (id) => invoke("delete_book", { id }),
  transfer: (id, to, keep) => invoke("transfer_contact", { id, to, keep }),
  directories: () => invoke("list_directories"),
  saveDirectory: (directory, password) => invoke("save_directory", { directory, password }),
  removeDirectory: (id) => invoke("delete_directory", { id }),
  search: (id, query) => invoke("search_directory", { id, query }),
  suggest: (query) => invoke("suggest_from_directories", { query }),
} : {
  list: async () => [{ id: 1, name: "", shared: false, contacts: 0 }],
  save: async () => noExchange(),
  remove: async () => noExchange(),
  transfer: async () => noExchange(),
  directories: async () => [],
  saveDirectory: async () => noExchange(),
  removeDirectory: async () => noExchange(),
  search: async () => [],
  suggest: async () => [],
};

/** Gmail login and sync exist only in the app (Rust core); a browser has nothing to connect to. */
const noGmail = (): never => { throw new Error(t("be.onlyAppGmail")); };
export const gmail = {
  status: (): Promise<GmailStatus> => (isTauri() ? invoke("gmail_status") : Promise.resolve({ client_id: "", has_secret: false, email: "", connected: false, mark_seen_on_server: true })),
  saveSettings: (clientId: string, clientSecret: string, clearSecret: boolean): Promise<void> =>
    isTauri() ? invoke("gmail_save_settings", { clientId, clientSecret, clearSecret }) : noGmail(),
  setMarkSeen: (on: boolean): Promise<void> => (isTauri() ? invoke("gmail_set_mark_seen", { on }) : noGmail()),
  connect: (): Promise<string> => (isTauri() ? invoke("gmail_connect") : noGmail()),
  disconnect: (): Promise<void> => (isTauri() ? invoke("gmail_disconnect") : noGmail()),
  sync: (): Promise<SyncSummary> => (isTauri() ? invoke("gmail_sync") : noGmail()),
  send: (draft: SendDraft): Promise<DeliveryResult> => isTauri() ? invoke("send_gmail", { draft }) : draft.send_at ? scheduleMock(draft) : noGmail(),
  retry: (id: number): Promise<DeliveryResult> => isTauri() ? invoke("retry_gmail", { id }) : noGmail(),
};

/** Other mail accounts (IMAP/SMTP with a password) exist only in the app. */
export const mailAccounts = {
  list: (): Promise<MailAccountView[]> => (isTauri() ? invoke("mail_accounts") : Promise.resolve([])),
  preset: (email: string): Promise<Preset | null> => (isTauri() ? invoke("mail_account_preset", { email }) : Promise.resolve(null)),
  save: (account: MailAccount, password: string): Promise<number> =>
    isTauri() ? invoke("mail_account_save", { account, password }) : noGmail(),
  test: (account: MailAccount, password: string): Promise<TestResult> =>
    isTauri() ? invoke("mail_account_test", { account, password }) : noGmail(),
  /** Waiting for new mail with IMAP IDLE; the app then sends the "mail-arrived" event. */
  setInstant: (on: boolean): Promise<void> => (isTauri() ? invoke("set_instant_mail", { on }) : Promise.resolve()),
  /** Gmail (when connected) and every other account; one result per account. */
  syncAll: (): Promise<AccountSync[]> => (isTauri() ? invoke("sync_all_accounts") : Promise.resolve([])),
};

/** Sorting Office events and the folders/programs its filters may use (app only; in a browser nothing runs). */
export const sortingOffice = {
  event: (filters: unknown[], event: FilterCategory, ids: number[], own: string[], forwardTemplate: string): Promise<EventReport | null> =>
    isTauri()
      ? invoke("filter_event", { filters, event, ids, own, forwardTemplate, tzOffsetMinutes: -new Date().getTimezoneOffset() })
      : Promise.resolve(null),
  approved: (): Promise<Approved> => (isTauri() ? invoke("sorting_approved") : Promise.resolve({ folders: [], programs: [] })),
  canRunPrograms: (): Promise<boolean> => (isTauri() ? invoke("sorting_can_run_programs") : Promise.resolve(true)),
  pickFolder: (): Promise<string | null> => (isTauri() ? invoke("sorting_pick_folder") : Promise.reject(new Error(t("be.onlyAppFilters")))),
  /** A file for %Put, %Cookie or %AttachFile; templates may use only files picked this way. */
  pickFile: (): Promise<string | null> => (isTauri() ? invoke("template_pick_file") : Promise.reject(new Error(t("be.onlyAppFilters")))),
  readFile: (path: string): Promise<EncodedFile> => (isTauri() ? invoke("template_read_file", { path }) : Promise.reject(new Error(t("be.onlyAppFilters")))),
  pickProgram: (): Promise<string | null> => (isTauri() ? invoke("sorting_pick_program") : Promise.reject(new Error(t("be.onlyAppFilters")))),
};

export interface BackupInfo { created_at: number; app_version: string; accounts: number; messages: number; contacts: number; encrypted: boolean }
/** `info` is null for a password-protected backup until `inspect` opens it. */
export interface PickedBackup { path: string; info: BackupInfo | null; encrypted: boolean }
/** Error texts from Rust that the interface recognises (batmail_core::dbcrypt / backup). */
export const BACKUP_WRONG_PASSWORD = "Nieprawidłowe hasło kopii zapasowej";
export interface RestoredBackup { ui_settings: string; previous: string | null }

/** Backup and restore copy the app's database file, so they exist only in the app. */
const noBackup = (): never => { throw new Error(t("be.onlyAppBackup")); };
export const backups = {
  /** An empty `password` saves the backup unencrypted. */
  create: (fileName: string, uiSettings: string, password: string): Promise<string | null> =>
    isTauri() ? invoke("create_backup", { fileName, uiSettings, password: password || null }) : noBackup(),
  pick: (): Promise<PickedBackup | null> => (isTauri() ? invoke("pick_backup") : noBackup()),
  inspect: (path: string, password: string): Promise<BackupInfo> =>
    isTauri() ? invoke("inspect_backup", { path, password }) : noBackup(),
  restore: (path: string, password: string): Promise<RestoredBackup> =>
    isTauri() ? invoke("restore_backup", { path, password: password || null }) : noBackup(),
};

/** Backups made by themselves; the folder is chosen in a system dialog. */
export interface DatabaseStats { bytes: number; free_bytes: number; messages: number; attachments: number; attachment_bytes: number; duplicates: number }
export interface Freed { attachments: number; bytes: number }
/** Maintenance of the local database (app only); see crates/batmail-core/src/maintenance.rs. */
export const maintenance = {
  stats: (): Promise<DatabaseStats> => invoke("maintenance_stats"),
  check: (): Promise<{ damage: string[]; index_rebuilt: boolean }> => invoke("maintenance_check"),
  /** Bytes given back to the disk. */
  compact: (): Promise<number> => invoke("maintenance_compact"),
  duplicates: (): Promise<number> => invoke("maintenance_duplicates"),
  /** Local copies of attachments from before `before`; without `run` only counts them. */
  attachments: (before: number, minBytes: number, run: boolean): Promise<Freed> => invoke("maintenance_attachments", { before, minBytes, run }),
};

/** Application password (app only); see src-tauri/src/applock.rs. */
export const appLock = {
  available: isTauri,
  status: (): Promise<{ locked: boolean; has_password: boolean }> => invoke("app_lock_status"),
  unlock: (password: string): Promise<void> => invoke("app_unlock", { password }),
  /** Forgotten password: the locked database is put aside; resolves to its new path. */
  startOver: (): Promise<string> => invoke("app_start_over"),
  lock: (): Promise<void> => invoke("app_lock"),
  set: (current: string, password: string): Promise<void> => invoke("app_password_set", { current, password }),
  remove: (password: string): Promise<void> => invoke("app_password_remove", { password }),
};

export const dispatcher: DispatcherApi = {
  list: (email) => invoke("pop3_list", { email }),
  peek: (email, uidl) => invoke("pop3_peek", { email, uidl }),
  dispatch: (email, orders) => invoke("pop3_dispatch", { email, orders }),
};

const mockNotes: Note[] = [];
export const notes: NotesApi = isTauri() ? {
  list: () => invoke("list_notes"),
  save: (id, body) => invoke("save_note", { id, body }),
  remove: (id) => invoke("delete_note", { id }),
} : {
  list: async () => structuredClone(mockNotes),
  save: async (id, body) => {
    const updated_ts = Math.floor(Date.now() / 1000), old = mockNotes.find((n) => n.id === id);
    if (old) return Object.assign(old, { body, updated_ts }).id;
    const fresh = Math.max(0, ...mockNotes.map((n) => n.id)) + 1;
    mockNotes.unshift({ id: fresh, body, updated_ts });
    return fresh;
  },
  remove: async (id) => { const i = mockNotes.findIndex((n) => n.id === id); if (i >= 0) mockNotes.splice(i, 1); },
};

export const autoBackup = {
  available: isTauri,
  status: (): Promise<AutoBackupStatus> => (isTauri() ? invoke("auto_backup_status") : noBackup()),
  folder: (): Promise<string | null> => (isTauri() ? invoke("auto_backup_folder") : noBackup()),
  /** `password` null keeps the stored one, "" removes it. */
  save: (days: number, keep: number, password: string | null): Promise<void> => (isTauri() ? invoke("auto_backup_save", { days, keep, password }) : noBackup()),
  run: (stamp: string, uiSettings: string): Promise<string | null> => (isTauri() ? invoke("auto_backup_run", { stamp, uiSettings }) : noBackup()),
};

/** Export and contact import write and read files through system dialogs, so they exist only in the app. */
const noExchange = (): never => { throw new Error(t("be.onlyAppExport")); };
export const exchange = {
  /** `null` when the user cancels the dialog. */
  exportMessages: (scope: ExportScope, format: MessageFormat, lang: string, fileName: string): Promise<Exported | null> =>
    isTauri() ? invoke("export_messages", { scope, format, lang, fileName }) : noExchange(),
  importContacts: (book: number | null): Promise<ContactImportReport | null> => (isTauri() ? invoke("import_contacts", { book }) : noExchange()),
  exportContacts: (book: number | null, format: ContactFormat, groupId: number | null, fileName: string): Promise<Exported | null> =>
    isTauri() ? invoke("export_contacts", { book, format, groupId, fileName }) : noExchange(),
};

export const backend: Backend = isTauri() ? tauriBackend : mockBackend;

/** HTML reader: remote images come through the Rust side (Image Download Manager). */
export const reader = {
  /** One remote image as a data: URL. */
  fetchImage: (url: string): Promise<string> =>
    isTauri() ? invoke("fetch_remote_image", { url }) : Promise.reject(new Error(t("img.onlyApp"))),
};

export interface EncryptionStatus { encrypted: boolean; keychain: boolean }
/** At-rest encryption of the local database (SQLCipher); only in the app. */
export const dbEncryption = {
  status: (): Promise<EncryptionStatus | null> => (isTauri() ? invoke("db_encryption_status") : Promise.resolve(null)),
  set: (on: boolean): Promise<EncryptionStatus> =>
    isTauri() ? invoke("set_db_encryption", { on }) : Promise.reject(new Error(t("enc.onlyApp"))),
};

/** Rust engine inside the app; TypeScript fallback in a plain browser. */
export async function resolveSignature(config: SignatureConfig, context: ComposeContext): Promise<ResolvedSignature> {
  if (isTauri()) return invoke<ResolvedSignature>("resolve_signature", { config, context });
  return resolveSignatureLocal(config, context);
}

/** Expands %Macros of a template (Rust in the app, TypeScript in a browser). */
export async function expandTemplate(template: string, context: MacroContext): Promise<Expanded> {
  if (isTauri()) return invoke<Expanded>("expand_template", { template, context });
  return expandTemplateLocal(template, context);
}

export const runtimeName = (): string => (isTauri() ? "Tauri (Rust)" : t("runtime.browser"));

/** New mail notifications and the Dock number exist only in the app. */
export const notifier = {
  takeArrivals: (): Promise<Arrivals> => (isTauri() ? invoke("take_arrivals") : Promise.resolve({ count: 0, newest: [] })),
  show: (text: { title: string; body: string }, sound: boolean): Promise<void> => (isTauri() ? invoke("show_notification", { ...text, sound }) : Promise.resolve()),
  badge: (on: boolean): Promise<void> => (isTauri() ? invoke("update_badge", { on }) : Promise.resolve()),
};
