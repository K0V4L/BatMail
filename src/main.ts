import "./styles.css";
import { isTauri } from "@tauri-apps/api/core";
import defaultConfig from "./lib/default-config.json";
import { appLock, autoBackup, books, dispatcher, maintenance, notes, BACKUP_WRONG_PASSWORD, backend, backups, dbEncryption, exchange, gmail, mailAccounts, notifier, reader, expandTemplate, resolveSignature, runtimeName, sortingOffice } from "./lib/backend";
import { listen } from "@tauri-apps/api/event";
import { cidOf, renderMessageHtml } from "./lib/html-message";
import { domainOf as emailDomain, loadPolicy, savePolicy, trustFor, withDomain, withSender, type ImagePolicy } from "./lib/image-policy";
import { applyGroup, contactLabel, emptyDetails, groupAddresses, initials as contactInitials, matchingGroups, parseExtraEmails } from "./lib/contacts";
import { chooseTemplate, quickTemplateAt, quickTemplateMap, type TemplateSource } from "./lib/template-choice";
import { DEMO_EMAIL, identityLabel, pruneAccountIdentities, pruneDemoIdentities } from "./lib/demo-identities";
import { LOGOS_KEY, logoOf, parseLogos, withLogo } from "./lib/account-logos";
import { aliasId, domainOf, parsePort, hostForProtocol, portForSecurity, summarize, type Incoming, type MailAccount, type MailAccountView, type Security } from "./lib/accounts";
import { applyRestoredSettings, backupFileName, collectSettings } from "./lib/backup";
import { mountSignatureEditor, mountTemplateEditor } from "./template-editor";
import { deletes, mountFilterEditor, newFilter } from "./filter-editor";
import { IdleClock, LOCK_AFTER, lockAfter, setLockAfter } from "./lib/auto-lock";
import { bookName, editBook, editDirectory, sourceOf, sourceValue, transferContact, type AddressBook, type Directory, type FoundPerson, type Source } from "./address-books";
import { openDispatcher } from "./dispatcher";
import { openNotes } from "./notes";
import { showSaveState, writeSettings, type SaveState } from "./save-note";
import { SafeHtml, html } from "./lib/html";

const TRASH_SVG = new SafeHtml('<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h18"/><path d="M8 6V4h8v2"/><path d="M19 6l-1 14H6L5 6"/><path d="M10 11v6M14 11v6"/></svg>');
import { mountMenus, type MenuItem } from "./menus";
import { currentZoom, initZoom, setZoom, stepZoom } from "./zoom";
import { TRANSPARENCY_LEVELS, currentTransparency, initTransparency, previewTransparency, setTransparency } from "./highlight";
import { initPanes } from "./panes";
import { THEMES, currentTheme, initTheme, previewTheme, setTheme } from "./theme";
import { folderIcon } from "./folder-icons";
import { LANGS, LANG_NAMES, applyStatic, lang, locale, onLangChange, setLang, t, type Key } from "./i18n";
import { loadNotify, notificationText, saveNotify, type NotifyMode, type NotifySettings } from "./lib/notify";
import { replyRecipients } from "./lib/reply";
import { afterRemoval, nextUnread, range } from "./lib/selection";
import { hintFor, LIST_COMMANDS, shortcutFor, type Command } from "./lib/shortcuts";
import { openShortcuts, openToolbarSettings } from "./customize";
import { buttonFor, NEEDS_MESSAGE, renderToolbar } from "./toolbar";
import { renamedLabel, renameInConfig } from "./lib/folders";
import { INTERVALS, Scheduler, checkInterval, setCheckInterval, singleFlight } from "./mailcheck";
import { openPrivacyPolicy, showAbout } from "./about";
import { appVersion, autoCheckEnabled, checkForUpdates, setAutoCheck } from "./updates";
import { encodeAttachment, withinAttachmentLimit } from "./lib/attachment-files";
import { showPreview } from "./compose-preview";
import { MAX_TEXT_PREVIEW_BYTES, attachmentIcon, blobType, blockedRemoteCount, decodeText, htmlPreviewDocument, previewKind } from "./lib/attachment-preview";
import { canForward, captureSendSnapshot, composedBody, ComposeSender, DuplicateDeliveryError } from "./lib/send-composition";
import { confirmed } from "./lib/confirm";
import { deleteLocalMessage } from "./lib/delete-message";
import { composerSecurity, decryptedBody, ensureSendReady, formDialog, importKeyFromAttachment, initSecurity, prefillForReply, renderKeys, setComposerSecurity, showMessageSecurity, wasEncrypted } from "./security";
import { decodeFile, DraftKeeper, draftMatches, newSession, withoutSignature, type DraftPayload, type StoredDraft } from "./lib/drafts";
import { splitRecipients } from "./lib/signatures";
import { layOut, imagesReady, type PrintedMessage } from "./lib/print-message";
import { finderFrom, loadVirtual, REMINDERS, RESULTS, savedId, savedLabel, saveVirtual, UNIFIED, valuesOf, type Finder, type VirtualFolder } from "./lib/finder";
import { backupStamp, fromLocalInput, nextMorning, toLocalInput } from "./lib/when";
import { beforeCaret, bodyHtml, bodyText, focusBody, initBodyEditor, insertText, richByDefault, setBody, setRichBody } from "./body-editor";
import { composerWindows, composeTarget, ownWindow, setOwnWindow } from "./lib/compose-window";
import { withoutRichSignature } from "./lib/rich-text";
import { listRows, threadsOf } from "./lib/threads";
import { SIGNATURE_MARKER, type MacroContext } from "./lib/templates";
import type {
  AccountInfo, Approved, AttachmentInfo, AttachmentList, DeliveryResult, OutboxEntry, Reminder, EventReport, FilterCategory, QuickTemplate,
  ComposeAction, Contact, ContactDetails, ContactFormat, ContactGroup, ContactInput, ExportScope, FilterDef, MessageFormat, LabelInfo, MessageRow, ResolvedSignature, SavedContact, SignatureConfig, StoredMessage, SyncSummary,
} from "./lib/types";

type Tab = "mail" | "contacts" | "keys" | "rules" | "accounts" | "security";
type SortKey = "from" | "subject" | "date";

initTheme();
initTransparency();

const CONFIG_KEY = "batmail.config";
/** Signatures, templates and filters; kept across launches and carried by backups. */
let config: SignatureConfig = (() => {
  try {
    const saved = JSON.parse(localStorage.getItem(CONFIG_KEY) ?? "null") as SignatureConfig | null;
    if (saved?.aliases && saved.signatures) return saved;
  } catch { /* fall back to the defaults */ }
  return structuredClone(defaultConfig) as SignatureConfig;
})();
/** Set in a window that holds only the composer (see lib/compose-window.ts). */
const alone = isTauri() ? composeTarget(location.search) : null;
/** Result of the last write of the configuration. */
let saveState: SaveState = "auto";
/** Only the main window writes the configuration; a composer window would bring back an old one. */
const saveConfig = () => {
  if (alone) return;
  saveState = writeSettings(localStorage, CONFIG_KEY, config) ? "saved" : "failed";
  showSaveState($("rules-save-state"), saveState);
};
const state = {
  activeTab: "mail" as Tab,
  activeLabel: "INBOX",
  rows: [] as MessageRow[],
  /** The message open in the preview; null when none or several are selected. */
  selectedId: null as number | null,
  /** Selected messages; actions apply to all of them. */
  selection: new Set<number>(),
  /** Where a Shift selection starts, and where the keyboard is now. */
  anchorId: null as number | null,
  focusId: null as number | null,
  /** The message shown in the preview; reply/forward act on it. */
  current: null as StoredMessage | null,
  sort: { key: "date" as SortKey, dir: "desc" as "asc" | "desc" },
  filter: "all" as "all" | "unread" | "flagged" | "parked",
  action: "compose" as ComposeAction,
  /** Message the composer replies to / forwards. */
  parent: null as StoredMessage | null,
  resolved: null as ResolvedSignature | null,
  /** Caret position (code points) requested by %Cursor for the next composer opening. */
  pendingCursor: null as number | null,
  composeAttachments: [] as File[],
  /** Local drafts shown at the top of the Drafts folder. */
  drafts: [] as StoredDraft[],
  /** Messages waiting in the outbox, shown in its folder. */
  outbox: [] as OutboxEntry[],
  readerAttachments: null as AttachmentList | null,
  readerAttachmentError: "",
  /** Attachment highlighted in the bar (and shown in the preview, if it can be). */
  selectedAttachment: null as number | null,
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => {
  const el = document.getElementById(id);
  if (!el) throw new Error(`#${id} missing`);
  return el as T;
};
const input = (id: string) => $<HTMLInputElement>(id);

const ownEmails = () => new Set(Object.values(config.aliases).map((a) => a.email.toLowerCase()));
const emailOnly = (addr: string) => (addr.match(/<([^>]+)>/)?.[1] ?? addr).trim();
/** To, Cc and Bcc together, for signature rules. */
const allRecipients = () => ["comp-to", "comp-cc", "comp-bcc"].flatMap((id) => splitRecipients(input(id).value));

const SYSTEM_LABELS = new Set(["ALL", "INBOX", "SENT", "STARRED", "UNREAD", "PARKED", "ATTACHMENTS", "DRAFT", "SPAM", "TRASH"]);
/** Messages not sent yet; no server folder can have this name. */
const OUTBOX = "\\Outbox";
let virtualFolders: VirtualFolder[] = loadVirtual();
/** Last search in the Message Finder, shown as a folder until the next start. */
let lastSearch: Finder | null = null;

/** The search behind a view over several accounts; null for a folder of the account shown. */
function finderOf(label: string): Finder | null {
  if (label === UNIFIED) return { label: "INBOX" };
  if (label === REMINDERS) return { reminder: true };
  if (label === RESULTS) return lastSearch;
  const id = savedId(label);
  return id === null ? null : virtualFolders.find((v) => v.id === id)?.finder ?? null;
}

const finderName = (l: string): string | null => (l === UNIFIED ? t("fd.unified") : l === RESULTS ? t("fd.results") : l === REMINDERS ? t("rm.folder")
  : virtualFolders.find((v) => v.id === savedId(l))?.name ?? null);

const labelName = (l: string) => finderName(l) ?? (l === OUTBOX ? t("folder.OUTBOX") : SYSTEM_LABELS.has(l) ? t(`folder.${l}` as Key) : l);
/** System folders first, user labels after, like the folder tree of The Bat!. */
const LABEL_ORDER = ["INBOX", "STARRED", "UNREAD", "PARKED", "ATTACHMENTS", "ALL", "DRAFT", OUTBOX, "SENT"];
/** Always shown, after every other folder: local Trash ("Delete locally") and the server's Trash. */
const TRASH = "TRASH";
const VIRTUAL = new Set(["ALL", "STARRED", "UNREAD", "PARKED", "ATTACHMENTS", OUTBOX]);

/** Time today, otherwise the date. */
function formatDate(ts: number): string {
  const d = new Date(ts * 1000);
  return d.toDateString() === new Date().toDateString()
    ? d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString(locale(), { day: "numeric", month: "short" });
}
/** Row tint per colour group (full class names so Tailwind keeps them). */
const COLOR_ROW: Record<string, string> = {
  green: "border-l-green-500", blue: "border-l-sky-500", red: "border-l-red-500", yellow: "border-l-yellow-400", purple: "border-l-purple-500", gray: "border-l-slate-400",
};
const fromLabel = (r: { from_name: string; from_email: string }) => r.from_name || r.from_email;

// ---------- composer ----------

let resolveSeq = 0;
async function updateComposerPreview(): Promise<void> {
  const seq = ++resolveSeq;
  const badge = $("matched-rule-badge");
  try {
    const res = await resolveSignature(config, {
      alias_id: input("comp-from").value,
      action: state.action,
      recipients: allRecipients(),
    });
    if (seq !== resolveSeq) return; // a newer request already answered
    state.resolved = res;
    badge.textContent = res.rule_id ? t("comp.rule", { rule: res.rule_id, sig: res.signature_id }) : t("comp.ruleDefault", { sig: res.signature_id });
    // Signature HTML comes from the user's own template; substituted values are escaped by the engine.
    $("comp-sig-preview").innerHTML = res.html;
  } catch (e) {
    if (seq !== resolveSeq) return;
    state.resolved = null;
    badge.textContent = t("comp.error", { e: String(e) });
    $("comp-sig-preview").textContent = "";
  }
}

function setAction(act: ComposeAction): void {
  state.action = act;
  document.querySelectorAll<HTMLElement>(".action-pill").forEach((p) => {
    p.className = p.dataset.action === act
      ? "action-pill px-2 py-0.5 rounded bg-slate-800 text-white"
      : "action-pill px-2 py-0.5 rounded bg-white border border-slate-300 text-slate-700";
  });
  void updateComposerPreview();
}

function openComposer(): void {
  switchTab("mail");
  $("composer-pane").classList.remove("hidden");
  renderDraftControls();
  focusBody(state.pendingCursor);
}
const composerOpen = () => !$("composer-pane").classList.contains("hidden");

/** Esc and ✕: the composer goes away, its text stays in Drafts. */
async function closeComposer(): Promise<void> {
  if (!composerOpen()) return;
  const wasDirty = session.dirty;
  if (!(await releaseComposer())) return;
  $("composer-pane").classList.add("hidden");
  // A window opened for a new message in which nothing was written.
  if (alone?.fresh && !wasEdited) await keeper.close(session);
  else if ((wasDirty || alone) && session.id !== null) mailStatus(t("dr.kept"));
  await leaveWindow();
}

// ---------- composer in its own window ----------

/** Something was written in this composer window. */
let wasEdited = false;
/** The last thing `mailStatus` said here; the main window shows it when this one goes. */
let lastNews = { text: "", bad: false };

/** Closes this window if it is a composer window, once everything it started is done. */
async function leaveWindow(...after: Promise<unknown>[]): Promise<void> {
  if (!alone) return;
  await Promise.allSettled(after);
  await composerWindows.tell(lastNews).catch(() => undefined);
  await composerWindows.leave();
}

/** Moves the message from the pane to a window of its own; the pane is free for another one. */
async function popOut(): Promise<void> {
  if (!composerWindows.available() || alone || !composerOpen()) return;
  if (confidential()) { $("comp-status").textContent = t("cw.confidential"); return; }
  const s = session;
  const fresh = !s.dirty && s.id === null;
  try {
    await keeper.save(s, capturePayload(), state.composeAttachments);
    if (s.id === null || s !== session) return;
    await composerWindows.open({ draft: s.id, fresh, caret: state.pendingCursor });
  } catch (e) {
    // The message stays here.
    s.dirty = true;
    $("comp-status").textContent = t("cw.failed", { e: errorText(e) });
    return;
  }
  s.closed = true; // the window looks after the draft now
  $("composer-pane").classList.add("hidden");
  await draftsChanged();
}
$("btn-pop-out").classList.toggle("hidden", !composerWindows.available() || !!alone);
$("btn-pop-out").addEventListener("click", () => { state.pendingCursor = null; void popOut(); });

async function startAlone(): Promise<void> {
  if (!alone) return;
  document.documentElement.classList.add("compose-window");
  // What is under the composer must not take the keyboard.
  for (let el: Element = $("composer-pane"); el.parentElement && el !== document.body; el = el.parentElement) {
    for (const other of el.parentElement.children) if (other !== el) (other as HTMLElement).inert = true;
  }
  const title = () => composerWindows.setTitle(input("comp-subject").value.trim() || t("comp.title"));
  input("comp-subject").addEventListener("input", title);
  composerWindows.onClose(closeOrLeave);
  window.addEventListener("storage", (e) => {
    if (e.key !== CONFIG_KEY || !e.newValue) return;
    try { config = JSON.parse(e.newValue) as SignatureConfig; } catch { return; }
    void updateComposerPreview();
  });
  await openDraft(alone.draft);
  if (!composerOpen()) { await leaveWindow(); return; }
  title();
  if (alone.caret !== null) focusBody(alone.caret);
  await updateComposerPreview();
}
async function closeOrLeave(): Promise<void> {
  if (composerOpen()) await closeComposer(); else await leaveWindow();
}

// ---------- drafts ----------

const DRAFTS = "DRAFT";
/** The message in the composer. A new one starts with every message opened there. */
let session = newSession();
const keeper = new DraftKeeper({
  save: (id, payload, files) => backend.saveDraft(id, payload, files),
  remove: (id) => backend.deleteDraft(id),
}, encodeAttachment);

/** Encrypted messages and quotes of decrypted ones are never written to disk in plain text. */
const confidential = () => session.confidential || !!composerSecurity()?.encrypt;

const sendOptions = () => ({ priority: Number(input("comp-priority").value), receipt: input("comp-receipt").checked });
function setSendOptions(priority = 0, receipt = false): void {
  input("comp-priority").value = String(priority);
  input("comp-receipt").checked = receipt;
}

function capturePayload(): DraftPayload {
  const p = state.parent;
  return {
    aliasId: input("comp-from").value, action: state.action,
    to: input("comp-to").value, cc: input("comp-cc").value, bcc: input("comp-bcc").value,
    subject: input("comp-subject").value, body: bodyText(), html: bodyHtml(),
    parent: p && { id: p.id, rfc_message_id: p.rfc_message_id, references: p.references },
    security: composerSecurity(), ...sendOptions(), files: state.composeAttachments.length,
  };
}

async function outboxChanged(): Promise<void> {
  if (alone) return composerWindows.tell({ text: "", bad: false });
  await Promise.all([renderFolders(), state.activeLabel === OUTBOX ? refreshList() : undefined]);
}

/** Takes a message back from the outbox into the composer. */
async function editQueued(id: number): Promise<void> {
  if (!(await releaseComposer())) return;
  try {
    const draft = await backend.reopenQueued(id);
    await Promise.all([outboxChanged(), draftsChanged()]);
    await openDraft(draft);
  } catch (e) { mailStatus(errorText(e), true); }
}

async function retryQueued(id: number, button: HTMLButtonElement): Promise<void> {
  if (state.outbox.find((r) => r.id === id)?.send_at && !await confirmed(t("ob.scheduledConfirm"))) return;
  button.disabled = true;
  try {
    const r = await gmail.retry(id);
    mailStatus(deliveryStatus(r), r.status !== "sent" || !!r.warning);
  } catch (e) { mailStatus(errorText(e), true); }
  await outboxChanged();
}

async function deleteQueued(id: number): Promise<void> {
  if (!await confirmed(t("ob.deleteConfirm"))) return;
  try { await backend.deleteQueued(id); } catch (e) { mailStatus(errorText(e), true); }
  await outboxChanged();
}

async function draftsChanged(): Promise<void> {
  if (alone) return composerWindows.tell({ text: "", bad: false });
  await Promise.all([renderFolders(), state.activeLabel === DRAFTS ? refreshList() : undefined]);
}

const AUTOSAVE_MS = 2000;
let autosaveTimer: ReturnType<typeof setTimeout> | undefined;

/** Called after every edit; the draft is written at most once per `AUTOSAVE_MS`. */
function draftEdited(files = false): void {
  session.dirty = wasEdited = true;
  if (files) session.filesDirty = true;
  renderDraftControls();
  autosaveTimer ??= setTimeout(() => {
    autosaveTimer = undefined;
    void autosave();
  }, AUTOSAVE_MS);
}

async function autosave(): Promise<void> {
  const s = session;
  if (!s.dirty || s.closed) return;
  try {
    if (confidential()) {
      // Encryption was turned on after a plain draft had been saved.
      if (s.id !== null) { s.filesDirty = true; await keeper.forget(s); await draftsChanged(); }
      return;
    }
    const added = await keeper.save(s, capturePayload(), state.composeAttachments);
    if (s === session && !s.closed) $("draft-status").textContent = t("dr.saved", { time: nowParts().time });
    if (added) await draftsChanged();
  } catch (e) {
    if (s === session) $("draft-status").textContent = t("dr.saveFailed", { e: errorText(e) });
  }
}

function renderDraftControls(): void {
  if (confidential()) $("draft-status").textContent = t("dr.notSaved");
  else if (session.id === null) $("draft-status").textContent = "";
}

/** Makes sure the text in the composer is safe before it is closed or replaced; false: stay with it. */
async function releaseComposer(): Promise<boolean> {
  const s = session;
  if (!composerOpen() || !s.dirty || s.closed) return true;
  if (confidential()) {
    if (!await confirmed(t("dr.confirmConfidential"))) return false;
    await keeper.close(s);
    return true;
  }
  try {
    await keeper.save(s, capturePayload(), state.composeAttachments);
  } catch (e) {
    return await confirmed(t("dr.confirmSaveFailed", { e: errorText(e) }));
  }
  await draftsChanged();
  return true;
}

async function discardComposer(): Promise<void> {
  if ((session.dirty || session.id !== null) && !await confirmed(t("dr.confirmDiscard"))) return;
  $("composer-pane").classList.add("hidden");
  await keeper.close(session);
  await draftsChanged();
  await leaveWindow();
}

async function deleteDraft(id: number): Promise<void> {
  const draft = state.drafts.find((d) => d.id === id);
  if (await composerWindows.focus(id)) return;
  if (!draft || !await confirmed(t("dr.confirmDelete", { subject: draft.payload.subject || t("comp.noSubject") }))) return;
  if (session.id === id) {
    $("composer-pane").classList.add("hidden");
    await keeper.close(session);
  } else await backend.deleteDraft(id);
  mailStatus(t("dr.deleted"));
  await draftsChanged();
}

/** Fills the composer with a ready message (a draft, or an old message edited as new). */
function fillComposer(p: Omit<DraftPayload, "parent" | "files">, parent: StoredMessage | null, files: File[]): void {
  $("comp-status").textContent = t("comp.hint");
  $("comp-template-source").textContent = "";
  state.parent = parent;
  state.composeAttachments = files;
  renderComposeAttachments();
  setComposerSecurity(p.security ?? null);
  setSendOptions(p.priority, p.receipt);
  if (config.aliases[p.aliasId]) input("comp-from").value = p.aliasId;
  input("comp-to").value = p.to;
  input("comp-cc").value = p.cc;
  input("comp-bcc").value = p.bcc;
  input("comp-subject").value = p.subject;
  if (p.html === undefined) setBody(p.body, false); else setRichBody(p.html);
  state.pendingCursor = null;
  setAction(p.action);
  openComposer();
}

async function openDraft(id: number): Promise<void> {
  if (session.id === id && !session.closed && composerOpen()) return;
  if (!alone) {
    if (await composerWindows.focus(id)) return;
    if (ownWindow()) {
      try { await composerWindows.open({ draft: id, fresh: false, caret: null }); return; } catch (e) { mailStatus(t("cw.failed", { e: errorText(e) }), true); }
    }
  }
  if (!(await releaseComposer())) return;
  try {
    const draft = (await backend.listDrafts()).find((d) => d.id === id);
    if (!draft) throw new Error(t("dr.gone"));
    const files = (await backend.draftFiles(id)).map(decodeFile);
    const ref = draft.payload.parent;
    // The answered message may have been deleted since; its headers keep the thread together.
    const parent: StoredMessage | null = ref && ((await backend.getMessage(ref.id)) ?? {
      ...ref, account_id: 0, gm_thrid: 0, subject: "", from_name: "", from_email: "", to: [], cc: [], date_ts: 0, body_text: "", has_attachments: false, seen: true, starred: false,
    });
    session = newSession({ id });
    fillComposer(draft.payload, parent, files);
  } catch (e) {
    mailStatus(t("dr.openFailed", { e: errorText(e) }));
  }
}

/** Attachments of a stored message as files for the composer, and the names of those that cannot be had. */
async function messageFiles(m: StoredMessage): Promise<{ files: File[]; missing: string[] }> {
  if (!m.has_attachments) return { files: [], missing: [] };
  const list = await backend.listAttachments(m.id).catch(() => null);
  if (!list || !list.items.length) return { files: [], missing: [m.subject || t("comp.noSubject")] };
  // What is stored for an encrypted message is its ciphertext, useless to anyone else.
  if (wasEncrypted(m.id)) return { files: [], missing: list.items.map((a) => a.filename) };
  const files: File[] = [];
  const missing: string[] = [];
  for (const a of list.items) {
    try {
      const file = new File([(await backend.attachmentBytes(a.id)) as BlobPart], a.filename, { type: a.content_type.split(";")[0].trim() });
      if (withinAttachmentLimit([...files, file])) files.push(file);
      else missing.push(a.filename);
    } catch { missing.push(a.filename); }
  }
  return { files, missing };
}

const confirmMissing = (missing: string[]) => canForward(missing, () => confirmed(t("att.forwardMissing", { list: missing.join(", ") })));

/** "Edit as new": a copy of any message, e.g. a draft started in Gmail, as a new message. */
async function editAsNew(m: StoredMessage): Promise<void> {
  const text = decryptedBody(m.id) ?? m.body_text;
  const secret = wasEncrypted(m.id);
  if (!(await releaseComposer())) return;
  const { files, missing } = await messageFiles(m);
  if (!(await confirmMissing(missing))) return;
  const own = ownEmails().has(m.from_email.toLowerCase());
  const alias = Object.entries(config.aliases).find(([, a]) => a.email.toLowerCase() === m.from_email.toLowerCase())?.[0];
  session = newSession({ confidential: secret, filesDirty: files.length > 0 });
  fillComposer({
    aliasId: alias ?? input("comp-from").value, action: "compose", to: m.to.join(", "), cc: m.cc.join(", "), bcc: "",
    subject: m.subject, body: own ? withoutSignature(text) : text, security: null,
    // Pictures shown in the text come along as attachments.
    ...(richByDefault() && m.body_html && !secret ? { html: own ? withoutRichSignature(m.body_html) : m.body_html } : {}),
  }, null, files);
  if (ownWindow()) await popOut();
}

const withPrefix = (prefix: string, subject: string) =>
  new RegExp(`^${prefix}:`, "i").test(subject) ? subject : `${prefix}: ${subject}`;

/** Date and time as The Bat! writes them with %DateEn and %TimeLongEn. */
const inEnglish = (d: Date) => ({
  date_en: d.toLocaleDateString("en-US", { dateStyle: "full" }),
  time_en: d.toLocaleTimeString("en-US").replace(/\s/g, " "),
});

const nowParts = () => {
  const d = new Date();
  return {
    ...inEnglish(d),
    random: Math.floor(Math.random() * 1e9),
    date: d.toLocaleDateString(locale()),
    time: d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }),
  };
};

/** Values for %Macros in the composer: the message being written and the one it answers. */
function composeContext(parent: StoredMessage | null): MacroContext {
  const alias = config.aliases[input("comp-from").value];
  const to = splitRecipients(input("comp-to").value)[0] ?? "";
  const toAddr = emailOnly(to);
  return {
    original: parent && {
      from_name: parent.from_name || parent.from_email,
      from_addr: parent.from_email,
      subject: parent.subject,
      date: new Date(parent.date_ts * 1000).toLocaleDateString(locale()),
      time: new Date(parent.date_ts * 1000).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }),
      ...inEnglish(new Date(parent.date_ts * 1000)),
      message_id: parent.rfc_message_id,
      body: decryptedBody(parent.id) ?? parent.body_text,
      to: parent.to.join(", "),
      cc: parent.cc.join(", "),
    },
    from_name: alias?.name ?? "",
    from_addr: alias?.email ?? "",
    to_name: to.includes("<") ? to.slice(0, to.indexOf("<")).trim() : toAddr,
    to_addr: toAddr,
    subject: input("comp-subject").value,
    ...nowParts(),
    quick_templates: quickTemplateMap(config.quick_templates),
  };
}

function templateSourceLabel(source: TemplateSource): string {
  switch (source.kind) {
    case "contact": return t("tpl.src.contact", { key: source.key ?? "" });
    case "folder": return t("tpl.src.folder", { key: labelName(source.key ?? "") });
    case "alias": return t("tpl.src.alias");
    default: return t("tpl.src.global");
  }
}

/** Fills the body from the template of `action`, puts the caret at %Cursor and refreshes the signature. */
async function applyTemplate(action: ComposeAction, parent: StoredMessage | null, quoted?: string): Promise<void> {
  $("comp-status").textContent = t("comp.hint"); // not the result of the previous message
  const ctx = composeContext(parent);
  if (quoted !== undefined && ctx.original) ctx.original.body = quoted;
  // Like The Bat!: the contact's template, then the folder's, the account's and the global one.
  const { template, source } = chooseTemplate(config, action, {
    aliasId: input("comp-from").value,
    folder: state.activeLabel,
    recipients: splitRecipients(input("comp-to").value),
  });
  $("comp-template-source").textContent = t("comp.templateFrom", { source: templateSourceLabel(source) });
  const { text, cursor, attach } = await expandTemplate(template, ctx);
  setBody(text, richByDefault(), cursor);
  state.pendingCursor = cursor;
  setAction(action);
  openComposer();
  await attachFromTemplate(attach);
  if (ownWindow()) await popOut();
}

/** Adds the files a template asks for with %AttachFile; says which ones it could not. */
async function attachFromTemplate(paths: string[]): Promise<void> {
  if (!paths.length) return;
  const into = session;
  const files: File[] = [], refused: string[] = [];
  for (const path of paths) {
    try { files.push(decodeFile(await sortingOffice.readFile(path))); } catch { refused.push(path); }
  }
  if (session !== into) return; // another message meanwhile
  if (files.length && withinAttachmentLimit([...state.composeAttachments, ...files])) {
    state.composeAttachments = [...state.composeAttachments, ...files];
    renderComposeAttachments();
    session.filesDirty = true;
  } else if (files.length) $("comp-status").textContent = t("att.limit");
  if (refused.length) $("comp-status").textContent = t("te.fileRefused", { files: refused.join(", ") });
}

/** New message, optionally already addressed (set before the template, so %To macros see it). */
async function startNew(to = "", bcc = "", subject = ""): Promise<void> {
  if (!(await releaseComposer())) return;
  session = newSession();
  state.composeAttachments = [];
  setSendOptions();
  renderComposeAttachments();
  state.parent = null;
  setComposerSecurity(null);
  input("comp-to").value = to;
  input("comp-cc").value = "";
  input("comp-bcc").value = bcc;
  input("comp-subject").value = subject;
  await applyTemplate("compose", null);
}

/** Text marked in the preview, in a plain or an HTML message. */
function readerSelection(): string {
  const frame = $("reader-html").querySelector("iframe");
  const inFrame = frame?.contentDocument?.getSelection()?.toString().trim();
  if (inFrame) return inFrame;
  const sel = window.getSelection();
  return sel?.anchorNode && $("reader-body").contains(sel.anchorNode) ? sel.toString().trim() : "";
}

/** What of the original goes into %Quotes and %Text: everything, the marked text or nothing. */
type Quoting = "all" | "selection" | "none";

async function startReply(all: boolean, quoting: Quoting = "all"): Promise<void> {
  const parent = state.current;
  if (!parent) return;
  // F4 with nothing marked quotes the whole message.
  const quoted = quoting === "none" ? "" : quoting === "selection" ? readerSelection() || undefined : undefined;
  if (!(await releaseComposer())) return;
  session = newSession({ confidential: wasEncrypted(parent.id) });
  setSendOptions();
  state.composeAttachments = [];
  renderComposeAttachments();
  state.parent = parent;
  await answerFrom(parent);
  prefillForReply(parent.id);
  const recipients = replyRecipients(parent, ownEmails(), all);
  input("comp-to").value = recipients.to.join(", ");
  input("comp-cc").value = recipients.cc.join(", ");
  input("comp-bcc").value = "";
  input("comp-subject").value = withPrefix("Re", parent.subject);
  await applyTemplate(all ? "reply_all" : "reply", parent, quoted);
}

/** Forwards the message with its attachments; asks only when some of them are not available. */
async function startForward(): Promise<void> {
  const parent = state.current;
  if (!parent) return;
  const secret = wasEncrypted(parent.id);
  const { files, missing } = await messageFiles(parent);
  if (!(await confirmMissing(missing)) || !(await releaseComposer())) return;
  session = newSession({ confidential: secret, filesDirty: files.length > 0 });
  state.composeAttachments = files;
  setSendOptions();
  renderComposeAttachments();
  state.parent = parent;
  await answerFrom(parent);
  prefillForReply(parent.id);
  input("comp-to").value = "";
  input("comp-cc").value = "";
  input("comp-bcc").value = "";
  input("comp-subject").value = withPrefix("Fwd", parent.subject);
  await applyTemplate("forward", parent);
}

function deliveryStatus(result: DeliveryResult): string {
  const key = result.status === "sent" ? "comp.sent" : result.status === "pending" ? "comp.pending"
    : result.status === "failed" ? "comp.failed" : "comp.uncertain";
  return t(key, { id: result.id, error: result.error }) + (result.warning ? ` ${t("comp.noSentCopy", { e: result.warning })}` : "");
}

function renderComposeAttachments(): void {
  $("comp-attachments").innerHTML = state.composeAttachments.map((file, i) => html`
    <div>${file.name} (${formatSize(file.size)}) <button data-remove-attachment="${i}" class="underline">${t("att.remove")}</button></div>
  `.value).join("");
}

const composeSender = new ComposeSender({ resolve: resolveSignature, encode: encodeAttachment, send: gmail.send });

/** Sends the message, or with `sendAt` leaves it in the outbox until then. */
async function sendMessage(sendAt?: number): Promise<void> {
  const button = $<HTMLButtonElement>("btn-send-msg");
  const laterButton = $<HTMLButtonElement>("btn-send-later");
  button.disabled = laterButton.disabled = true;
  const sending = session;
  try {
    const aliasId = input("comp-from").value;
    if (!config.aliases[aliasId]) throw new Error(t("comp.signatureError"));
    const parent = state.action === "reply" || state.action === "reply_all" ? state.parent : null;
    const recipients = splitRecipients(input("comp-to").value);
    const cc = splitRecipients(input("comp-cc").value);
    const bcc = splitRecipients(input("comp-bcc").value);
    const security = composerSecurity();
    if (security) {
      $("comp-status").textContent = t("comp.checkingKeys");
      // Encrypting needs a key for everyone who gets the message, Cc and Bcc included.
      await ensureSendReady(security, config.aliases[aliasId].email, [...recipients, ...cc, ...bcc]);
    }
    // The draft stays until the message goes out, so it can still be changed; not in plain text for a secret one.
    if (sendAt !== undefined && !confidential()) await keeper.save(sending, capturePayload(), state.composeAttachments);
    const later = sendAt === undefined ? undefined : { sendAt, draftId: confidential() ? null : sending.id };
    const snapshot = captureSendSnapshot({
      config, aliasId, action: state.action,
      recipients, cc, bcc,
      subject: input("comp-subject").value.trim() || t("comp.noSubject"),
      body: bodyText(), html: bodyHtml(), parent, files: state.composeAttachments, security, later, ...sendOptions(),
    });
    const result = await composeSender.send(snapshot);
    if (result.status === "scheduled") {
      mailStatus(t("sl.scheduled", { id: result.id, when: whenText(sendAt!) }));
      sending.closed = true;
      if (sending === session) $("composer-pane").classList.add("hidden");
      void leaveWindow(draftsChanged());
    } else if (result.status === "sent") {
      // Back to the message list; anything else stays open, so the text can be corrected or sent again.
      mailStatus(deliveryStatus(result), !!result.warning);
      if (sending === session) $("composer-pane").classList.add("hidden");
      const cleared = keeper.close(sending).then(draftsChanged).catch((e) => mailStatus(errorText(e)));
      void leaveWindow(cleared, parent ? sortingEvent("replied", [parent.id]) : Promise.resolve());
    } else {
      $("comp-status").textContent = deliveryStatus(result);
    }
  } catch (e) {
    const message = e instanceof DuplicateDeliveryError ? t("comp.duplicate") : String(e instanceof Error ? e.message : e);
    $("comp-status").textContent = t("comp.error", { e: message });
  } finally {
    button.disabled = laterButton.disabled = false;
    void outboxChanged();
  }
}

/** Shows the message as the recipient will get it; nothing is saved or sent. */
async function previewMessage(): Promise<void> {
  try {
    const aliasId = input("comp-from").value;
    if (!config.aliases[aliasId]) throw new Error(t("comp.signatureError"));
    const [recipients, cc, bcc] = ["comp-to", "comp-cc", "comp-bcc"].map((id) => splitRecipients(input(id).value));
    const snapshot = captureSendSnapshot({
      config, aliasId, action: state.action, recipients, cc, bcc,
      subject: input("comp-subject").value.trim() || t("comp.noSubject"),
      body: bodyText(), html: bodyHtml(), parent: null, files: state.composeAttachments,
    });
    const { html: body } = await composedBody(snapshot, resolveSignature);
    if (!composerOpen()) return;
    const { name, email } = snapshot.alias;
    await showPreview({
      subject: snapshot.subject,
      headers: [
        [t("hdr.from"), name ? `${name} <${email}>` : email],
        [t("hdr.to"), recipients.join(", ") || "—"],
        ...(cc.length ? [[t("hdr.cc"), cc.join(", ")] as [string, string]] : []),
        ...(bcc.length ? [[t("pv.bcc"), bcc.join(", ")] as [string, string]] : []),
        ...(snapshot.files.length ? [[t("pr.attachments"), snapshot.files.map((f) => `${f.name} (${formatSize(f.size)})`).join(", ")] as [string, string]] : []),
      ],
      html: body,
    }, {
      // Only the signature can have pictures from the web, and it is the user's own.
      image: async (url) => remoteImages.get(url) ?? await fetchRemoteImage(url),
      send: () => $("btn-send-msg").click(),
    });
  } catch (e) { $("comp-status").textContent = t("comp.error", { e: errorText(e) }); }
}
$("btn-preview-msg").addEventListener("click", () => void previewMessage());

const whenText = (ts: number): string => new Date(ts * 1000).toLocaleString(locale(), { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** Asks for a time in the future, first showing `start` or the next morning. */
async function askWhen(texts: { title: string; note?: string; submit: string; label: string }, start?: number, note?: { label: string; value: string }): Promise<{ at: number; note: string } | null> {
  const v = await formDialog({
    title: texts.title, note: texts.note, submit: texts.submit,
    fields: [
      { id: "when", label: texts.label, type: "datetime-local", value: toLocalInput(start ? new Date(start * 1000) : nextMorning(new Date())), autofocus: true },
      ...(note ? [{ id: "note", label: note.label, type: "text" as const, value: note.value }] : []),
    ],
    check: (x) => ((fromLocalInput(String(x.when)) ?? 0) * 1000 > Date.now() ? null : t("sl.past")),
  });
  return v && { at: fromLocalInput(String(v.when))!, note: String(v.note ?? "").trim() };
}

$("btn-send-later").addEventListener("click", () => {
  void askWhen({ title: t("sl.title"), note: t("sl.note"), submit: t("sl.set"), label: t("sl.when") }).then((w) => (w ? sendMessage(w.at) : undefined));
});

// ---------- reminders ----------

let reminders: Reminder[] = [];

async function loadReminders(): Promise<void> {
  reminders = await backend.listReminders();
  renderDueReminders();
  if (state.current) renderReminderBar(state.current);
}

async function changeReminder(id: number, due: number | null, note = ""): Promise<void> {
  try { await backend.setReminder(id, due, note); } catch (e) { mailStatus(errorText(e), true); }
  await loadReminders();
  await Promise.all([renderFolders(), state.activeLabel === REMINDERS ? refreshList() : undefined]);
}

async function askReminder(id: number): Promise<void> {
  const old = reminders.find((r) => r.message_id === id);
  const start = old && old.due_ts * 1000 > Date.now() ? old.due_ts : undefined;
  const v = await askWhen({ title: t("rm.title"), submit: t("rm.set"), label: t("rm.when") }, start, { label: t("rm.note"), value: old?.note ?? "" });
  if (v) await changeReminder(id, v.at, v.note);
}

/** Above the message: when its reminder comes. */
function renderReminderBar(m: StoredMessage): void {
  const bar = $("reader-reminder");
  const r = reminders.find((x) => x.message_id === m.id);
  bar.classList.toggle("hidden", !r);
  bar.innerHTML = r ? html`<span aria-hidden="true">🔔</span><span>${t("rm.bar", { when: whenText(r.due_ts) })}${r.note ? ` · ${r.note}` : ""}</span>
    <button data-reminder="change">${t("rm.change")}</button><button data-reminder="remove">${t("rm.remove")}</button>`.value : "";
}
$("reader-reminder").addEventListener("click", (e) => {
  const what = (e.target as HTMLElement).closest<HTMLElement>("[data-reminder]")?.dataset.reminder;
  if (!what || !state.current) return;
  void (what === "change" ? askReminder(state.current.id) : changeReminder(state.current.id, null));
});

const dueReminders = () => reminders.filter((r) => r.due_ts * 1000 <= Date.now());

/** Under the menu: reminders whose time has come, until each is put off or done. */
function renderDueReminders(): void {
  const due = dueReminders();
  $("reminder-bar").classList.toggle("hidden", !due.length);
  $("reminder-bar").innerHTML = due.map((r) => html`<div data-message="${r.message_id}"><span aria-hidden="true">🔔</span>
    <b class="truncate max-w-md">${r.subject || t("comp.noSubject")}</b><span>${fromLabel(r)}${r.note ? ` · ${r.note}` : ""}</span>
    <button data-due="open">${t("rm.open")}</button><button data-due="hour">${t("rm.hour")}</button><button data-due="tomorrow">${t("rm.tomorrow")}</button><button data-due="done">${t("rm.done")}</button></div>`.value).join("");
}
$("reminder-bar").addEventListener("click", (e) => {
  const what = (e.target as HTMLElement).closest<HTMLElement>("[data-due]")?.dataset.due;
  const id = Number((e.target as HTMLElement).closest<HTMLElement>("[data-message]")?.dataset.message);
  const r = reminders.find((x) => x.message_id === id);
  if (!what || !r) return;
  void (async () => {
    if (what === "open") {
      if (!(await releaseComposer())) return;
      $("composer-pane").classList.add("hidden");
      switchTab("mail");
      input("search-input").value = "";
      await selectLabel(REMINDERS);
      await selectMessage(id);
    } else if (what === "done") await changeReminder(id, null);
    else await changeReminder(id, what === "hour" ? Math.floor(Date.now() / 1000) + 3600 : nextMorning(new Date()).getTime() / 1000, r.note);
  })();
});

// ---------- things done at their time ----------

let backupRetryAt = 0;

/** Every half a minute: messages to send, reminders to show, a backup to make. */
const clockTick = singleFlight(async () => {
  try {
    const r = await backend.sendDue();
    if (r.sent) mailStatus(t("sl.sent", { n: r.sent }));
    if (r.failed) mailStatus(t("sl.failed", { e: [...new Set(r.errors)].join("; ") }), true);
    if (r.sent || r.failed) await outboxChanged();
  } catch (e) { mailStatus(errorText(e), true); }
  try {
    const before = dueReminders().length;
    const fresh = dueReminders().filter((r) => !r.notified);
    if (fresh.length) {
      const text = fresh.length === 1 ? { title: fresh[0].subject || t("comp.noSubject"), body: fresh[0].note || fromLabel(fresh[0]) }
        : { title: t("rm.many", { n: fresh.length }), body: fresh.map((r) => r.subject || t("comp.noSubject")).slice(0, 4).join("\n") };
      // Without details, as set for new mail. Asked for by the user, a reminder shows even when those are off.
      await notifier.show(notifySettings.mode === "count" ? { title: "StormBOX", body: t("rm.many", { n: fresh.length }) } : text, notifySettings.sound);
      await backend.remindersNotified();
      await loadReminders();
    } else if (before) renderDueReminders();
  } catch (e) { console.warn("reminders", e); }
  if (!autoBackup.available() || Date.now() < backupRetryAt) return;
  try {
    if (!(await autoBackup.status()).due) return;
    const path = await autoBackup.run(backupStamp(new Date()), collectSettings(localStorage));
    if (path) mailStatus(t("bp.done", { path }));
  } catch (e) {
    backupRetryAt = Date.now() + 3_600_000;
    mailStatus(t("bp.failed", { e: errorText(e) }), true);
  }
});

/** Tools > Automatic backup. */
async function autoBackupSettings(): Promise<void> {
  try {
    const s = await autoBackup.status();
    const v = await formDialog({
      title: t("bp.title"), submit: t("bp.save"),
      note: [s.folder ? t("bp.folder", { folder: s.folder }) : t("bp.noFolder"), s.last_ts ? t("bp.last", { when: whenText(s.last_ts) }) : t("bp.never"), "", t("bp.note")].join("\n"),
      fields: [
        { id: "days", label: t("bp.every"), type: "select", value: String(s.days || 0), options: [["0", t("bp.off")], ["1", t("bp.daily")], ["7", t("bp.weekly")], ["30", t("bp.monthly")]] },
        { id: "keep", label: t("bp.keep"), type: "number", value: String(s.keep || 5) },
        { id: "pass", label: t(s.has_password ? "bp.pass" : "bk.pass"), type: "password" },
        { id: "again", label: t("bk.passAgain"), type: "password" },
        ...(s.has_password ? [{ id: "none", label: t("bp.noPass"), type: "checkbox" as const, value: false }] : []),
        ...(s.folder ? [{ id: "other", label: t("bp.newFolder"), type: "checkbox" as const, value: false }] : []),
      ],
      check: (x) => {
        const keep = Number(x.keep);
        if (!Number.isInteger(keep) || keep < 1 || keep > 365) return t("bp.keepBad");
        if (x.pass !== x.again) return t("bk.passMismatch");
        return x.pass && String(x.pass).length < MIN_BACKUP_PASSWORD ? t("bk.passShort", { n: MIN_BACKUP_PASSWORD }) : null;
      },
    });
    if (!v) return;
    const days = Number(v.days);
    const password = v.none ? "" : String(v.pass) || null;
    if (days && !password && (v.none || !s.has_password) && !await confirmed(t("bp.noPassConfirm"))) return;
    if (days && (!s.folder || v.other) && !(await autoBackup.folder())) return;
    await autoBackup.save(days, Number(v.keep), password);
    backupRetryAt = 0;
    mailStatus(t("bp.saved"));
    await clockTick();
  } catch (e) { alert(errorText(e)); }
}

// ---------- folder tree, message table, preview ----------

/** Adds (or renames) an account's identity in the sidebar list and the composer's From. */
function addIdentity(id: string, email: string, name: string): void {
  config.aliases[id] = { ...config.aliases[id], email, name };
  for (const selectId of ["sidebar-alias", "comp-from"]) {
    const select = $<HTMLSelectElement>(selectId);
    let option = Array.from(select.options).find((o) => o.value === id);
    if (!option) { option = new Option("", id); select.add(option); }
    option.textContent = identityLabel(config.aliases[id], selectId === "comp-from");
  }
}

/** Fills the sidebar list and the composer's From with the identities of the config. */
function renderIdentities(): void {
  for (const selectId of ["sidebar-alias", "comp-from"]) {
    const select = $<HTMLSelectElement>(selectId);
    const current = select.value;
    select.replaceChildren(...Object.entries(config.aliases).map(([id, a]) => new Option(identityLabel(a, selectId === "comp-from"), id)));
    if (config.aliases[current]) select.value = current;
  }
}

/**
 * A sender exists only while its account does. Runs after deleting an account and at startup, which
 * also cleans up after versions that left the sender of a deleted account in the saved config.
 */
async function dropIdentitiesWithoutAccount(deleted = ""): Promise<void> {
  // An error here must not pass for "no accounts": then nothing is removed.
  const [accounts, servers, connected] = await Promise.all([backend.listAccounts(), mailAccounts.list(), gmail.status()]);
  const emails = [...accounts, ...servers].map((a) => a.email);
  if (connected.email) emails.push(connected.email);
  const demo = !accounts.some((a) => a.email === DEMO_EMAIL) && pruneDemoIdentities(config);
  const own = pruneAccountIdentities(config, emails, deleted);
  if (!demo && !own) return;
  saveConfig();
  renderIdentities();
}

let activeAccountId = 0;
/** Folders of the account shown, in tree order (for "Move to"). */
let folderList: string[] = [];

let notifySettings: NotifySettings = loadNotify();

async function renderFolders(): Promise<void> {
  const labels = await backend.listLabels();
  const rank = (l: LabelInfo) => { if (l.label === TRASH) return LABEL_ORDER.length + 1; const i = LABEL_ORDER.indexOf(l.label); return i < 0 ? LABEL_ORDER.length : i; };
  const sorted = [...labels].sort((a, b) => rank(a) - rank(b) || a.label.localeCompare(b.label, locale()));
  const known = new Set(sorted.map((l) => l.label));
  const all: LabelInfo[] = [...LABEL_ORDER, TRASH].filter((l) => !known.has(l)).map((label) => ({ label, total: 0, unread: 0 })).concat(sorted)
    .sort((a, b) => rank(a) - rank(b) || a.label.localeCompare(b.label, locale()));
  const local = (await backend.listDrafts()).length;
  const queued = (await backend.outbox()).length;
  for (const l of all) {
    if (l.label === DRAFTS) l.total += local;
    if (l.label === OUTBOX) l.total = queued;
  }
  folderList = all.map((l) => l.label);
  const sum = all.reduce((t, l) => ({ unread: t.unread + (l.label === "INBOX" ? l.unread : 0), total: t.total + (l.label === "INBOX" ? l.total : 0) }), { unread: 0, total: 0 });
  const accounts = await backend.listAccounts();
  const activeId = await backend.activeAccount();
  activeAccountId = activeId;
  const gmailStatus = await gmail.status();
  if (gmailStatus.connected) {
    addIdentity("__gmail_account", gmailStatus.email, config.aliases["__gmail_account"]?.name ?? "");
  }
  for (const a of await mailAccounts.list().catch((): MailAccountView[] => [])) addIdentity(aliasId(a.email), a.email, a.name);
  const accountRow = (a: AccountInfo) => a.id === activeId
    ? html`<button data-account="${a.id}" class="w-full flex items-center px-2 py-1 font-semibold text-slate-900"><span class="flex-1 truncate text-left">▾ ${a.email}</span><span class="tree-count w-14 text-right">${sum.unread}</span><span class="tree-count w-14 text-right">${sum.total}</span></button>`.value
    : html`<button data-account="${a.id}" class="w-full flex items-center px-2 py-1 text-slate-500 hover:bg-slate-200/60"><span class="flex-1 truncate text-left">▸ ${a.email}</span></button>`.value;
  const folderRows = all.map((l) => html`
    <button data-label="${l.label}" style="${l.label !== state.activeLabel && folderColors[l.label] && FOLDER_COLORS[folderColors[l.label]] ? `background:${FOLDER_COLORS[folderColors[l.label]][1]};color:#1b1b1b` : ""}" class="folder-btn w-full flex items-center pl-6 pr-2 py-1 ${l.label === state.activeLabel ? "folder-active" : "text-slate-700 hover:bg-slate-200/60"} ${l.unread ? "font-semibold" : ""} ${VIRTUAL.has(l.label) ? "italic" : ""} ${FOLDER_COLORS[folderColors[l.label]] ? "folder-colored" : ""}">
      <span class="flex-1 truncate text-left">${folderIcon(l.label)} ${labelName(l.label)}</span>
      <span class="tree-count w-14 text-right">${l.unread || ""}</span><span class="tree-count w-14 text-right opacity-70">${l.total}</span>
    </button>`.value).join("");
  void notifier.badge(notifySettings.badge).catch(() => undefined);
  accountEmails = new Map(accounts.map((a) => [a.id, a.email]));
  finderLabels = [...(accounts.length > 1 ? [UNIFIED] : []), ...(reminders.length || state.activeLabel === REMINDERS ? [REMINDERS] : []), ...virtualFolders.map((v) => savedLabel(v.id)), ...(lastSearch ? [RESULTS] : [])];
  const finderRow = (l: string) => html`
    <button data-label="${l}" class="folder-btn w-full flex items-center pl-6 pr-2 py-1 ${l === state.activeLabel ? "folder-active" : "text-slate-700 hover:bg-slate-200/60"} ${foundCounts.get(l)?.unread ? "font-semibold" : ""}">
      <span class="flex-1 truncate text-left">${folderIcon(l)} ${labelName(l)}</span>
      <span class="tree-count w-14 text-right">${foundCounts.get(l)?.unread || ""}</span><span class="tree-count w-14 text-right opacity-70">${foundCounts.get(l)?.total ?? ""}</span>
    </button>`.value;
  const section = finderLabels.length
    ? html`<div class="px-2 py-1 font-semibold text-slate-500">${t("fd.section")}</div>`.value + finderLabels.map(finderRow).join("") : "";
  $("folder-tree").innerHTML = section + accounts.map((a) => accountRow(a) + (a.id === activeId ? folderRows : "")).join("");
  void countFinders();
}

/** Views over all accounts now in the tree, and how many messages each had at the last count. */
let finderLabels: string[] = [];
let accountEmails = new Map<number, string>();
const foundCounts = new Map<string, { total: number; unread: number }>();

/** Searches can take a moment in a large mailbox, so the tree shows the last counts until the new ones come. */
let countAgain = false;
const countFinders = async (): Promise<void> => {
  countAgain = true;
  await countAll().catch(() => undefined);
};
const countAll = singleFlight(async () => {
  while (countAgain) {
    countAgain = false;
    await countOnce();
  }
});
async function countOnce(): Promise<void> {
  const labels = finderLabels.filter((l) => finderOf(l));
  if (!labels.length) return;
  const counts = await backend.countFound(labels.map((l) => finderOf(l)!));
  const changed = labels.filter((l, i) => {
    const old = foundCounts.get(l);
    foundCounts.set(l, counts[i]);
    return old?.total !== counts[i].total || old.unread !== counts[i].unread;
  });
  for (const row of document.querySelectorAll<HTMLElement>("#folder-tree [data-label]")) {
    const n = changed.includes(row.dataset.label ?? "") ? foundCounts.get(row.dataset.label!) : undefined;
    if (!n) continue;
    row.classList.toggle("font-semibold", n.unread > 0);
    row.children[1].textContent = n.unread ? String(n.unread) : "";
    row.children[2].textContent = String(n.total);
  }
}

/** Message Finder: searches, and with a name also keeps the search as a virtual folder. */
async function openFinder(edit?: VirtualFolder, asFolder = false): Promise<void> {
  const accounts = await backend.listAccounts();
  const now = valuesOf(edit?.finder ?? (asFolder ? {} : lastSearch ?? {}));
  const text = (id: string, label: Key, type: "text" | "date" | "number" = "text", autofocus = false) => ({ id, label: t(label), type, value: String(now[id] ?? ""), autofocus });
  const check = (id: string, label: Key) => ({ id, label: t(label), type: "checkbox" as const, value: !!now[id] });
  const folders = folderList.filter((l) => !VIRTUAL.has(l) && l !== TRASH);
  if (now.label && !folders.includes(String(now.label))) folders.push(String(now.label));
  const v = await formDialog({
    title: t(edit ? "fd.edit" : "fd.title"), note: t("fd.note"), submit: t(edit ? "fd.save" : "fd.search"),
    fields: [
      text("text", "fd.text", "text", true),
      { id: "account", label: t("fd.account"), type: "select", value: String(now.account), options: [["", t("fd.anyAccount")], ...accounts.map((a): [string, string] => [String(a.id), a.email])] },
      text("from", "fd.from"),
      { id: "label", label: t("fd.folder"), type: "select", value: String(now.label), options: [["", t("fd.anyFolder")], ...folders.map((l): [string, string] => [l, labelName(l)])] },
      text("to", "fd.to"), text("party", "fd.party"), text("subject", "fd.subject"), text("body", "fd.body"),
      { id: "name", label: t(edit || asFolder ? "fd.nameEdit" : "fd.name"), type: "text", value: edit?.name },
      text("since", "fd.since", "date"), text("until", "fd.until", "date"), text("min", "fd.min", "number"), text("max", "fd.max", "number"),
      check("attachments", "fd.attachments"), check("unread", "fd.unread"), check("starred", "fd.starred"), check("reminder", "fd.reminder"),
    ],
    check: (x) => {
      if ((edit || asFolder) && !String(x.name).trim()) return t("fd.needName");
      return x.since && x.until && String(x.since) > String(x.until) ? t("fd.dates") : null;
    },
  });
  if (!v) return;
  const finder = finderFrom(v);
  const name = String(v.name).trim();
  let label = RESULTS;
  if (name) {
    const id = edit?.id ?? crypto.randomUUID();
    const folder = { id, name, finder };
    virtualFolders = edit ? virtualFolders.map((f) => (f.id === id ? folder : f)) : [...virtualFolders, folder];
    saveVirtual(virtualFolders);
    label = savedLabel(id);
    foundCounts.delete(label);
  } else {
    lastSearch = finder;
    foundCounts.delete(RESULTS);
  }
  input("search-input").value = "";
  switchTab("mail");
  await selectLabel(label);
}

/** All mail exchanged with an address, like the address history of The Bat!. */
async function showParty(address: string): Promise<void> {
  if (!address) return;
  lastSearch = { party: address };
  foundCounts.delete(RESULTS);
  input("search-input").value = "";
  switchTab("mail");
  await selectLabel(RESULTS);
}

/** The other side of a message: its sender, or whom I wrote to. */
async function showPartyOf(id: number): Promise<void> {
  const m = await backend.getMessage(id);
  if (m) await showParty(ownEmails().has(m.from_email.toLowerCase()) ? emailOnly(m.to[0] ?? "") : m.from_email);
}

// ---------- maintenance of the database ----------

const megabytes = (n: number): string => `${(n / 1048576).toLocaleString(locale(), { maximumFractionDigits: 1 })} MB`;

async function openMaintenance(): Promise<void> {
  try {
    mailStatus(t("mt.reading"));
    const s = await maintenance.stats();
    mailStatus("");
    const v = await formDialog({
      title: t("mt.title"), submit: t("mt.run"),
      note: t("mt.stats", { size: megabytes(s.bytes), free: megabytes(s.free_bytes), messages: s.messages, attachments: s.attachments, attached: megabytes(s.attachment_bytes) }),
      fields: [{ id: "what", label: t("mt.what"), type: "select", options: [
        ["check", t("mt.check")], ["compact", t("mt.compact")], ["duplicates", t("mt.duplicates", { n: s.duplicates })], ["attachments", t("mt.attachments")],
      ] }],
    });
    if (!v) return;
    if (v.what === "attachments") return await freeAttachments();
    mailStatus(t("mt.working"));
    if (v.what === "check") {
      const c = await maintenance.check();
      if (c.damage.length) alert(t("mt.damaged", { list: c.damage.slice(0, 5).join("\n") }));
      mailStatus(t(c.damage.length ? "mt.bad" : c.index_rebuilt ? "mt.reindexed" : "mt.ok"), c.damage.length > 0);
    } else if (v.what === "compact") mailStatus(t("mt.compacted", { size: megabytes(Math.max(0, await maintenance.compact())) }));
    else {
      mailStatus(t("mt.trashed", { n: await maintenance.duplicates() }));
      await Promise.all([renderFolders(), refreshList()]);
    }
  } catch (e) { mailStatus(errorText(e), true); }
}

async function freeAttachments(): Promise<void> {
  const v = await formDialog({
    title: t("mt.attachments"), note: t("mt.attachmentsNote"), submit: t("mt.count"),
    fields: [
      { id: "months", label: t("mt.months"), type: "number", value: "12", autofocus: true },
      { id: "mb", label: t("mt.mb"), type: "number", value: "1" },
    ],
    check: (x) => (Number(x.months) > 0 && Number(x.mb) >= 0 ? null : t("mt.positive")),
  });
  if (!v) return;
  const day = new Date();
  day.setMonth(day.getMonth() - Number(v.months));
  const before = Math.floor(day.getTime() / 1000), min = Math.round(Number(v.mb) * 1048576);
  const found = await maintenance.attachments(before, min, false);
  if (!found.attachments) { mailStatus(t("mt.nothing")); return; }
  if (!await confirmed(t("mt.confirm", { n: found.attachments, size: megabytes(found.bytes) }))) return;
  const freed = await maintenance.attachments(before, min, true);
  mailStatus(t("mt.freed", { n: freed.attachments, size: megabytes(freed.bytes) }));
  renderReader();
}

async function deleteVirtual(v: VirtualFolder): Promise<void> {
  if (!await confirmed(t("fd.deleteConfirm", { name: v.name }))) return;
  virtualFolders = virtualFolders.filter((f) => f.id !== v.id);
  saveVirtual(virtualFolders);
  if (state.activeLabel === savedLabel(v.id)) await selectLabel("INBOX"); else await renderFolders();
}

/** Menu of a view over several accounts, in place of the folder commands. */
function finderItems(label: string): MenuItem[] {
  const saved = virtualFolders.find((v) => v.id === savedId(label));
  return [
    { label: t("fd.new"), run: () => void openFinder(undefined, true) },
    { label: t("fd.change"), disabled: label === UNIFIED || label === REMINDERS, run: () => void openFinder(saved) },
    { label: t("fd.delete"), disabled: !saved, run: () => { if (saved) void deleteVirtual(saved); } },
  ];
}

const FOLDER_COLORS: Record<string, [Key, string]> = {
  pink: ["color.pink", "#e8a0a0"], blue: ["color.blue", "#8ec5f5"], purple: ["color.purple", "#c9a0dc"], green: ["color.green", "#9ad3a0"], yellow: ["color.yellow", "#e6d68a"],
};
const folderColors: Record<string, string> = (() => { try { return JSON.parse(localStorage.getItem("batmail.folderColors") ?? "{}"); } catch { return {}; } })();
function setFolderColor(label: string, color: string | null): void {
  if (color) folderColors[label] = color; else delete folderColors[label];
  try { localStorage.setItem("batmail.folderColors", JSON.stringify(folderColors)); } catch { /* storage unavailable */ }
  void renderFolders();
}

function formatSize(n: number): string {
  return n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB` : `${(n / 1048576).toFixed(1)} MB`;
}

const AVATAR_COLORS = ["#c0392b", "#2980b9", "#27ae60", "#8e44ad", "#d68910", "#16a085", "#7f8c8d"];
const initials = (n: string) => n.replace(/[<>"@.]/g, " ").trim().split(/\s+/).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("");

let accountLogos = parseLogos(localStorage.getItem(LOGOS_KEY));

function setAccountLogo(email: string, picture: string): void {
  const next = withLogo(accountLogos, email, picture);
  localStorage.setItem(LOGOS_KEY, JSON.stringify(next));
  accountLogos = next;
  renderTable();
}

/** Square next to a message: the logo of the user's own account, else the sender's initials. */
function senderAvatar(r: MessageRow): SafeHtml {
  const logo = logoOf(accountLogos, r.from_email);
  return logo ? html`<img src="${logo}" alt="" draggable="false" class="w-9 h-9 avatar shrink-0 object-cover" />`
    : html`<div class="w-9 h-9 avatar shrink-0 flex items-center justify-center text-white text-xs font-semibold" style="background:${AVATAR_COLORS[r.from_email.length % AVATAR_COLORS.length]}">${initials(fromLabel(r))}</div>`;
}

const THREADS_KEY = "batmail.threads";
/** View > Threads: replies under the message they belong to. */
let threadView = localStorage.getItem(THREADS_KEY) === "1";
/** Threads now open; the others show only their first message. */
const openThreads = new Set<number>();

const threadRows = () => listRows(state.rows, threadView, openThreads);
/** Messages now shown in the list, in its order. Replies in a closed thread are in `state.rows` only. */
const visibleRows = (): MessageRow[] => threadRows().map((r) => r.row);

function setThreadView(on: boolean): void {
  threadView = on;
  try { localStorage.setItem(THREADS_KEY, on ? "1" : "0"); } catch { /* storage unavailable */ }
  void restartList();
}

function toggleThread(thread: number, open: boolean): void {
  if (open) openThreads.add(thread); else openThreads.delete(thread);
  renderTable();
}

/** → opens the thread in focus; ← closes it and goes back to its first message. */
async function foldFocused(open: boolean): Promise<void> {
  const row = state.rows.find((r) => r.id === state.focusId);
  if (!threadView || !row || !threadsOf(state.rows).includes(row.gm_thrid)) return;
  toggleThread(row.gm_thrid, open);
  const root = state.rows.find((r) => r.gm_thrid === row.gm_thrid);
  if (!open && root && root.id !== row.id) await selectMessage(root.id);
}

function foldAll(open: boolean): void {
  openThreads.clear();
  if (open) for (const thread of threadsOf(state.rows)) openThreads.add(thread);
  renderTable();
}

/** In Trash, "delete" removes the local copy for good. */
const inTrash = (r: { id: number; trashed?: boolean }) => !!r.trashed || state.activeLabel === TRASH;

/** Local drafts belong to the Drafts folder only, under its "All" tab. */
const shownDrafts = (): StoredDraft[] => (state.activeLabel === DRAFTS && state.filter === "all"
  ? state.drafts.filter((d) => draftMatches(d.payload, input("search-input").value.trim())) : []);

const draftCard = ({ id, payload: p, updated_ts }: StoredDraft): string => html`
  <div data-draft="${id}" class="mail-card border-l-4 border-l-transparent cursor-pointer flex gap-2 px-2 py-2">
    <div class="flex flex-col items-center gap-1 text-slate-400 w-5 shrink-0 pt-0.5">
      <button data-delete-draft="${id}" aria-label="${t("dr.delete")}" title="${t("dr.delete")}" class="row-trash leading-none">${TRASH_SVG}</button>
    </div>
    <div class="w-9 h-9 avatar shrink-0 flex items-center justify-center text-white text-xs font-semibold bg-slate-500" aria-hidden="true">✎</div>
    <div class="min-w-0 flex-1 text-xs">
      <div class="flex justify-between gap-2"><span class="truncate text-slate-800">${p.to || p.cc || p.bcc || t("dr.noRecipient")}</span><span class="whitespace-nowrap text-slate-500">${formatDate(updated_ts)}</span></div>
      <div class="flex justify-between gap-2 text-slate-700"><span class="truncate">${p.subject || t("comp.noSubject")}</span><span class="whitespace-nowrap text-slate-500">${p.files ? "📎 " : ""}${t("dr.local")}</span></div>
      <div class="text-slate-500 line-clamp-2">${p.body.split(SIGNATURE_MARKER).join("").slice(0, 200)}</div>
    </div>
  </div>`.value;

const outboxCard = ({ id, subject, to, status, error, send_at: at, editable }: OutboxEntry): string => html`
  <div data-outbox="${id}" class="mail-card border-l-4 ${status === "pending" ? "border-l-sky-500" : status === "sending" ? "border-l-transparent" : "border-l-red-500"} flex gap-2 px-2 py-2">
    <div class="flex flex-col items-center gap-1 text-slate-400 w-5 shrink-0 pt-0.5">
      ${status === "sending" ? "" : html`<button data-delete-queued="${id}" aria-label="${t("ob.delete")}" title="${t("ob.delete")}" class="row-trash leading-none">${TRASH_SVG}</button>`}
    </div>
    <div class="min-w-0 flex-1 text-xs">
      <div class="truncate text-slate-800">${to.join(", ")}</div>
      <div class="truncate text-slate-700">${subject || t("comp.noSubject")}</div>
      <div class="text-slate-500">${status === "pending" && at ? t("ob.scheduled", { when: whenText(at) }) : t(`ob.${status}` as Key)}${error ? ` ${error}` : ""}</div>
      ${status === "pending" || status === "failed" ? html`<button data-retry="${id}" class="mt-1 underline text-sky-500 disabled:opacity-40">${t(at && status === "pending" ? "ob.sendNow" : "ob.retry")}</button>` : ""}
      ${editable && status !== "sending" && status !== "uncertain" ? html`<button data-edit-queued="${id}" class="mt-1 ml-2 underline text-sky-500">${t("ob.edit")}</button>` : ""}
    </div>
  </div>`.value;

function renderTable(): void {
  const rows = threadRows();
  const byAccount = accountEmails.size > 1 && !!finderOf(state.activeLabel);
  document.querySelectorAll<HTMLElement>(".ftab").forEach((t) => t.setAttribute("aria-pressed", String(t.dataset.filter === state.filter)));
  const drafts = shownDrafts();
  if (state.activeLabel === OUTBOX) {
    $("msg-rows").innerHTML = state.outbox.map(outboxCard).join("") || html`<div class="p-6 text-center text-slate-400 text-xs">${t("ob.empty")}</div>`.value;
  } else $("msg-rows").innerHTML = drafts.map(draftCard).join("") + (rows.length
    ? rows.map(({ row: r, replies, open, reply, hiddenUnread, date }) => html`
      <div data-id="${r.id}" draggable="true" class="mail-card ${reply ? "thread-reply " : ""}border-l-4 border-l-transparent cursor-pointer flex gap-2 px-2 py-2 ${state.selection.has(r.id) ? "selected " : ""}${COLOR_ROW[r.color ?? ""] ?? ""}">
        <div class="flex flex-col items-center gap-1 text-slate-400 w-5 shrink-0 pt-0.5">
          <button data-trash="${r.id}" aria-label="${t(inTrash(r) ? "msg.deleteForever" : "msg.delete")}" title="${t(inTrash(r) ? "msg.deleteForever" : "msg.delete")}" class="row-trash leading-none">${TRASH_SVG}</button>
          ${r.trashed ? html`<button data-restore="${r.id}" aria-label="${t("msg.restore")}" title="${t("msg.restore")}" class="leading-none hover:text-sky-500">↺</button>` : ""}
          <button data-star="${r.id}" data-starred="${r.starred}" aria-label="${t("row.star")}" class="leading-none ${r.starred ? "text-amber-400" : "hover:text-amber-400"}">${r.starred ? "★" : "☆"}</button>
          <button data-park="${r.id}" data-parked="${r.parked}" aria-label="${t("row.parked")}" title="${t("row.parked")}" class="text-[10px] leading-none border rounded-sm px-0.5 ${r.parked ? "bg-sky-500 text-white border-sky-500" : "border-slate-400 hover:text-sky-400"}">P</button>
          ${replies ? html`<button data-thread="${r.gm_thrid}" aria-expanded="${open}" aria-label="${open ? t("th.collapse") : t("th.expand", { n: replies })}" title="${open ? t("th.collapse") : t("th.expand", { n: replies })}" class="text-[10px] leading-none hover:text-sky-400 ${hiddenUnread ? "font-bold text-sky-400" : ""}">${open ? "▾" : "▸"}${replies + 1}</button>` : ""}
        </div>
        ${senderAvatar(r)}
        <div class="min-w-0 flex-1 text-xs">
          <div class="flex justify-between gap-2"><span class="truncate text-slate-800 ${r.seen && !hiddenUnread ? "" : "font-bold"}">${fromLabel(r)}</span><span class="whitespace-nowrap text-slate-500">${formatDate(date)}</span></div>
          <div class="flex justify-between gap-2 text-slate-700 ${r.seen && !hiddenUnread ? "" : "font-bold"}"><span class="truncate">${r.priority === 1 ? html`<span class="text-red-500" title="${t("pri.high")}">❗</span>` : ""}${r.subject}</span><span class="whitespace-nowrap font-normal text-slate-500">${r.has_attachments ? "📎 " : ""}${formatSize(r.size)}</span></div>
          <div class="text-slate-500 line-clamp-2">${r.snippet}</div>
          ${byAccount ? html`<div class="text-[10px] text-slate-400 truncate">${accountEmails.get(r.account_id) ?? ""}</div>` : ""}
        </div>
      </div>`.value).join("")
    : drafts.length ? "" : `<div class="p-6 text-center text-slate-400 text-xs">${t("list.empty")}</div>`);
  $("list-more").classList.toggle("hidden", !listMore);
  $("list-more").textContent = listMore ? t("list.more", { n: state.rows.length }) : "";
  for (const id of ["btn-reply", "btn-reply-all", "btn-forward"]) $<HTMLButtonElement>(id).disabled = !state.current;
  $<HTMLButtonElement>("btn-delete-server").disabled = !state.selection.size || deletingMessage;
  for (const id of NEEDS_MESSAGE) { const b = buttonFor(id); if (b) b.disabled = !state.selection.size; }
}

/** Messages loaded at once; scrolling to the end loads as many again. */
const PAGE = 500;
let listLimit = PAGE;
let listMore = false;
let listSeq = 0;

/** Shows the list from its beginning: another folder, search, order or tab. */
function restartList(): Promise<void> {
  listLimit = PAGE;
  $("table-pane").scrollTop = 0;
  return refreshList();
}

async function refreshList(): Promise<void> {
  const seq = ++listSeq;
  const label = state.activeLabel;
  const only = state.filter;
  const limit = listLimit;
  const finder = finderOf(label);
  // One more than shown tells whether there is anything further.
  const view = { sort: state.sort.key, desc: state.sort.dir === "desc", only, limit: limit + 1, threads: threadView };
  const [rows, drafts, outbox] = await Promise.all([
    label === OUTBOX ? [] : finder ? backend.findMessages(finder, input("search-input").value, view) : backend.listMessages(label, input("search-input").value, view),
    label === DRAFTS ? backend.listDrafts() : [],
    label === OUTBOX ? backend.outbox() : [],
  ]);
  if (seq !== listSeq) return; // a newer request shows its own answer
  listMore = rows.length > limit;
  rows.splice(limit);
  // Opening an unread message takes it off the list of unread ones; it stays in view while it is open.
  const at = state.rows.findIndex((r) => r.id === state.selectedId);
  if (at >= 0 && (only === "unread" || label === "UNREAD") && state.rows[at].seen && !rows.some((r) => r.id === state.selectedId)) {
    rows.splice(at, 0, state.rows[at]);
  }
  state.rows = rows;
  state.drafts = drafts;
  state.outbox = outbox;
  const shown = new Set(rows.map((r) => r.id));
  if (state.selectedId !== null && !shown.has(state.selectedId)) clearSelection();
  for (const id of state.selection) if (!shown.has(id)) state.selection.delete(id);
  // One message left of several: open it, as if it had been clicked.
  if (state.selectedId === null && state.selection.size === 1) void selectMessage([...state.selection][0]);
  else if (state.selectedId === null) renderReader();
  renderTable();
}

/** A receipt tells the sender when the message was opened, so it is never sent without asking. */
function renderReceiptBar(m: StoredMessage): void {
  const bar = $("reader-receipt");
  const asks = !!m.receipt_to && !ownEmails().has(m.from_email.toLowerCase());
  bar.classList.toggle("hidden", !asks);
  bar.innerHTML = asks ? html`<span aria-hidden="true">✉︎</span><span>${t("rc.asks", { email: m.receipt_to ?? "" })}</span>
    <button data-receipt="send">${t("rc.send")}</button><button data-receipt="decline">${t("rc.decline")}</button>`.value : "";
}

$("reader-receipt").addEventListener("click", (e) => {
  const button = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-receipt]");
  const m = state.current;
  if (!button || !m) return;
  $("reader-receipt").querySelectorAll("button").forEach((b) => (b.disabled = true));
  void (async () => {
    try {
      const me = await senderFor(m.account_id);
      const result = await backend.answerReceipt(m.id, button.dataset.receipt === "send" ? me : null,
        t("rc.subject", { subject: m.subject }), t("rc.text", { subject: m.subject, email: me.email }));
      m.receipt_to = "";
      if (result) listStatus(result.status === "sent" ? t("rc.sent") : deliveryStatus(result));
      void outboxChanged();
    } catch (err) { listStatus(errorText(err)); }
    if (state.current?.id === m.id) renderReceiptBar(m);
  })();
});

/** An account as a sender: only its own address may send from it. */
async function senderFor(id: number): Promise<{ name: string; email: string }> {
  const account = (await backend.listAccounts()).find((a) => a.id === id);
  if (!account) throw new Error(t("acc.none"));
  const alias = Object.values(config.aliases).find((a) => a.email.toLowerCase() === account.email.toLowerCase());
  return { name: alias?.name || account.display_name, email: account.email };
}

/** Message > Redirect: passes the message on unchanged. */
async function redirectMessage(m: StoredMessage): Promise<void> {
  const list = m.has_attachments ? await backend.listAttachments(m.id).catch(() => null) : null;
  const missing = m.has_attachments ? (list?.items.length ? list.items.filter((a) => !a.available).map((a) => a.filename) : [m.subject]) : [];
  if (!(await confirmMissing(missing))) return;
  const v = await formDialog({
    title: t("rd.title"), note: t("rd.note"), submit: t("rd.send"),
    fields: [{ id: "to", label: t("rd.to"), type: "text" }],
    check: (x) => (splitRecipients(String(x.to)).length ? null : t("rd.noTo")),
  });
  if (!v) return;
  try {
    listStatus(deliveryStatus(await backend.redirect(m.id, splitRecipients(String(v.to)).join(", "), await senderFor(m.account_id))));
  } catch (e) { listStatus(errorText(e)); }
  await outboxChanged();
}

function renderReader(): void {
  const m = state.current;
  $("reader-empty").classList.toggle("hidden", !!m);
  const n = state.selection.size;
  $("reader-empty").textContent = n > 1 ? `${t("sel.count", { n })}. ${t("sel.hint")}` : t("reader.empty");
  $("reader-content").classList.toggle("hidden", !m);
  if (!m) return;
  $("reader-subject").textContent = `${m.priority === 1 ? "❗ " : ""}${m.subject}`;
  $("reader-subject").title = m.priority ? t(m.priority > 0 ? "pri.high" : "pri.low") : "";
  renderReceiptBar(m);
  renderReminderBar(m);
  $("reader-headers").innerHTML = headerFields(m).map(([k, v]) => html`<dt class="text-slate-400">${k}:</dt><dd class="text-slate-800 break-words">${v}</dd>`.value).join("");
  renderReaderBody(m);
  const list = state.readerAttachments;
  const error = state.readerAttachmentError;
  const items = list?.items ?? [];
  const saveAllCount = items.filter((a) => a.available).length;
  $("reader-attachments").innerHTML = html`
    ${error ? html`<p>${error}</p>` : ""}
    ${m.has_attachments && !list && !error ? html`<p>${t("att.loading")}</p>` : ""}
    ${list && list.state !== "ready" ? html`<p>${t(list.state === "unknown" ? "att.unknown" : list.state === "too_large" ? "att.tooLargeReceived" : list.state === "too_many" ? "att.tooManyReceived" : "att.invalid")}</p>` : ""}
    ${list?.state === "unknown" ? html`<button id="recover-attachments" class="underline">${t("att.recover")}</button>` : ""}
    ${items.length ? html`<div class="att-bar" role="listbox" aria-label="${t("att.count", { n: items.length })}" title="${t("att.hint")}">
      <span class="text-slate-400 mr-1">📎 ${t("att.count", { n: items.length })}:</span>
      ${items.map((a) => html`<button class="att-chip ${a.id === state.selectedAttachment ? "selected" : ""} ${a.available ? "" : "unavailable"}"
          role="option" aria-selected="${a.id === state.selectedAttachment ? "true" : "false"}" data-att-id="${a.id}" title="${a.filename} (${a.content_type})">
        <span aria-hidden="true">${attachmentIcon(a.filename, a.content_type, a.risky)}</span>
        <span class="att-name">${a.filename}</span>
        <span class="att-size">${a.available ? formatSize(a.size) : list?.state === "ready" ? t("att.deleted") : formatSize(a.size)}</span>
      </button>`)}
      ${saveAllCount > 1 ? html`<button id="att-save-all" class="att-tool ml-auto">${t("att.saveAll")}</button>` : ""}
    </div>` : ""}
  `.value;
  readerMetaText = `${m.rfc_message_id} • ${t("reader.thread")} ${m.gm_thrid}`;
  $("reader-meta").textContent = readerMetaText;
}

// ---------- HTML reader and Image Download Manager ----------

const FORMAT_KEY = "batmail.reader.format";
/** HTML (as the sender designed it) or plain text, like View > Show as plain text in The Bat!. */
let readerFormat: "html" | "text" = (() => { try { return localStorage.getItem(FORMAT_KEY) === "text" ? "text" : "html"; } catch { return "html"; } })();
let imagePolicy: ImagePolicy = loadPolicy(localStorage);
/** Messages whose images were allowed once ("Show images"), for this session. */
const allowedMessages = new Set<number>();
/** Downloaded remote images by URL (data: URL, or null when the download failed). */
const remoteImages = new Map<string, string | null>();
const imagesInFlight = new Set<string>();
/** Inline (cid:) images of the message shown, by lowercase Content-ID. */
let cidImages = { messageId: -1, map: new Map<string, string>() };
/** Document now in the reader's iframe, so a re-render does not reload it. */
let shownDocument = "";
let shownRemote: string[] = [];
let readerMetaText = "";
const MAX_REMOTE_IMAGES = 60;
const MAX_INLINE_BYTES = 5 * 1024 * 1024;

function setReaderFormat(format: "html" | "text"): void {
  readerFormat = format;
  try { localStorage.setItem(FORMAT_KEY, format); } catch { /* storage unavailable */ }
  if (state.current) renderReaderBody(state.current);
}

function setImagePolicy(next: ImagePolicy): void {
  imagePolicy = next;
  savePolicy(localStorage, next);
  if (state.current) renderReaderBody(state.current);
  if (state.activeTab === "security") renderSecurity();
}

const imagesAllowed = (m: StoredMessage) => !!trustFor(imagePolicy, m.from_email) || allowedMessages.has(m.id);

/** Sanitised HTML of a message; remote images only when allowed and already downloaded. */
const safeHtml = (m: StoredMessage, cids: Map<string, string>) => renderMessageHtml(m.body_html ?? "", {
  cid: (id) => cids.get(id) ?? cids.get(id.split("@")[0]),
  remote: imagesAllowed(m) ? (url) => remoteImages.get(url) ?? undefined : undefined,
});

/** Header lines shown above a message and on paper. */
const headerFields = (m: StoredMessage): [string, string][] => [
  [t("hdr.from"), m.from_name ? `${m.from_name} <${m.from_email}>` : m.from_email],
  ...(m.reply_to?.length && m.reply_to.some((a) => emailOnly(a).toLowerCase() !== m.from_email.toLowerCase()) ? [[t("hdr.replyTo"), m.reply_to.join(", ")] as [string, string]] : []),
  [t("hdr.to"), m.to.join(", ")],
  ...(m.cc.length ? [[t("hdr.cc"), m.cc.join(", ")] as [string, string]] : []),
  [t("hdr.date"), new Date(m.date_ts * 1000).toLocaleString(locale())],
];

/** Messages laid out at once; more would take long to prepare. */
const MAX_PRINTED = 100;

/** Prints the selected messages as the reader shows them (HTML or text, the same images). */
/** Prints the selected messages, or those a filter chose, then without asking. */
async function printMessages(filtered?: number[]): Promise<void> {
  const ids = filtered ?? selectedIds();
  if (!ids.length) return;
  if (ids.length > MAX_PRINTED) { listStatus(t("pr.tooMany", { n: MAX_PRINTED })); return; }
  try {
    const pages: PrintedMessage[] = [];
    for (const id of ids) {
      const m = await backend.getMessage(id);
      if (!m) continue;
      const attachments = m.has_attachments ? await backend.listAttachments(id).catch(() => null) : null;
      const decrypted = decryptedBody(id);
      const asHtml = !!m.body_html && decrypted === null && readerFormat === "html";
      const names = attachments?.items.map((a) => a.filename) ?? [];
      pages.push({
        subject: m.subject,
        headers: [...headerFields(m), ...(names.length ? [[t("pr.attachments"), names.join(", ")] as [string, string]] : [])],
        html: asHtml ? safeHtml(m, await inlineImages(m, attachments)).document : null,
        text: decrypted ?? m.body_text,
      });
    }
    if (!pages.length) return;
    const area = $("print-area");
    layOut(area, pages);
    await imagesReady(area);
    await backend.print(pages.length === 1 ? pages[0].subject || t("comp.noSubject") : t("pr.many", { n: pages.length }), !!filtered);
  } catch (e) { listStatus(t("pr.failed", { e: errorText(e) })); }
}

/** Text or sanitised HTML of the message, plus the bar about remote images. */
function renderReaderBody(m: StoredMessage): void {
  // A message decrypted on request is shown as its decrypted text.
  const decrypted = decryptedBody(m.id);
  const hasHtml = !!m.body_html && decrypted === null;
  $("reader-format").classList.toggle("hidden", !hasHtml);
  $("reader-format").querySelectorAll<HTMLButtonElement>("button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.format === readerFormat)));
  const showHtml = hasHtml && readerFormat === "html";
  $("reader-body").classList.toggle("hidden", showHtml);
  $("reader-html").classList.toggle("hidden", !showHtml);
  if (!showHtml) {
    $("reader-body").textContent = decrypted ?? m.body_text;
    $("reader-html").replaceChildren();
    shownDocument = "";
    shownRemote = [];
    renderImagesBar(m);
    return;
  }
  const allowed = imagesAllowed(m);
  const rendered = safeHtml(m, cidImages.messageId === m.id ? cidImages.map : new Map<string, string>());
  // At most MAX_REMOTE_IMAGES are ever downloaded for one message; the rest stay blocked.
  shownRemote = rendered.remote.slice(0, MAX_REMOTE_IMAGES);
  if (rendered.document !== shownDocument || !$("reader-html").firstElementChild) {
    shownDocument = rendered.document;
    mountMessageFrame(rendered.document, m.subject);
  }
  renderImagesBar(m);
  if (allowed) void downloadImages(m.id, shownRemote);
}

function renderImagesBar(m: StoredMessage): void {
  const bar = $("reader-images");
  const n = shownRemote.length;
  if (!n) { bar.classList.add("hidden"); bar.replaceChildren(); return; }
  const trust = trustFor(imagePolicy, m.from_email);
  const domain = emailDomain(m.from_email);
  bar.classList.remove("hidden");
  if (!imagesAllowed(m)) {
    bar.classList.remove("trusted");
    bar.innerHTML = html`<span aria-hidden="true">🖼️</span><span>${t("img.blocked", { n })}</span>
      <button data-img="show">${t("img.show")}</button>
      ${m.from_email ? html`<button data-img="sender">${t("img.trustSender", { email: m.from_email })}</button>` : ""}
      ${domain ? html`<button data-img="domain">${t("img.trustDomain", { domain })}</button>` : ""}`.value;
    return;
  }
  bar.classList.add("trusted");
  const pending = shownRemote.filter((u) => !remoteImages.has(u)).length;
  const failed = shownRemote.filter((u) => remoteImages.get(u) === null).length;
  const why = trust === "always" ? t("img.byAlways") : trust === "sender" ? t("img.bySender") : trust === "domain" ? t("img.byDomain", { domain: imagePolicy.domains.find((d) => domain === d || domain.endsWith(`.${d}`)) ?? domain }) : "";
  bar.innerHTML = html`<span aria-hidden="true">🖼️</span>
    <span>${pending ? t("img.loading", { done: n - pending, n }) : t("img.shown", { ok: n - failed, n })}</span>
    ${failed && !pending ? html`<span>${t("img.failed", { n: failed })}</span>` : ""}
    ${why ? html`<span>${why}</span>` : ""}
    ${trust === "sender" || trust === "domain" ? html`<button data-img="untrust">${t("img.untrust")}</button>` : ""}
    ${!trust && m.from_email ? html`<button data-img="sender">${t("img.trustSender", { email: m.from_email })}</button>` : ""}
    ${!trust && domain ? html`<button data-img="domain">${t("img.trustDomain", { domain })}</button>` : ""}`.value;
}

/** Downloads one image through Rust and remembers it; null when it failed. */
async function fetchRemoteImage(url: string): Promise<string | null> {
  let got: string | null = null;
  try { got = await reader.fetchImage(url); } catch { got = null; }
  // Only a well-formed image data: URL goes into the message.
  if (got !== null && !/^data:image\/[a-z0-9.+-]+;base64,[A-Za-z0-9+/=]*$/i.test(got)) got = null;
  remoteImages.set(url, got);
  // Keep the cache bounded: the oldest images go first.
  // (well above one message's MAX_REMOTE_IMAGES, so a message never evicts its own).
  while (remoteImages.size > 5 * MAX_REMOTE_IMAGES) remoteImages.delete(remoteImages.keys().next().value as string);
  return got;
}

/** Downloads the message's remote images through Rust, a few at a time, then shows them. */
async function downloadImages(messageId: number, urls: string[]): Promise<void> {
  const todo = urls.filter((u) => !remoteImages.has(u) && !imagesInFlight.has(u));
  if (!todo.length) return;
  todo.forEach((u) => imagesInFlight.add(u));
  let next = 0;
  const worker = async () => {
    while (next < todo.length) {
      const url = todo[next++];
      await fetchRemoteImage(url);
      imagesInFlight.delete(url);
      if (state.current?.id === messageId) renderImagesBar(state.current);
    }
  };
  await Promise.all([worker(), worker(), worker(), worker()]);
  if (state.current?.id === messageId) renderReaderBody(state.current);
}

const toDataUrl = (bytes: Uint8Array, type: string) => new Promise<string>((resolve, reject) => {
  const r = new FileReader();
  r.onload = () => resolve(String(r.result));
  r.onerror = () => reject(r.error);
  r.readAsDataURL(new Blob([bytes as BlobPart], { type }));
});

/** Loads the inline images that the HTML refers to by cid: from the stored attachments. */
async function loadInlineImages(m: StoredMessage): Promise<void> {
  if (!/cid:/i.test(m.body_html ?? "") || cidImages.messageId === m.id) return;
  const map = await inlineImages(m, state.readerAttachments);
  if (state.current?.id !== m.id) return;
  cidImages = { messageId: m.id, map };
  renderReaderBody(m);
}

async function inlineImages(m: StoredMessage, attachments: AttachmentList | null): Promise<Map<string, string>> {
  const source = m.body_html ?? "";
  const wanted = new Set([...source.matchAll(/cid:([^"'\s)>]+)/gi)].map((x) => cidOf(`cid:${x[1]}`) ?? ""));
  const map = new Map<string, string>();
  for (const a of attachments?.items ?? []) {
    const type = a.content_type.split(";")[0].trim().toLowerCase();
    if (!a.available || !/^image\/[a-z0-9.+-]+$/.test(type) || a.size > MAX_INLINE_BYTES) continue;
    const name = a.filename.toLowerCase();
    // Messages stored before Content-IDs were kept are matched by file name (image001.png@…).
    const ids = [...wanted].filter((w) => (a.content_id && w === a.content_id.toLowerCase()) || w.split("@")[0] === name);
    if (!ids.length) continue;
    try {
      const url = await toDataUrl(await backend.attachmentBytes(a.id), type);
      ids.forEach((id) => map.set(id, url));
    } catch { /* stays a placeholder */ }
  }
  return map;
}

function mountMessageFrame(doc: string, title: string): void {
  const frame = document.createElement("iframe");
  frame.className = "msg-frame";
  // Without allow-scripts nothing in the message runs; same origin lets StormBox measure the
  // frame; a clicked link may ask to navigate the window, which the app turns into opening the
  // browser (see allow_navigation in src-tauri).
  frame.setAttribute("sandbox", "allow-same-origin allow-top-navigation-by-user-activation");
  frame.setAttribute("referrerpolicy", "no-referrer");
  frame.title = title;
  frame.addEventListener("load", () => { fitMessageFrame(frame); setTimeout(() => fitMessageFrame(frame), 300); });
  frame.srcdoc = doc;
  $("reader-html").replaceChildren(frame);
}

function fitMessageFrame(frame: HTMLIFrameElement): void {
  const d = frame.contentDocument;
  if (!d?.documentElement) return;
  // Scripts are off inside the frame, so nothing there can report its size: it is measured here.
  // Shrink first, or the frame could never get shorter than it was.
  frame.style.height = "0px";
  frame.style.height = `${Math.max(d.documentElement.scrollHeight, d.body?.scrollHeight ?? 0) + 4}px`;
}

// Text reflows when the preview changes width, so the frame is measured again.
let refitTimer: ReturnType<typeof setTimeout> | undefined;
function refitMessageFrame(): void {
  clearTimeout(refitTimer);
  refitTimer = setTimeout(() => {
    const frame = $("reader-html").querySelector("iframe");
    if (frame) fitMessageFrame(frame);
  }, 100);
}
initPanes($("view-mail"), refitMessageFrame);

/** mailto: link clicked in a message (the app stops the navigation and sends it here). */
async function composeMailto(href: string): Promise<void> {
  const [addr, query] = href.replace(/^mailto:/i, "").split("?");
  const params = new URLSearchParams(query ?? "");
  switchTab("mail");
  let to = addr;
  try { to = decodeURIComponent(addr); } catch { /* as written */ }
  await startNew(to, "", params.get("subject") ?? "");
  void updateComposerPreview();
}
if (isTauri() && !alone) void listen<string>("mailto", (e) => void composeMailto(e.payload));

$("reader-format").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-format]");
  if (b) setReaderFormat(b.dataset.format === "text" ? "text" : "html");
});

$("reader-images").addEventListener("click", (e) => {
  const action = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-img]")?.dataset.img;
  const m = state.current;
  if (!action || !m) return;
  if (action === "show") { allowedMessages.add(m.id); renderReaderBody(m); }
  if (action === "sender") setImagePolicy(withSender(imagePolicy, m.from_email, true));
  if (action === "domain") setImagePolicy(withDomain(imagePolicy, emailDomain(m.from_email), true));
  if (action === "untrust") {
    const domain = emailDomain(m.from_email);
    let next = withSender(imagePolicy, m.from_email, false);
    for (const d of next.domains) if (domain === d || domain.endsWith(`.${d}`)) next = withDomain(next, d, false);
    allowedMessages.delete(m.id);
    setImagePolicy(next);
  }
});

/** Keys and certificates that can go straight into the Keys tab. */
const isKeyAttachment = (a: AttachmentInfo) =>
  a.content_type === "application/pgp-keys" || a.content_type === "application/pkix-cert" || /\.(asc|pem|crt|cer|p12|pfx)$/i.test(a.filename);

function findAttachment(id: number): AttachmentInfo | undefined {
  return state.readerAttachments?.items.find((a) => a.id === id);
}

/** Highlights the selected chip in place (rebuilding the bar between two clicks would break double-click). */
function markSelectedChip(): void {
  $("reader-attachments").querySelectorAll<HTMLElement>("[data-att-id]").forEach((chip) => {
    const on = Number(chip.dataset.attId) === state.selectedAttachment;
    chip.classList.toggle("selected", on);
    chip.setAttribute("aria-selected", String(on));
  });
}

function attachmentStatus(text: string): void {
  $("reader-meta").textContent = text;
}

/** Object URL of the open preview, released when the preview closes. */
let previewUrl: string | null = null;

function closeAttachmentPreview(): void {
  if (previewUrl) URL.revokeObjectURL(previewUrl);
  previewUrl = null;
  state.selectedAttachment = null;
  $("viewer-content").replaceChildren();
  markSelectedChip();
  $("attachment-viewer").classList.add("hidden");
  $("reader-main").classList.remove("hidden");
}

/** Single click in the bar: select the attachment and show it in place of the message text. */
async function previewAttachment(id: number): Promise<void> {
  const item = findAttachment(id);
  const messageId = state.selectedId;
  if (!item) return;
  if (state.selectedAttachment === id && !$("attachment-viewer").classList.contains("hidden")) return;
  closeAttachmentPreview();
  state.selectedAttachment = id;
  markSelectedChip();
  const kind = item.available ? previewKind(item.filename, item.content_type) : "none";
  const content = $("viewer-content");
  const note = $("viewer-note");
  $("viewer-title").textContent = `${attachmentIcon(item.filename, item.content_type, item.risky)} ${item.filename} (${formatSize(item.size)})`;
  ($("viewer-open") as HTMLButtonElement).disabled = !item.available;
  ($("viewer-save") as HTMLButtonElement).disabled = !item.available;
  note.classList.add("hidden");
  $("attachment-viewer").classList.remove("hidden");
  $("reader-main").classList.add("hidden");
  const message = (text: string) => content.replaceChildren(Object.assign(document.createElement("p"), { className: "p-3 text-xs text-slate-500", textContent: text }));
  if (kind === "none") { message(item.available ? t("att.noPreview") : t("att.unavailable")); return; }
  if ((kind === "html" || kind === "text") && item.size > MAX_TEXT_PREVIEW_BYTES) { message(t("att.tooBigPreview")); return; }
  message(t("att.loading"));
  let bytes: Uint8Array;
  try {
    bytes = await backend.attachmentBytes(id);
  } catch (e) {
    if (state.selectedAttachment === id) message(errorText(e));
    return;
  }
  if (state.selectedAttachment !== id || state.selectedId !== messageId) return;
  if (kind === "html") {
    const source = decodeText(bytes, item.content_type, true);
    const frame = document.createElement("iframe");
    // Empty sandbox: no scripts, forms, popups or same-origin access; the document is inert.
    frame.setAttribute("sandbox", "");
    frame.setAttribute("referrerpolicy", "no-referrer");
    frame.className = "att-frame";
    frame.title = item.filename;
    frame.srcdoc = htmlPreviewDocument(source);
    content.replaceChildren(frame);
    const blocked = blockedRemoteCount(source);
    note.textContent = blocked ? t("att.blocked", { n: blocked }) : t("att.scriptsOff");
    note.classList.remove("hidden");
  } else if (kind === "text") {
    content.replaceChildren(Object.assign(document.createElement("pre"), { className: "att-text", textContent: decodeText(bytes, item.content_type) }));
  } else {
    previewUrl = URL.createObjectURL(new Blob([bytes as BlobPart], { type: blobType(kind, item.filename, item.content_type) }));
    if (kind === "image") {
      content.replaceChildren(Object.assign(document.createElement("img"), { className: "att-image", src: previewUrl, alt: item.filename }));
    } else {
      const frame = Object.assign(document.createElement("iframe"), { className: "att-frame", src: previewUrl, title: item.filename });
      content.replaceChildren(frame);
    }
  }
}

/** Double click (The Bat!): open in the default app, with a warning for files that can run code. */
async function openAttachment(id: number): Promise<void> {
  const item = findAttachment(id);
  if (!item?.available) return;
  if (item.risky && !await confirmed(t("att.riskyConfirm", { name: item.filename }))) return;
  try {
    await backend.openAttachment(id, item.risky);
    attachmentStatus(t("att.opened", { name: item.filename }));
  } catch (e) {
    attachmentStatus(errorText(e));
  }
}

async function saveAttachment(id: number): Promise<void> {
  try {
    if (await backend.saveAttachment(id)) attachmentStatus(t("att.saved"));
  } catch (e) {
    attachmentStatus(errorText(e));
  }
}

async function saveAllAttachments(): Promise<void> {
  if (state.selectedId === null) return;
  try {
    const n = await backend.saveAllAttachments(state.selectedId);
    if (n) attachmentStatus(t("att.savedAll", { n }));
  } catch (e) {
    attachmentStatus(errorText(e));
  }
}

async function deleteAttachment(id: number): Promise<void> {
  const item = findAttachment(id);
  const messageId = state.selectedId;
  if (!item?.available || messageId === null) return;
  if (!await confirmed(t("att.deleteConfirm", { name: item.filename }))) return;
  try {
    await backend.deleteAttachment(id);
    const list = await backend.listAttachments(messageId);
    if (state.selectedId !== messageId) return;
    if (list) state.readerAttachments = list;
    if (state.selectedAttachment === id) closeAttachmentPreview();
  } catch (e) {
    attachmentStatus(errorText(e));
  }
  renderReader();
}

/** Right-click menu (same look as the menu bar). */
function showContextMenu(x: number, y: number, items: MenuItem[]): HTMLElement {
  document.querySelector(".context-pop")?.remove();
  const pop = document.createElement("div");
  pop.setAttribute("role", "menu");
  pop.className = "menu-pop context-pop";
  for (const it of items) {
    if (it.sep) { pop.appendChild(Object.assign(document.createElement("hr"), { className: "menu-sep" })); continue; }
    const b = document.createElement("button");
    b.setAttribute("role", "menuitem");
    b.className = "menu-entry";
    b.disabled = !!it.disabled || !it.run;
    b.append(Object.assign(document.createElement("span"), { textContent: it.label }), Object.assign(document.createElement("span"), { className: "menu-hint", textContent: it.hint ?? "" }));
    b.addEventListener("click", () => { pop.remove(); it.run?.(); });
    pop.appendChild(b);
  }
  document.body.appendChild(pop);
  const r = pop.getBoundingClientRect();
  pop.style.left = `${Math.min(x, window.innerWidth - r.width - 4)}px`;
  pop.style.top = `${Math.min(y, window.innerHeight - r.height - 4)}px`;
  const close = (e: Event) => {
    if (e instanceof KeyboardEvent && e.key !== "Escape") return;
    if (e.type === "mousedown" && pop.contains(e.target as Node)) return;
    pop.remove();
    document.removeEventListener("mousedown", close, true);
    document.removeEventListener("keydown", close, true);
  };
  document.addEventListener("mousedown", close, true);
  document.addEventListener("keydown", close, true);
  pop.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  return pop;
}

function clearSelection(): void {
  state.selectedId = null;
  state.current = null;
  state.readerAttachments = null;
  state.selection.clear();
  closeAttachmentPreview();
  renderReader();
}

/** Selected messages in the order of the list. */
const selectedRows = (): MessageRow[] => state.rows.filter((r) => state.selection.has(r.id));
const selectedIds = (): number[] => selectedRows().map((r) => r.id);

/** Selects exactly `ids`. One message is opened; several are not, so none of them gets marked read. */
async function selectMany(ids: number[], focus: number, anchor = state.anchorId): Promise<void> {
  if (ids.length === 1) {
    if (state.selectedId !== ids[0]) await selectMessage(ids[0]);
  } else {
    clearSelection();
    state.selection = new Set(ids);
    renderReader();
    renderTable();
  }
  state.anchorId = anchor;
  state.focusId = focus;
  $("msg-rows").querySelector(`[data-id="${focus}"]`)?.scrollIntoView({ block: "nearest" });
}

/** Click on a message: ⌘ adds or removes it, ⇧ selects everything from the last one clicked. */
async function clickMessage(id: number, e: MouseEvent): Promise<void> {
  if (e.shiftKey) {
    await selectMany(range(visibleRows().map((r) => r.id), state.anchorId, id), id);
  } else if (e.metaKey || e.ctrlKey) {
    const ids = new Set(state.selection);
    if (!ids.delete(id)) ids.add(id);
    await selectMany([...ids], id, id);
  } else await selectMessage(id);
}

async function selectMessage(id: number): Promise<void> {
  // A reply in a closed thread (next unread, after deleting) comes into view.
  const hidden = threadView && !visibleRows().some((r) => r.id === id) ? state.rows.find((r) => r.id === id) : undefined;
  if (hidden) openThreads.add(hidden.gm_thrid);
  state.selectedId = id;
  state.selection = new Set([id]);
  state.anchorId = id;
  state.focusId = id;
  state.current = null;
  state.readerAttachments = null;
  state.readerAttachmentError = "";
  closeAttachmentPreview();
  renderReader();
  renderTable();
  const selected = await backend.getMessage(id);
  if (state.selectedId !== id) return;
  state.current = selected;
  if (state.current && !state.current.seen) {
    await backend.setMessagesSeen([id], true);
    void sortingEvent("read", [id]);
    if (state.selectedId !== id) return;
    state.current.seen = true;
    const row = state.rows.find((r) => r.id === id);
    if (row) row.seen = true;
  }
  renderTable();
  renderReader();
  if (state.current) void showMessageSecurity(id);
  if (state.current?.has_attachments) {
    try {
      const list = await backend.listAttachments(id);
      if (state.selectedId !== id) return;
      if (!list) throw new Error(t("att.unavailable"));
      state.readerAttachments = list;
    } catch (e) {
      if (state.selectedId !== id) return;
      state.readerAttachmentError = String(e instanceof Error ? e.message : e);
    }
    renderReader();
    if (state.current) void loadInlineImages(state.current);
  }
  $("msg-rows").querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: "nearest" });
  void renderFolders();
}

let deletingMessage = false;
/**
 * Deletes the selected messages after confirmation: only the local copies, or (`onServer`, an
 * explicit choice) also on the server, where they go to Trash.
 */
const removeSelected = (onServer = false): Promise<void> => removeMessages(selectedRows(), onServer);

/** After messages left the list: redraws it and opens the next one, if one of them was selected. */
async function moveOn(gone: number[], ids: number[]): Promise<void> {
  const left = new Set(gone);
  const wasSelected = gone.some((id) => state.selection.has(id));
  const next = afterRemoval(ids, left);
  if (wasSelected) clearSelection();
  await Promise.all([renderFolders(), refreshList()]);
  if (wasSelected && next !== null && !state.selection.size && state.rows.some((r) => r.id === next)) await selectMessage(next);
}

/** Takes messages out of the local Trash, back to their folders. */
async function restoreMessages(ids: number[]): Promise<void> {
  const shown = visibleRows().map((r) => r.id);
  try {
    for (const id of ids) await backend.restoreFromTrash(id);
    $("delete-message-status").textContent = t("msg.restored");
    await moveOn(ids, shown);
  } catch (e) {
    $("delete-message-status").textContent = t("msg.restoreFailed", { e: errorText(e) });
  }
}

/** Deletes for good the local copies of everything shown in Trash, after confirmation. */
async function emptyTrash(): Promise<void> {
  if (!await confirmed(t("msg.confirmEmptyTrash"))) return;
  try {
    // It waits for a mail check that is running, so say that something is happening.
    listStatus(t("msg.deleting"));
    const n = await backend.emptyTrash();
    $("delete-message-status").textContent = t("msg.trashEmptied", { n: String(n) });
    if (state.activeLabel === TRASH) clearSelection();
    await Promise.all([renderFolders(), refreshList()]);
  } catch (e) {
    $("delete-message-status").textContent = t("msg.deleteFailed", { e: errorText(e) });
  }
}

/** Deletes messages: to the local Trash, for good from Trash, or on the server. */
async function removeMessages(rows: MessageRow[], onServer = false): Promise<void> {
  if (deletingMessage || !rows.length) return;
  deletingMessage = true;
  renderTable();
  const ids = rows.map((r) => r.id);
  const shown = visibleRows().map((r) => r.id);
  // "Delete locally" moves to the local Trash (no question: it can be restored); in Trash it
  // deletes the local copies for good, after confirmation.
  const forever = !onServer && rows.some(inTrash);
  const question = () => (ids.length > 1
    ? t(onServer ? "msg.confirmDeleteServerN" : "msg.confirmDeleteForeverN", { n: ids.length })
    : t(onServer ? "msg.confirmDeleteServer" : "msg.confirmDeleteForever", { subject: rows[0].subject || t("comp.noSubject") }));
  let done = t(onServer ? "msg.deleted" : forever ? "msg.deletedForever" : "msg.trashed");
  try {
    const removed = await deleteLocalMessage(
      ids,
      () => (!onServer && !forever) || confirmed(question()),
      async (ids) => {
        $("delete-message-status").textContent = t(onServer ? "msg.deletingServer" : "msg.deleting");
        if (!onServer) {
          for (const id of ids) await (forever ? backend.deleteLocalMessage(id) : backend.trashLocalMessage(id));
          return;
        }
        const r = await backend.deleteMessagesOnServer(ids);
        done = !r.done ? t("msg.deleteServerQueued", { e: r.error }) : t(r.to_trash ? "msg.deletedServerTrash" : "msg.deletedServerGone");
      },
    );
    if (!removed) return;
    $("delete-message-status").textContent = done;
    try {
      await moveOn(ids, shown);
    } catch (e) {
      $("delete-message-status").textContent = t("msg.refreshFailed", { e: errorText(e) });
    }
  } catch (e) {
    $("delete-message-status").textContent = t(onServer ? "msg.deleteServerFailed" : "msg.deleteFailed", { e: errorText(e) });
    // Some of several may be gone already.
    if (ids.length > 1) await Promise.all([renderFolders(), refreshList()]).catch(() => undefined);
  } finally {
    deletingMessage = false;
    renderTable();
  }
}

// ---------- actions on the selection ----------

/** Runs a change of the selected messages and shows it in the list, the tree and the preview. */
async function changeSelected(change: (ids: number[]) => Promise<void>): Promise<void> {
  const ids = selectedIds();
  if (!ids.length) return;
  try {
    await change(ids);
    const open = state.selectedId;
    const [, , current] = await Promise.all([renderFolders(), refreshList(), open === null ? null : backend.getMessage(open)]);
    if (current && state.selectedId === open) state.current = current;
    renderTable();
  } catch (e) { listStatus(errorText(e)); }
}

const markSelected = (seen: boolean) => changeSelected(async (ids) => {
  await backend.setMessagesSeen(ids, seen);
  if (seen) void sortingEvent("read", ids);
});
/** Star and park: when the selected messages differ, all of them get the mark. */
const starSelected = () => { const on = !selectedRows().every((r) => r.starred); return changeSelected((ids) => backend.setMessagesStarred(ids, on)); };
const parkSelected = () => { const on = !selectedRows().every((r) => r.parked); return changeSelected((ids) => backend.setMessagesParked(ids, on)); };

async function goToUnread(step: 1 | -1): Promise<void> {
  const id = nextUnread(state.rows, state.focusId, step);
  if (id === null) listStatus(t("sel.noUnread"));
  else await selectMessage(id);
}

/** Arrows, Home and End; with Shift they extend the selection. */
async function moveFocus(command: "up" | "down" | "first" | "last", extend: boolean): Promise<void> {
  const ids = visibleRows().map((r) => r.id);
  if (!ids.length) return;
  const at = state.focusId === null ? -1 : ids.indexOf(state.focusId);
  const next = command === "first" ? 0 : command === "last" ? ids.length - 1
    : command === "down" ? Math.min(at + 1, ids.length - 1) : Math.max(at < 0 ? 0 : at - 1, 0);
  if (extend && at >= 0) await selectMany(range(ids, state.anchorId, ids[next]), ids[next]);
  else await selectMessage(ids[next]);
}

/** Entries shared by the Message menu and the right-click menu. */
const selectionItems = (): MenuItem[] => {
  const rows = selectedRows();
  const none = !rows.length;
  return [
    { label: t("m.markRead"), hint: hintFor("markRead"), disabled: none || rows.every((r) => r.seen), run: () => void markSelected(true) },
    { label: t("m.markUnread"), hint: hintFor("markUnread"), disabled: none || rows.every((r) => !r.seen), run: () => void markSelected(false) },
    { label: t(!none && rows.every((r) => r.starred) ? "m.unstar" : "m.star"), hint: hintFor("star"), disabled: none, run: () => void starSelected() },
    { label: t(!none && rows.every((r) => r.parked) ? "m.unpark" : "m.park"), hint: hintFor("park"), disabled: none, run: () => void parkSelected() },
    { sep: true, label: "" },
    ...(rows.some((r) => r.trashed) ? [{ label: t("msg.restore"), run: () => void restoreMessages(rows.filter((r) => r.trashed).map((r) => r.id)) }] : []),
    { icon: "trash", iconClass: "trash-icon", label: t(rows.some(inTrash) ? "msg.deleteForever" : "msg.delete"), hint: hintFor("delete"), disabled: none || deletingMessage, run: () => void removeSelected() },
    { label: t("msg.deleteServer"), disabled: none || deletingMessage, run: () => void removeSelected(true) },
  ];
};

async function selectLabel(label: string): Promise<void> {
  state.activeLabel = label;
  clearSelection();
  state.anchorId = null;
  state.focusId = null;
  await Promise.all([renderFolders(), restartList()]);
}

function switchTab(tab: Tab): void {
  state.activeTab = tab;
  (["mail", "contacts", "keys", "rules", "accounts", "security"] as Tab[]).forEach((id) => $(`view-${id}`).classList.toggle("hidden", id !== tab));
  document.querySelectorAll<HTMLElement>(".tab-btn").forEach((btn) => {
    btn.className = btn.dataset.tab === tab
      ? "tab-btn px-3 py-1 rounded-md bg-slate-300 text-slate-900"
      : "tab-btn px-3 py-1 rounded-md text-slate-600 hover:text-slate-900";
  });
  if (tab === "contacts") void renderContacts();
  if (tab === "keys") void renderKeys();
  if (tab === "security") renderSecurity();
  if (tab === "accounts") void renderAccounts();
  if (tab === "rules") {
    $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
    renderFilterList();
    // A failed write stays visible; an old success gives way to the general hint.
    if (saveState !== "failed") showSaveState($("rules-save-state"), "auto");
  }
}

/** Options > Security: encryption on disk and trusted image senders. */
function renderSecurity(): void {
  input("img-always").checked = imagePolicy.always;
  const entries = [...imagePolicy.senders.map((v) => ["sender", v] as const), ...imagePolicy.domains.map((v) => ["domain", v] as const)];
  $("img-trusted").innerHTML = entries.length
    ? entries.map(([kind, v]) => html`<li class="flex items-center gap-2"><span class="mono">${kind === "domain" ? `@${v}` : v}</span>
        <button class="underline text-sky-500" data-untrust-kind="${kind}" data-untrust="${v}">${t("sec.remove")}</button></li>`.value).join("")
    : html`<li class="text-slate-500">${t("sec.imgNone")}</li>`.value;
  void dbEncryption.status().then((st) => {
    const btn = $<HTMLButtonElement>("enc-toggle");
    if (!st) {
      $("enc-state").textContent = t("enc.onlyApp");
      btn.classList.add("hidden");
      return;
    }
    btn.classList.remove("hidden");
    btn.disabled = false;
    btn.dataset.on = String(st.encrypted);
    btn.textContent = st.encrypted ? t("sec.encDisable") : t("sec.encEnable");
    $("enc-state").textContent = `${st.encrypted ? t("sec.encOn") : t("sec.encOff")}${st.keychain ? "" : ` ${t("sec.encKeyFile")}`}`;
  }).catch((e) => { $("enc-state").textContent = errorText(e); });
  void renderLock();
}

/** Options > Security: the application password. */
async function renderLock(): Promise<void> {
  $("lock-section").classList.toggle("hidden", !appLock.available());
  if (!appLock.available()) return;
  try {
    const { has_password: on } = await appLock.status();
    $("lock-state").textContent = t(on ? "al.isOn" : "al.isOff");
    $("lock-set").textContent = t(on ? "al.change" : "al.set");
    $("lock-set").dataset.on = String(on);
    for (const id of ["lock-remove", "lock-now", "lock-after-row"]) $(id).classList.toggle("hidden", !on);
    $("lock-after").innerHTML = LOCK_AFTER.map((n) => html`<option value="${n}">${n ? t("al.minutes", { n }) : t("al.never")}</option>`.value).join("");
    $<HTMLSelectElement>("lock-after").value = String(lockAfter());
  } catch (e) { $("lock-state").textContent = errorText(e); }
}

async function changeAppPassword(): Promise<void> {
  const on = $("lock-set").dataset.on === "true";
  await formDialog({
    title: t("al.title"), note: t("al.setNote"), submit: t("al.save"),
    fields: [
      ...(on ? [{ id: "current", label: t("al.current"), type: "password" as const }] : []),
      { id: "password", label: t("al.new"), type: "password" },
      { id: "repeat", label: t("al.repeat"), type: "password" },
    ],
    check: async (v) => {
      if (v.password !== v.repeat) return t("al.differs");
      await appLock.set(String(v.current ?? ""), String(v.password));
      return null;
    },
  });
  renderSecurity();
}

/** Closes the database and shows the password screen. */
async function lockApp(): Promise<void> {
  if (!(await releaseComposer())) return;
  try {
    await appLock.lock();
    location.reload();
  } catch (e) { mailStatus(errorText(e), true); }
}

const idleClock = new IdleClock();
for (const type of ["keydown", "pointerdown", "pointermove", "wheel"]) window.addEventListener(type, () => idleClock.touch(), { capture: true, passive: true });
async function lockWhenIdle(): Promise<void> {
  if (!idleClock.expired(lockAfter()) || !appLock.available()) return;
  // An unsaved encrypted message would be lost: it is never written to disk.
  if (composerOpen() && session.dirty && confidential()) return;
  if ((await composerWindows.count()) > 0 || !(await appLock.status()).has_password) return;
  await lockApp();
}

$("lock-set").addEventListener("click", () => void changeAppPassword());
$("lock-now").addEventListener("click", () => void lockApp());
$("lock-after").addEventListener("change", () => setLockAfter(Number($<HTMLSelectElement>("lock-after").value)));
$("lock-remove").addEventListener("click", async () => {
  await formDialog({
    title: t("al.remove"), submit: t("al.remove"), fields: [{ id: "password", label: t("al.current"), type: "password" }],
    check: async (v) => { await appLock.remove(String(v.password)); return null; },
  });
  renderSecurity();
});

async function showDispatcher(): Promise<void> {
  const email = await activeImapEmail();
  const account = (await mailAccounts.list()).find((a) => a.email === email);
  if (account?.incoming !== "pop3") { mailStatus(t("pd.onlyPop3"), true); return; }
  openDispatcher(account.email, dispatcher, async (r) => {
    await Promise.all([renderFolders(), refreshList()]);
    if (r.downloaded) await sortingEvent("incoming");
  });
}

const showNotes = (): Promise<void> => openNotes(notes, (title, body) => void mailNote(title, body)).catch((e) => mailStatus(errorText(e), true));

/** The shortcut and the toolbar button; without a password there is nothing to lock with. */
async function lockIfPossible(): Promise<void> {
  if (appLock.available() && (await appLock.status()).has_password) return lockApp();
  switchTab("security");
}

async function mailNote(title: string, body: string): Promise<void> {
  await startNew("", "", title);
  insertText(body, 0, null);
  draftEdited();
}

input("img-always").addEventListener("change", () => setImagePolicy({ ...imagePolicy, always: input("img-always").checked }));
$("img-trusted").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-untrust]");
  if (!b) return;
  const v = b.dataset.untrust ?? "";
  setImagePolicy(b.dataset.untrustKind === "domain" ? withDomain(imagePolicy, v, false) : withSender(imagePolicy, v, false));
});
$("enc-toggle").addEventListener("click", async () => {
  const btn = $<HTMLButtonElement>("enc-toggle");
  const on = btn.dataset.on !== "true";
  if (!await confirmed(t(on ? "sec.encConfirmOn" : "sec.encConfirmOff"))) return;
  btn.disabled = true;
  $("enc-state").textContent = t("sec.encWorking");
  try {
    await dbEncryption.set(on);
    renderSecurity();
  } catch (e) {
    $("enc-state").textContent = t("sec.encFailed", { e: errorText(e) });
    btn.disabled = false;
  }
});

/** Points the sidebar identity and the composer's From at the account now shown. */
async function followAccount(id: number): Promise<void> {
  const identity = await identityOf(id);
  if (!identity) return;
  input("sidebar-alias").value = identity;
  input("comp-from").value = identity;
  await updateComposerPreview();
}

/** An answer goes out from the account the message came to, also when another one is shown. */
async function answerFrom(m: StoredMessage): Promise<void> {
  if (m.account_id === await backend.activeAccount()) return;
  const identity = await identityOf(m.account_id);
  if (identity) input("comp-from").value = identity;
}

async function identityOf(id: number): Promise<string | undefined> {
  const selected = (await backend.listAccounts()).find((a) => a.id === id);
  if (!selected) return undefined;
  const connected = await gmail.status();
  const own = aliasId(selected.email);
  return connected.connected && selected.email.toLowerCase() === connected.email.toLowerCase()
    ? "__gmail_account"
    : config.aliases[own] ? own
    : Object.entries(config.aliases).find(([, a]) => a.email.toLowerCase() === selected.email.toLowerCase())?.[0];
}

// ---------- deleting an account (Account > Delete account in The Bat!) ----------


async function deleteAccount(id: number): Promise<void> {
  const account = (await backend.listAccounts()).find((a) => a.id === id);
  if (!account) return;
  const st = await gmail.status();
  const isGmail = !!st.email && st.email.toLowerCase() === account.email.toLowerCase();
  const isImap = (await mailAccounts.list()).some((a) => a.email.toLowerCase() === account.email.toLowerCase());
  const extra = account.email === DEMO_EMAIL ? t("acc.deleteDemo") : isGmail ? t("acc.deleteGmail") : isImap ? t("acc.deleteImap") : "";
  if (!await confirmed(t("acc.deleteConfirm", { email: account.email, extra }))) return;
  try {
    const active = await backend.deleteAccount(id);
    await dropIdentitiesWithoutAccount(account.email);
    setAccountLogo(account.email, "");
    await followAccount(active);
    await selectLabel("INBOX");
    if (state.activeTab === "accounts") await renderAccounts();
    $("import-status").textContent = t("acc.deleted", { email: account.email });
  } catch (e) {
    alert(t("acc.deleteFailed", { e: String(e instanceof Error ? e.message : e) }));
  }
}

// ---------- wiring ----------

document.querySelectorAll<HTMLElement>(".tab-btn").forEach((btn) => btn.addEventListener("click", () => switchTab(btn.dataset.tab as Tab)));

$("folder-tree").addEventListener("click", (e) => {
  const account = (e.target as HTMLElement).closest<HTMLElement>("[data-account]")?.dataset.account;
  if (account) {
    void (async () => {
      await backend.setActiveAccount(Number(account));
      // Mail fetched for this account while another one was shown has not been filtered yet.
      void sortingEvent("incoming");
      await followAccount(Number(account));
      await selectLabel("INBOX");
    })();
    return;
  }
  const label = (e.target as HTMLElement).closest<HTMLElement>("[data-label]")?.dataset.label;
  if (label) void selectLabel(label);
});
$("folder-tree").addEventListener("contextmenu", (e) => {
  const label = (e.target as HTMLElement).closest<HTMLElement>("[data-label]")?.dataset.label;
  if (!label) return;
  e.preventDefault();
  if (label !== TRASH) { showContextMenu(e.clientX, e.clientY, folderItems(label)); return; }
  showContextMenu(e.clientX, e.clientY, [{ icon: "trash", iconClass: "trash-icon", label: t("msg.emptyTrash"), run: () => void emptyTrash() }]);
});

// ---------- moving messages and managing folders ----------

const listStatus = (text: string) => { $("delete-message-status").textContent = text; };

/** Folders a message can be moved to from the one shown now. Those of the account shown, so messages of other accounts have nowhere to go. */
const moveTargets = (): string[] => (selectedRows().some((r) => r.account_id !== activeAccountId) ? [] : folderList).filter((l) => l !== state.activeLabel && !VIRTUAL.has(l) && !["SENT", "DRAFT", TRASH].includes(l));

async function moveTo(ids: number[], to: string): Promise<void> {
  const wasSelected = ids.some((id) => state.selection.has(id));
  const shown = visibleRows().map((r) => r.id);
  try {
    const n = await backend.moveMessages(ids, finderOf(state.activeLabel) ? "ALL" : state.activeLabel, to);
    listStatus(n ? t("fo.moved", { folder: labelName(to), n }) : "");
  } catch (e) {
    listStatus(t("fo.failed", { e: errorText(e) }));
  }
  await Promise.all([renderFolders(), refreshList()]);
  // In a virtual folder a moved message stays in view, and so does the selection.
  const next = afterRemoval(shown, new Set(ids));
  if (wasSelected && !state.selection.size && next !== null && state.rows.some((r) => r.id === next)) await selectMessage(next);
}

const moveItems = (ids: number[]): MenuItem[] => moveTargets().map((l) => ({ label: labelName(l), run: () => void moveTo(ids, l) }));
const spamItem = (ids: number[]): MenuItem => state.activeLabel === "SPAM"
  ? { label: t("m.notSpam"), disabled: !ids.length, run: () => void moveTo(ids, "INBOX") }
  : { label: t("m.spam"), disabled: !ids.length || state.activeLabel === TRASH, run: () => void moveTo(ids, "SPAM") };

/** Only the user's own folders can be renamed or deleted. */
const ownFolder = (l: string) => !SYSTEM_LABELS.has(l);

async function askFolderName(title: string, submit: string, value = ""): Promise<string | null> {
  const v = await formDialog({
    title, note: t("fo.nameNote"), submit,
    fields: [{ id: "name", label: t("fo.name"), type: "text", value }],
    check: (v) => (String(v.name).trim() ? null : t("fo.empty")),
  });
  return v ? String(v.name).trim() : null;
}

/** Runs a folder operation and shows what happened, or why it did not. */
async function folderAction(run: () => Promise<string>): Promise<void> {
  try { listStatus(await run()); } catch (e) { listStatus(t("fo.failed", { e: errorText(e) })); }
  await Promise.all([renderFolders(), refreshList()]);
}

async function newFolder(): Promise<void> {
  const name = await askFolderName(t("m.folderNew"), t("fo.create"));
  if (name) await folderAction(async () => { await backend.createFolder(name); return t("fo.created", { folder: name }); });
}

async function renameFolder(label: string): Promise<void> {
  const name = await askFolderName(t("m.folderRename"), t("fo.rename"), label);
  if (!name || name === label) return;
  await folderAction(async () => {
    const delimiter = await backend.renameFolder(label, name);
    const renamed = (l: string) => renamedLabel(l, label, name, delimiter);
    renameInConfig(config, renamed);
    saveConfig();
    filterEditor.render();
    $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
    for (const [l, color] of Object.entries(folderColors)) {
      if (renamed(l) !== l) { setFolderColor(l, null); setFolderColor(renamed(l), color); }
    }
    state.activeLabel = renamed(state.activeLabel);
    return t("fo.renamed", { folder: name });
  });
}

async function deleteFolder(label: string): Promise<void> {
  const mode = await backend.folderMode();
  const ask = mode === "gmail" ? "fo.deleteGmail" : mode === "imap" ? "fo.deleteImap" : "fo.deleteLocal";
  if (!await confirmed(t(ask, { folder: label }))) return;
  await folderAction(async () => {
    await backend.deleteFolder(label);
    if (state.activeLabel === label) state.activeLabel = "INBOX";
    return t("fo.deleted", { folder: label });
  });
}

const folderItems = (label: string): MenuItem[] => finderOf(label) ? finderItems(label) : [
  { label: t("m.folderNew"), run: () => void newFolder() },
  { label: t("m.folderRename"), disabled: !ownFolder(label), run: () => void renameFolder(label) },
  { label: t("m.folderDelete"), disabled: !ownFolder(label), run: () => void deleteFolder(label) },
  { label: t("m.folderRead"), run: () => void folderAction(async () => t("fo.read", { n: await backend.markFolderRead(label) })) },
];

$("msg-rows").addEventListener("contextmenu", (e) => {
  const id = Number((e.target as HTMLElement).closest<HTMLElement>("[data-id]")?.dataset.id);
  if (!id) return;
  e.preventDefault();
  const { clientX: x, clientY: y } = e;
  // Right-click inside the selection acts on all of it, elsewhere on the message under the pointer.
  if (!state.selection.has(id)) void selectMessage(id);
  const ids = selectedIds();
  const targets = moveItems(ids);
  showContextMenu(x, y, [
    { label: t("dr.editAsNew"), disabled: ids.length > 1, run: () => void backend.getMessage(id).then((m) => (m ? editAsNew(m) : undefined)) },
    { label: `${t("m.moveTo")}…`, disabled: !targets.length || state.activeLabel === TRASH, run: () => showContextMenu(x, y, targets) },
    spamItem(ids),
    { label: t("rm.menu"), disabled: ids.length !== 1, run: () => void askReminder(ids[0]) },
    { label: t("fd.withSender"), disabled: ids.length !== 1, run: () => void showPartyOf(ids[0]) },
    { sep: true, label: "" },
    ...selectionItems(),
  ]);
});

/** A draft started elsewhere (e.g. in Gmail) opens for editing, like a local one. */
$("msg-rows").addEventListener("dblclick", (e) => {
  const id = Number((e.target as HTMLElement).closest<HTMLElement>("[data-id]")?.dataset.id);
  if (id && state.activeLabel === DRAFTS && !(e.target as HTMLElement).closest("button")) void backend.getMessage(id).then((m) => (m ? editAsNew(m) : undefined));
});

/** Dragging a message onto a folder moves it there. */
const DRAG_TYPE = "application/x-batmail-messages";
$("msg-rows").addEventListener("dragstart", (e) => {
  const id = (e.target as HTMLElement).closest<HTMLElement>("[data-id]")?.dataset.id;
  if (!id || !e.dataTransfer) return;
  e.dataTransfer.setData(DRAG_TYPE, JSON.stringify(state.selection.has(Number(id)) ? selectedIds() : [Number(id)]));
  e.dataTransfer.effectAllowed = "move";
});
const dropFolder = (e: DragEvent): HTMLElement | null => {
  const button = (e.target as HTMLElement).closest<HTMLElement>("[data-label]");
  return button && e.dataTransfer?.types.includes(DRAG_TYPE) && state.activeLabel !== TRASH && moveTargets().includes(button.dataset.label ?? "") ? button : null;
};
const clearDrop = () => document.querySelectorAll(".folder-drop").forEach((x) => x.classList.remove("folder-drop"));
$("folder-tree").addEventListener("dragover", (e) => {
  clearDrop();
  const folder = dropFolder(e);
  if (!folder) return;
  e.preventDefault();
  folder.classList.add("folder-drop");
});
$("folder-tree").addEventListener("dragleave", clearDrop);
document.addEventListener("dragend", clearDrop);
$("folder-tree").addEventListener("drop", (e) => {
  clearDrop();
  const folder = dropFolder(e);
  if (!folder) return;
  e.preventDefault();
  void moveTo(JSON.parse(e.dataTransfer!.getData(DRAG_TYPE)) as number[], folder.dataset.label!);
});
// A file dropped on the window must not replace the application with that file.
for (const type of ["dragover", "drop"] as const) window.addEventListener(type, (e) => { if (e.dataTransfer?.types.includes("Files")) e.preventDefault(); });

$("msg-rows").addEventListener("click", (e) => {
  void (async () => {
    const target = e.target as HTMLElement;
    const removed = target.closest<HTMLElement>("[data-delete-draft]");
    if (removed) { await deleteDraft(Number(removed.dataset.deleteDraft)); return; }
    const queued = target.closest<HTMLElement>("[data-delete-queued]");
    if (queued) { await deleteQueued(Number(queued.dataset.deleteQueued)); return; }
    const edit = target.closest<HTMLElement>("[data-edit-queued]");
    if (edit) { await editQueued(Number(edit.dataset.editQueued)); return; }
    const retry = target.closest<HTMLButtonElement>("[data-retry]");
    if (retry) { await retryQueued(Number(retry.dataset.retry), retry); return; }
    const draft = target.closest<HTMLElement>("[data-draft]");
    if (draft) { await openDraft(Number(draft.dataset.draft)); return; }
    const thread = target.closest<HTMLElement>("[data-thread]");
    if (thread) { toggleThread(Number(thread.dataset.thread), thread.getAttribute("aria-expanded") !== "true"); return; }
    const star = target.closest<HTMLElement>("[data-star]");
    if (star) {
      const id = Number(star.dataset.star);
      await backend.setMessagesStarred([id], star.dataset.starred !== "true");
      await Promise.all([renderFolders(), refreshList()]);
      return;
    }
    const trash = target.closest<HTMLElement>("[data-trash]");
    if (trash) {
      const row = state.rows.find((r) => r.id === Number(trash.dataset.trash));
      if (row) await removeMessages([row]);
      return;
    }
    const restore = target.closest<HTMLElement>("[data-restore]");
    if (restore) {
      await restoreMessages([Number(restore.dataset.restore)]);
      return;
    }
    const park = target.closest<HTMLElement>("[data-park]");
    if (park) {
      await backend.setMessagesParked([Number(park.dataset.park)], park.dataset.parked !== "true");
      await refreshList();
      return;
    }
    const id = target.closest<HTMLElement>("[data-id]")?.dataset.id;
    if (id) await clickMessage(Number(id), e);
  })();
});

$<HTMLSelectElement>("sort-select").addEventListener("change", (e) => {
  const [key, dir] = (e.target as HTMLSelectElement).value.split(":");
  state.sort = { key: key as SortKey, dir: dir as "asc" | "desc" };
  void restartList();
});
document.querySelectorAll<HTMLElement>(".ftab").forEach((t) => t.addEventListener("click", () => {
  state.filter = t.dataset.filter as typeof state.filter;
  void restartList();
}));

/** Sends again what is waiting in the outbox (⇧F2 in The Bat!). Refused or uncertain messages are left for the user to decide. */
async function sendQueued(): Promise<void> {
  const waiting = (await backend.outbox()).filter((r) => r.status === "pending" && !r.send_at);
  if (!waiting.length) { mailStatus(t("q.none")); return; }
  let sent = 0;
  const errors: string[] = [];
  for (const row of waiting) {
    try {
      const r = await gmail.retry(row.id);
      if (r.status === "sent") sent++;
      else errors.push(r.error || r.status);
    } catch (e) { errors.push(errorText(e)); }
  }
  mailStatus([sent ? t("q.sent", { n: sent }) : "", errors.length ? t("q.failed", { e: [...new Set(errors)].join("; ") }) : ""].filter(Boolean).join(" "), errors.length > 0);
  await outboxChanged();
}

/** Options > Advanced: signatures, rules, templates and filters as JSON. */
function openAdvanced(): void {
  switchTab("rules");
  $<HTMLDetailsElement>("rules-advanced").open = true;
  $("rules-advanced").scrollIntoView();
  const editor = $<HTMLTextAreaElement>("rules-editor");
  editor.focus();
  editor.setSelectionRange(0, 0);
  editor.scrollTop = 0;
}

// ---------- message source (F9) ----------

let sourceSeq = 0;
async function showSource(m: StoredMessage): Promise<void> {
  const seq = ++sourceSeq;
  const copy = $<HTMLButtonElement>("src-copy");
  copy.disabled = true;
  $("src-title").textContent = `${t("src.title")}: ${m.subject}`;
  $("src-status").textContent = t("src.loading");
  $("src-text").textContent = "";
  $("src-dialog").classList.remove("hidden");
  $("src-close").focus();
  try {
    const s = await backend.messageSource(m.id);
    if (seq !== sourceSeq) return;
    $("src-text").textContent = s.text;
    $("src-status").textContent = [
      t(s.original ? "src.original" : "src.rebuilt", { size: formatSize(s.size) }) + (s.reason ? ` ${s.reason}` : ""),
      s.truncated ? t("src.truncated") : "",
    ].filter(Boolean).join("\n");
    copy.disabled = false;
    $("src-text").focus();
  } catch (e) {
    if (seq === sourceSeq) $("src-status").textContent = errorText(e);
  }
}

function closeSource(): void {
  sourceSeq++;
  $("src-dialog").classList.add("hidden");
  $("src-text").textContent = "";
}
$("src-close").addEventListener("click", closeSource);
$("src-copy").addEventListener("click", () => void navigator.clipboard.writeText($("src-text").textContent ?? ""));
$("src-dialog").addEventListener("keydown", (e) => {
  if (e.key !== "Escape" && e.key !== "F9") return;
  e.preventDefault();
  e.stopPropagation();
  closeSource();
});

async function runCommand(command: Command, shift: boolean): Promise<void> {
  switch (command) {
    case "getMail": return getNewMail();
    case "sendQueued": return sendQueued();
    case "new": return startNew();
    case "reply": return startReply(false);
    case "replyAll": return startReply(true);
    case "replySelection": return startReply(false, "selection");
    case "replyNoQuote": return startReply(false, "none");
    case "forward": return startForward();
    case "editAsNew": return state.current ? editAsNew(state.current) : undefined;
    case "source": return state.current ? showSource(state.current) : undefined;
    case "finder": return openFinder();
    case "search": switchTab("mail"); input("search-input").focus(); return;
    case "contacts": switchTab("contacts"); return;
    case "rules": switchTab("rules"); return;
    case "send": return sendMessage();
    case "saveDraft": return autosave();
    case "close": return closeComposer();
    case "delete": return removeSelected();
    case "markRead": return markSelected(true);
    case "markUnread": return markSelected(false);
    case "star": return starSelected();
    case "park": return parkSelected();
    case "selectAll": {
      // Replies in closed threads too: the count above the preview says how many.
      const ids = state.rows.map((r) => r.id);
      return ids.length ? selectMany(ids, state.focusId ?? ids[0], state.anchorId ?? ids[0]) : undefined;
    }
    case "print": return printMessages();
    case "notes": return showNotes();
    case "lock": return lockIfPossible();
    case "expand": return foldFocused(true);
    case "collapse": return foldFocused(false);
    case "nextUnread": return goToUnread(1);
    case "prevUnread": return goToUnread(-1);
    default: return moveFocus(command, shift);
  }
}

const drawToolbar = (): void => renderToolbar((command) => void runCommand(command, false));
/** Texts that name a key follow the user's choice. */
function showKeys(): void {
  drawToolbar();
  const key = hintFor("search");
  input("search-input").placeholder = t("search.placeholder") + (key ? ` (${key})` : "");
}

/** One place for every shortcut (see lib/shortcuts.ts). */
document.addEventListener("keydown", (e) => {
  const command = shortcutFor(e);
  if (!command || e.defaultPrevented) return;
  const target = e.target as HTMLElement;
  const inDialog = target.closest('dialog, [role="dialog"]:not(#composer-pane), .menu-pop') !== null;
  if (inDialog) return;
  if (alone && !["send", "saveDraft", "close"].includes(command)) return;
  if (LIST_COMMANDS.has(command)) {
    if (state.activeTab !== "mail" || composerOpen() || target.closest("input, textarea, select")) return;
    // Holding the key down must not empty the folder.
    if (command === "delete" && e.repeat) return;
  }
  const writing = command === "send" || command === "saveDraft" || command === "close";
  if (writing && !composerOpen()) return;
  if (command === "send" && $<HTMLButtonElement>("btn-send-msg").disabled) return;
  e.preventDefault();
  void runCommand(command, e.shiftKey);
});

document.querySelectorAll<HTMLElement>(".action-pill").forEach((p) => p.addEventListener("click", () => { setAction(p.dataset.action as ComposeAction); draftEdited(); }));
input("search-input").addEventListener("input", () => void restartList());
$("table-pane").addEventListener("scroll", () => {
  const pane = $("table-pane");
  if (!listMore || listLimit > state.rows.length || pane.scrollTop + pane.clientHeight < pane.scrollHeight - 600) return;
  listLimit += PAGE;
  void refreshList();
});
["comp-from", "comp-to", "comp-cc", "comp-bcc", "comp-subject", "comp-body"].forEach((id) => $(id).addEventListener("input", () => { draftEdited(); void updateComposerPreview(); }));
for (const id of ["comp-sec-box", "comp-priority", "comp-receipt"]) $(id).addEventListener("change", () => draftEdited());
initBodyEditor({
  edited: () => draftEdited(),
  error: (message) => { $("comp-status").textContent = message; },
  askLink: async (current) => {
    const address = (v: unknown) => {
      const s = String(v).trim();
      return !s || /^(?:https?:\/\/|mailto:)\S+$/i.test(s) ? s : /^[^\s@]+@[^\s@]+$/.test(s) ? `mailto:${s}` : /^[\w-]+(?:\.[\w-]+)+(?:[/?#]\S*)?$/.test(s) ? `https://${s}` : null;
    };
    const v = await formDialog({
      title: t("rt.link"), submit: t("rt.linkSet"), fields: [{ id: "url", label: t("rt.linkUrl"), type: "text", value: current, autofocus: true }],
      check: (x) => (address(x.url) === null ? t("rt.linkBad") : null),
    });
    return v && address(v.url);
  },
});
$("sidebar-alias").addEventListener("change", (e) => {
  input("comp-from").value = (e.target as HTMLSelectElement).value;
  void updateComposerPreview();
});

$("btn-compose-new").addEventListener("click", () => void startNew());
$("btn-close-composer").addEventListener("click", () => void closeComposer());
$("btn-discard-draft").addEventListener("click", () => void discardComposer());
// Quitting or hiding the window: do not wait for the timer.
for (const type of ["pagehide", "blur"] as const) window.addEventListener(type, () => void autosave());
$("btn-reply").addEventListener("click", () => void startReply(false));
$("btn-reply-all").addEventListener("click", () => void startReply(true));
$("btn-forward").addEventListener("click", () => void startForward());
$("btn-delete-server").addEventListener("click", () => void removeSelected(true));

$<HTMLInputElement>("comp-files").addEventListener("change", (event) => {
  const control = event.target as HTMLInputElement;
  const files = [...state.composeAttachments, ...Array.from(control.files ?? [])];
  control.value = "";
  if (!withinAttachmentLimit(files)) {
    $("comp-status").textContent = t("att.limit");
    return;
  }
  state.composeAttachments = files;
  renderComposeAttachments();
  draftEdited(true);
});
$("comp-attachments").addEventListener("click", (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-remove-attachment]");
  if (!button) return;
  state.composeAttachments.splice(Number(button.dataset.removeAttachment), 1);
  renderComposeAttachments();
  draftEdited(true);
});
$("reader-attachments").addEventListener("click", (event) => {
  const recover = (event.target as HTMLElement).closest<HTMLButtonElement>("#recover-attachments");
  if (recover && state.selectedId !== null) {
    const id = state.selectedId;
    recover.disabled = true;
    void (async () => {
      try {
        await backend.recoverAttachments(id);
        const list = await backend.listAttachments(id);
        if (state.selectedId !== id) return;
        if (!list) throw new Error(t("att.unavailable"));
        state.readerAttachments = list;
        state.readerAttachmentError = "";
      } catch (e) {
        if (state.selectedId !== id) return;
        state.readerAttachmentError = String(e instanceof Error ? e.message : e);
      } finally {
        if (state.selectedId === id) renderReader();
      }
    })();
    return;
  }
  if ((event.target as HTMLElement).closest("#att-save-all")) { void saveAllAttachments(); return; }
  const chip = (event.target as HTMLElement).closest<HTMLElement>("[data-att-id]");
  if (chip) void previewAttachment(Number(chip.dataset.attId));
});
$("reader-attachments").addEventListener("dblclick", (event) => {
  const chip = (event.target as HTMLElement).closest<HTMLElement>("[data-att-id]");
  if (chip) void openAttachment(Number(chip.dataset.attId));
});
$("reader-attachments").addEventListener("keydown", (event) => {
  const chip = (event.target as HTMLElement).closest<HTMLElement>("[data-att-id]");
  if (!chip) return;
  const id = Number(chip.dataset.attId);
  if (event.key === "Enter" && (event.metaKey || event.altKey)) { event.preventDefault(); void openAttachment(id); }
  else if (event.key === "Backspace" && event.metaKey) { event.preventDefault(); void deleteAttachment(id); }
  else if (event.key === "s" && event.metaKey) { event.preventDefault(); void saveAttachment(id); }
});
$("reader-attachments").addEventListener("contextmenu", (event) => {
  const chip = (event.target as HTMLElement).closest<HTMLElement>("[data-att-id]");
  if (!chip) return;
  event.preventDefault();
  const item = findAttachment(Number(chip.dataset.attId));
  if (!item) return;
  state.selectedAttachment = item.id;
  markSelectedChip();
  const canPreview = item.available && previewKind(item.filename, item.content_type) !== "none";
  const available = (state.readerAttachments?.items ?? []).filter((a) => a.available).length;
  showContextMenu(event.clientX, event.clientY, [
    { label: t("att.open"), hint: "⌥↩", run: item.available ? () => void openAttachment(item.id) : undefined },
    { label: t("att.preview"), run: canPreview ? () => void previewAttachment(item.id) : undefined },
    { label: "", sep: true },
    { label: t("att.save"), hint: "⌘S", run: item.available ? () => void saveAttachment(item.id) : undefined },
    { label: t("att.saveAll"), run: available ? () => void saveAllAttachments() : undefined },
    { label: "", sep: true },
    { label: t("att.delete"), hint: "⌘⌫", run: item.available ? () => void deleteAttachment(item.id) : undefined },
    ...(item.available && isKeyAttachment(item) ? [{ label: "", sep: true }, { label: t("sec.importKey"), run: () => void importKeyFromAttachment(item.id) }] : []),
  ]);
});
$("viewer-close").addEventListener("click", () => { closeAttachmentPreview(); renderReader(); });
$("viewer-open").addEventListener("click", () => { if (state.selectedAttachment !== null) void openAttachment(state.selectedAttachment); });
$("viewer-save").addEventListener("click", () => { if (state.selectedAttachment !== null) void saveAttachment(state.selectedAttachment); });

$("rules-editor").addEventListener("input", () => showSaveState($("rules-save-state"), "manual"));
$("btn-apply-rules").addEventListener("click", () => {
  const err = $("rules-error");
  try {
    const parsed = JSON.parse($<HTMLTextAreaElement>("rules-editor").value) as SignatureConfig;
    if (!parsed.aliases || !parsed.signatures) throw new Error(t("rules.required"));
    config = parsed;
    saveConfig();
    renderIdentities();
    err.classList.add("hidden");
    renderFilterList();
    void updateComposerPreview();
  } catch (e) {
    err.textContent = t("rules.jsonError", { e: (e as Error).message });
    err.classList.remove("hidden");
  }
});
// ----- address book -----

let editingContact: number | null = null;
let editingPhoto = "";
/** Group chosen in the filter (0: all contacts). */
let groupFilter = 0;
let groupsCache: ContactGroup[] = [];
/** The book or LDAP directory in the list. */
let source: Source = { book: null };
let booksCache: AddressBook[] = [];
let directories: Directory[] = [];
/** Results of the last directory search. */
let people: FoundPerson[] = [];
const currentBook = (): number | null => ("book" in source ? source.book : null);
const currentDirectory = (): Directory | undefined => ("directory" in source ? directories.find((d) => d.id === (source as { directory: number }).directory) : undefined);
const loadDirectories = async (): Promise<void> => { directories = await books.directories().catch(() => []); };
void loadDirectories();

const CONTACT_FIELDS: [string, keyof ContactDetails][] = [
  ["contact-first", "first_name"], ["contact-last", "last_name"], ["contact-nickname", "nickname"],
  ["contact-phone-work", "phone_work"], ["contact-phone-home", "phone_home"], ["contact-phone-mobile", "phone_mobile"],
  ["contact-company", "company"], ["contact-title", "job_title"], ["contact-street", "street"], ["contact-city", "city"],
  ["contact-postal", "postal_code"], ["contact-region", "region"], ["contact-country", "country"], ["contact-website", "website"],
];

function renderPhoto(_c?: SavedContact | null): void {
  const box = $("contact-photo");
  box.textContent = "";
  if (editingPhoto.startsWith("data:image/")) {
    const img = document.createElement("img");
    img.src = editingPhoto;
    img.alt = "";
    img.className = "w-full h-full object-cover";
    box.appendChild(img);
  } else {
    const email = input("contact-email").value.trim();
    box.textContent = email || input("contact-name").value.trim()
      ? contactInitials({ ...contactFromForm(undefined), id: 0, name: input("contact-name").value.trim(), email }) : "?";
  }
  $("btn-photo-clear").classList.toggle("hidden", !editingPhoto);
}

function renderContactGroupChecks(selected: number[]): void {
  $("contact-groups").innerHTML = groupsCache.length ? groupsCache.map((g) => html`
    <label class="flex items-center gap-1"><input type="checkbox" data-group-check="${g.id}" ${selected.includes(g.id) ? "checked" : ""} /> ${g.name}</label>`.value).join("")
    : html`<span class="text-slate-400">${t("gr.none")}</span>`.value;
}

function fillContactForm(c: SavedContact | null): void {
  editingContact = c?.id ?? null;
  editingPhoto = c?.photo ?? "";
  input("contact-name").value = c?.name ?? "";
  input("contact-email").value = c?.email ?? "";
  $<HTMLTextAreaElement>("contact-emails").value = (c?.details.emails ?? []).join("\n");
  for (const [id, key] of CONTACT_FIELDS) input(id).value = (c?.details[key] as string | undefined) ?? "";
  // A date input takes only YYYY-MM-DD; a birthday without a year stays out of it.
  input("contact-birthday").value = /^\d{4}-\d{2}-\d{2}$/.test(c?.details.birthday ?? "") ? c!.details.birthday : "";
  $<HTMLTextAreaElement>("contact-note").value = c?.note ?? "";
  $("contact-form-title").textContent = c ? t("ct.formEdit") : t("ct.formNew");
  $("btn-contact-delete").classList.toggle("hidden", !c);
  $("btn-contact-write").classList.toggle("hidden", !c);
  $("btn-contact-mail").classList.toggle("hidden", !c);
  $("btn-contact-move").classList.toggle("hidden", !c || !isTauri());
  renderContactGroupChecks(c?.groups ?? (groupFilter ? [groupFilter] : []));
  renderPhoto(c);
}

function contactFromForm(previous: SavedContact | undefined): ContactInput {
  const details = { ...emptyDetails(), ...(previous?.details ?? {}) };
  for (const [id, key] of CONTACT_FIELDS) (details[key] as string) = input(id).value.trim();
  details.emails = parseExtraEmails($<HTMLTextAreaElement>("contact-emails").value);
  const birthday = input("contact-birthday").value;
  // Keep an imported "--MM-DD" (no year) unless the user typed a full date.
  details.birthday = birthday || (previous?.details.birthday.startsWith("--") ? previous.details.birthday : "");
  return {
    name: input("contact-name").value, email: input("contact-email").value, note: $<HTMLTextAreaElement>("contact-note").value,
    details, photo: editingPhoto,
    groups: [...document.querySelectorAll<HTMLInputElement>("[data-group-check]")].filter((x) => x.checked).map((x) => Number(x.dataset.groupCheck)),
  };
}

function renderGroupEditor(): void {
  const g = groupsCache.find((x) => x.id === groupFilter);
  input("group-name").value = g?.name ?? "";
  input("group-hidden").checked = g?.hidden ?? true;
  $("btn-group-save").textContent = g ? t("gr.save") : t("gr.create");
  $("group-actions").classList.toggle("hidden", !g);
}

async function renderBooks(): Promise<void> {
  [booksCache] = await Promise.all([books.list(), loadDirectories()]);
  // The book or directory shown may have been deleted, or belong to the account shown before.
  if ("directory" in source ? !currentDirectory() : source.book !== null && !booksCache.some((b) => b.shared && b.id === currentBook())) source = { book: null };
  const select = $<HTMLSelectElement>("contact-book");
  select.innerHTML = booksCache.map((b) => html`<option value="${b.shared ? b.id : ""}">${bookName(b)} (${b.contacts})</option>`.value).join("")
    + directories.map((d) => html`<option value="ldap:${d.id}">LDAP: ${d.name}</option>`.value).join("");
  select.value = sourceValue(source);
}

let directorySeq = 0;
let directoryTimer: ReturnType<typeof setTimeout> | undefined;
/** The list of a directory: only what a search finds, asked for shortly after the typing stops. */
function renderDirectory(d: Directory): void {
  const seq = ++directorySeq;
  const say = (text: string, bad = false): void => { $("contact-list").innerHTML = html`<li class="p-4 text-center ${bad ? "text-red-600" : "text-slate-400"}">${text}</li>`.value; };
  clearTimeout(directoryTimer);
  people = [];
  const query = input("contact-filter").value.trim();
  if (query.length < 2) return say(t("ld.type"));
  say(t("ld.searching"));
  directoryTimer = setTimeout(() => {
    books.search(d.id, query).then((found) => {
      if (seq !== directorySeq) return;
      people = found;
      if (!found.length) return say(t("ct.noResults"));
      $("contact-list").innerHTML = found.map((p, i) => html`
        <li data-person="${i}" class="px-3 py-2 cursor-pointer hover:bg-slate-50">
          <div class="font-medium text-slate-800 truncate">${p.name || p.email}</div>
          <div class="text-slate-500 truncate">${p.email}${p.details.company ? ` · ${p.details.company}` : ""}</div>
        </li>`.value).join("") + (found.length >= 100 ? html`<li class="p-2 text-center text-slate-400">${t("ld.many", { n: found.length })}</li>`.value : "");
    }, (e) => { if (seq === directorySeq) say(errorText(e), true); });
  }, 400);
}

function showPerson(p: FoundPerson): void {
  fillContactForm({ id: 0, photo: "", groups: [], ...p });
  editingContact = null;
  for (const id of ["btn-contact-delete", "btn-contact-move"]) $(id).classList.add("hidden");
  $("contact-form-title").textContent = t("ct.formNew");
  $("contact-status").textContent = t("ld.fromDirectory");
}

async function manageBooks(): Promise<void> {
  const book = booksCache.find((b) => b.shared && b.id === currentBook()), d = currentDirectory();
  const select = async (next: Source | null): Promise<void> => {
    if (next) source = next;
    fillContactForm(null);
    await renderContacts();
  };
  const run = (work: () => Promise<void>) => () => void work().catch((e) => { $("contacts-io-status").textContent = errorText(e); });
  const at = $("btn-books").getBoundingClientRect();
  showContextMenu(at.left, at.bottom, [
    { label: `${t("bo.new")}…`, run: run(async () => { const id = await editBook(books, null); if (id) await select({ book: id }); }) },
    { label: `${t("bo.rename")}…`, disabled: !book, run: run(async () => { if (await editBook(books, book!)) await renderContacts(); }) },
    { label: `${t("bo.delete")}…`, disabled: !book, run: run(async () => {
      if (!await confirmed(t("bo.confirmDelete", { name: book!.name, n: book!.contacts }))) return;
      await books.remove(book!.id);
      await select({ book: null });
    }) },
    { sep: true, label: "" },
    { label: `${t("ld.new")}…`, run: run(async () => { const id = await editDirectory(books, null); if (id) await select({ directory: id }); }) },
    { label: `${t("ld.edit")}…`, disabled: !d, run: run(async () => { if (await editDirectory(books, d!)) await renderContacts(); }) },
    { label: `${t("ld.delete")}…`, disabled: !d, run: run(async () => {
      if (!await confirmed(t("ld.confirmDelete", { name: d!.name }))) return;
      await books.removeDirectory(d!.id);
      await select({ book: null });
    }) },
  ]);
}

async function renderContacts(): Promise<void> {
  await renderBooks();
  const directory = currentDirectory();
  $("contact-tools").classList.toggle("hidden", !!directory);
  if (directory) {
    groupsCache = await backend.listGroups(null);
    return renderDirectory(directory);
  }
  directorySeq++;
  groupsCache = await backend.listGroups(currentBook());
  if (groupFilter && !groupsCache.some((g) => g.id === groupFilter)) groupFilter = 0;
  const sel = $<HTMLSelectElement>("contact-group-filter");
  sel.innerHTML = html`<option value="0">${t("gr.all")}</option>`.value + groupsCache.map((g) => html`
    <option value="${g.id}">${g.name} (${g.members.length})${g.hidden ? " · " + t("gr.hiddenShort") : ""}</option>`.value).join("");
  sel.value = String(groupFilter);
  renderGroupEditor();
  const q = input("contact-filter").value.trim().toLowerCase();
  const all = await backend.listContacts(currentBook());
  const inGroup = all.filter((c) => !groupFilter || c.groups.includes(groupFilter));
  const list = inGroup.filter((c) => !q || [c.name, c.email, ...c.details.emails, c.details.company, c.details.first_name, c.details.last_name, c.details.phone_mobile]
    .join(" ").toLowerCase().includes(q));
  $("contact-list").innerHTML = list.length ? list.map((c) => html`
    <li data-contact="${c.id}" class="px-3 py-2 cursor-pointer hover:bg-slate-50 flex items-center gap-2 ${c.id === editingContact ? "bg-blue-50" : ""}">
      ${c.photo.startsWith("data:image/") ? html`<img src="${c.photo}" alt="" class="w-7 h-7 avatar object-cover shrink-0" />` : html`<span class="w-7 h-7 avatar bg-slate-200 text-slate-600 text-[10px] font-semibold flex items-center justify-center shrink-0">${contactInitials(c)}</span>`}
      <div class="min-w-0">
        <div class="font-medium text-slate-800 truncate">${contactLabel(c)}</div>
        <div class="text-slate-500 truncate">${c.name ? c.email : ""}${c.details.company ? ` · ${c.details.company}` : ""}${c.note ? ` · ${c.note}` : ""}</div>
      </div>
    </li>`.value).join("") : `<li class="p-4 text-center text-slate-400">${all.length ? t("ct.noResults") : t("ct.emptyBook")}</li>`;
  if (editingContact === null) renderContactGroupChecks(contactFromForm(undefined).groups);
  else renderContactGroupChecks(all.find((c) => c.id === editingContact)?.groups ?? []);
}

async function saveContactFromForm(): Promise<void> {
  const status = $("contact-status");
  try {
    const previous = editingContact === null ? undefined : (await backend.listContacts()).find((c) => c.id === editingContact);
    const c = await backend.saveContact(editingContact, contactFromForm(previous), currentBook());
    if ("directory" in source) source = { book: null };
    fillContactForm(c);
    status.textContent = t("ct.saved");
    await renderContacts();
  } catch (e) {
    status.textContent = String(e instanceof Error ? e.message : e);
  }
}

/** Opens the composer to the given addresses (a hidden group goes to Bcc). */
function composeTo(to: string[], bcc: string[] = []): void {
  switchTab("mail");
  void startNew(to.join(", "), bcc.join(", "));
}

/**
 * Scales a picked picture down to 128 px (JPEG), so it fits the address book and vCard export.
 * A photo is cropped to the square; with `whole` (a logo) all of it stays, on white.
 */
function shrinkPhoto(file: File, whole = false): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const size = 128;
      const scale = Math[whole ? "min" : "max"](size / img.width, size / img.height);
      const canvas = document.createElement("canvas");
      canvas.width = size; canvas.height = size;
      const ctx = canvas.getContext("2d");
      if (!ctx) { URL.revokeObjectURL(url); reject(new Error("canvas")); return; }
      // JPEG has no transparency: a transparent PNG would turn black.
      ctx.fillStyle = "#ffffff";
      ctx.fillRect(0, 0, size, size);
      ctx.drawImage(img, (size - img.width * scale) / 2, (size - img.height * scale) / 2, img.width * scale, img.height * scale);
      URL.revokeObjectURL(url);
      resolve(canvas.toDataURL("image/jpeg", 0.85));
    };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error(t("ct.photoBad"))); };
    img.src = url;
  });
}

$("contact-filter").addEventListener("input", () => void renderContacts());
$("btn-contact-new").addEventListener("click", () => { fillContactForm(null); $("contact-status").textContent = ""; void renderContacts(); input("contact-name").focus(); });
$("btn-contact-save").addEventListener("click", () => void saveContactFromForm());
$("btn-contact-delete").addEventListener("click", () => {
  void (async () => {
    if (editingContact === null) return;
    await backend.deleteContact(editingContact);
    fillContactForm(null);
    $("contact-status").textContent = t("ct.deleted");
    await renderContacts();
  })();
});
$("btn-contact-write").addEventListener("click", () => {
  const email = input("contact-email").value.trim();
  if (email) composeTo([email]);
});
$("btn-contact-mail").addEventListener("click", () => void showParty(input("contact-email").value.trim()));
$("contact-list").addEventListener("click", (e) => {
  const person = (e.target as HTMLElement).closest<HTMLElement>("[data-person]")?.dataset.person;
  if (person !== undefined) { showPerson(people[Number(person)]); return; }
  void (async () => {
    const id = Number((e.target as HTMLElement).closest<HTMLElement>("[data-contact]")?.dataset.contact);
    const c = (await backend.listContacts()).find((x) => x.id === id);
    if (c) { fillContactForm(c); $("contact-status").textContent = ""; await renderContacts(); }
  })();
});
$("btn-photo-pick").addEventListener("click", () => input("contact-photo-file").click());
input("contact-photo-file").addEventListener("change", () => {
  void (async () => {
    const f = input("contact-photo-file").files?.[0];
    input("contact-photo-file").value = "";
    if (!f) return;
    try {
      editingPhoto = await shrinkPhoto(f);
      renderPhoto(null);
      $("contact-status").textContent = t("ct.photoSaveHint");
    } catch (e) {
      $("contact-status").textContent = String(e instanceof Error ? e.message : e);
    }
  })();
});
$("btn-photo-clear").addEventListener("click", () => { editingPhoto = ""; renderPhoto(null); $("contact-status").textContent = t("ct.photoSaveHint"); });
$("btn-add-contact").addEventListener("click", () => {
  const m = state.current;
  if (!m) return;
  switchTab("contacts");
  fillContactForm(null);
  input("contact-name").value = m.from_name;
  input("contact-email").value = m.from_email;
  $("contact-status").textContent = t("ct.fillIn");
});

$("contact-book").addEventListener("change", () => {
  source = sourceOf($<HTMLSelectElement>("contact-book").value);
  groupFilter = 0;
  fillContactForm(null);
  $("contact-status").textContent = $("contacts-io-status").textContent = "";
  void renderContacts();
});
$("btn-books").classList.toggle("hidden", !isTauri());
$("btn-books").addEventListener("click", (e) => { e.stopPropagation(); void manageBooks(); });
$("btn-contact-move").addEventListener("click", () => {
  void (async () => {
    const from = currentBook() ?? booksCache.find((b) => !b.shared)?.id;
    if (editingContact === null || from === undefined) return;
    if (booksCache.length < 2) { $("contact-status").textContent = t("bo.noOther"); return; }
    if (await transferContact(books, editingContact, from, booksCache)) { fillContactForm(null); await renderContacts(); }
  })();
});

// Groups (mailing lists): the filter above the list also selects the group being edited.
$("contact-group-filter").addEventListener("change", () => {
  groupFilter = Number($<HTMLSelectElement>("contact-group-filter").value);
  $("group-status").textContent = "";
  void renderContacts();
});
$("btn-group-new").addEventListener("click", () => {
  // Back to all contacts: the editor below then creates a new group instead of renaming one.
  groupFilter = 0;
  $("group-status").textContent = "";
  void renderContacts().then(() => input("group-name").focus());
});
$("btn-group-save").addEventListener("click", () => {
  void (async () => {
    const status = $("group-status");
    try {
      const g = await backend.saveGroup(groupFilter || null, input("group-name").value, groupsCache.find((x) => x.id === groupFilter)?.note ?? "", input("group-hidden").checked, null, currentBook());
      groupFilter = g.id;
      status.textContent = t("gr.saved");
      await renderContacts();
    } catch (e) {
      status.textContent = String(e instanceof Error ? e.message : e);
    }
  })();
});
$("btn-group-delete").addEventListener("click", () => {
  void (async () => {
    const g = groupsCache.find((x) => x.id === groupFilter);
    if (!g || !await confirmed(t("gr.confirmDelete", { name: g.name }))) return;
    await backend.deleteGroup(g.id);
    groupFilter = 0;
    $("group-status").textContent = t("gr.deleted");
    await renderContacts();
  })();
});
$("btn-group-write").addEventListener("click", () => {
  void (async () => {
    const g = groupsCache.find((x) => x.id === groupFilter);
    if (!g) return;
    const emails = groupAddresses(g, await backend.listContacts());
    if (!emails.length) { $("group-status").textContent = t("gr.empty"); return; }
    if (g.hidden) composeTo([], emails); else composeTo(emails);
  })();
});

// Import and export of the address book (vCard, CSV, LDIF).
$("btn-contacts-import").addEventListener("click", () => {
  void (async () => {
    const status = $("contacts-io-status");
    try {
      const r = await exchange.importContacts(currentBook());
      if (!r) return;
      status.textContent = t("ct.imported", { found: r.found, added: r.added, updated: r.updated, skipped: r.skipped, groups: r.groups });
      await renderContacts();
    } catch (e) {
      status.textContent = String(e instanceof Error ? e.message : e);
    }
  })();
});
$("btn-contacts-export").addEventListener("click", () => {
  void (async () => {
    const status = $("contacts-io-status");
    const format = $<HTMLSelectElement>("contacts-export-format").value as ContactFormat;
    const g = groupsCache.find((x) => x.id === groupFilter);
    try {
      const r = await exchange.exportContacts(currentBook(), format, g?.id ?? null, g ? g.name : t("ct.exportFileName"));
      if (r) status.textContent = t("ct.exported", { count: r.count, path: r.path });
    } catch (e) {
      status.textContent = String(e instanceof Error ? e.message : e);
    }
  })();
});

// ----- export of messages (Message, Folder and Tools menus) -----

async function exportMessages(scope: ExportScope, format: MessageFormat, fileName: string): Promise<void> {
  const status = $("import-status");
  try {
    status.textContent = t("ex.working");
    const r = await exchange.exportMessages(scope, format, lang(), fileName);
    status.textContent = r ? t("ex.done", { count: r.count, path: r.path }) : "";
  } catch (e) {
    status.textContent = t("ex.failed", { e: String(e instanceof Error ? e.message : e) });
  }
}

// ----- Sorting Office list -----

let approvedPaths: Approved = { folders: [], programs: [] };
let canRunPrograms = true;
const refreshApproved = async () => {
  approvedPaths = await sortingOffice.approved().catch(() => approvedPaths);
  canRunPrograms = await sortingOffice.canRunPrograms().catch(() => canRunPrograms);
};
const filterEditor = mountFilterEditor($("filter-list"), () => (config.filters ??= []) as FilterDef[], () => {
  saveConfig();
  $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
}, {
  approved: () => approvedPaths,
  canRunPrograms: () => canRunPrograms,
  checkPattern: (p) => backend.checkPattern(p),
  pickFolder: async () => { const p = await sortingOffice.pickFolder(); await refreshApproved(); return p; },
  pickProgram: async () => { const p = await sortingOffice.pickProgram(); await refreshApproved(); return p; },
});
const configChanged = () => {
  saveConfig();
  $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
};
const templateEditor = mountTemplateEditor($("template-editor"), {
  config: () => config,
  changed: configChanged,
  folders: () => folderList,
  folderName: labelName,
  askContact: async () => String((await formDialog({ title: t("te.title"), submit: "OK", fields: [{ id: "key", type: "text", label: t("te.askContact"), autofocus: true }] }))?.key ?? ""),
  pickFile: () => sortingOffice.pickFile(),
  expand: expandTemplate,
  sample: () => {
    const me = Object.values(config.aliases)[0];
    const d = new Date(Date.now() - 86_400_000);
    return {
      original: {
        from_name: "Anna Nowak", from_addr: "anna@example.com", subject: t("te.sampleSubject"), body: t("te.sampleBody"), to: me?.email ?? "",
        date: d.toLocaleDateString(locale()), time: d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }), ...inEnglish(d),
      },
      from_name: me?.name ?? "", from_addr: me?.email ?? "", to_name: "Anna Nowak", to_addr: "anna@example.com", subject: `Re: ${t("te.sampleSubject")}`,
      ...nowParts(), quick_templates: quickTemplateMap(config.quick_templates),
    };
  },
});
const signatureEditor = mountSignatureEditor($("signature-editor"), { config: () => config, changed: () => { configChanged(); void updateComposerPreview(); } });
const renderFilterList = () => { filterEditor.render(); templateEditor.render(); signatureEditor.render(); renderQuickList(); renderQuickSelect(); };
void refreshApproved().then(() => { if (state.activeTab === "rules") filterEditor.render(); });

// ----- Sorting Office events (new mail, read, replied) -----

/** Events run one after another, so a message is never handled by two runs at once. */
let sortingChain: Promise<unknown> = Promise.resolve();
function sortingSeq(event: FilterCategory, ids: number[]): Promise<EventReport | null> {
  const run = sortingChain.catch(() => undefined).then(() =>
    sortingOffice.event(config.filters ?? [], event, ids, [...ownEmails()], config.templates?.forward ?? ""));
  sortingChain = run;
  return run;
}

function describeEvent(r: EventReport): string {
  return r.errors.length ? t("so.errors", { errors: r.errors.join("; ") }) : t("so.report", { changed: r.changed, sent: r.sent, files: r.files, programs: r.programs, captured: r.captured, deleted: r.deleted, printed: r.print.length, skipped: r.skipped });
}

/** Runs the filters of `event`; says what happened only when something did. */
async function sortingEvent(event: FilterCategory, ids: number[] = []): Promise<EventReport | null> {
  try {
    const r = await sortingSeq(event, ids);
    if (!r) return null;
    const acted = r.changed + r.sent + r.files + r.programs + r.captured + r.deleted + r.print.length + r.skipped > 0;
    if (r.errors.length || acted) mailStatus(describeEvent(r), r.errors.length > 0);
    if (r.print.length) await printMessages(r.print);
    if (r.changed + r.deleted > 0) await Promise.all([renderFolders(), refreshList()]);
    return r;
  } catch (e) {
    mailStatus(t("so.errors", { errors: String(e instanceof Error ? e.message : e) }), true);
    return null;
  }
}

// ----- Quick Templates -----

const quickList = (): QuickTemplate[] => (config.quick_templates ??= []);
function quickChanged(rerender: boolean): void {
  saveConfig();
  $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
  renderQuickSelect();
  if (rerender) renderQuickList();
}
function renderQuickList(): void {
  const list = config.quick_templates ?? [];
  $("quick-list").innerHTML = list.map((q, i) => html`<li class="border border-slate-200 rounded-lg p-2 space-y-1">
    <div class="flex items-center gap-2">
      <input type="text" value="${q.name}" placeholder="${t("qt.name")}" aria-label="${t("qt.name")}" data-q="${i}" data-qk="name" class="w-40 font-semibold bg-white border border-slate-300 rounded px-2 py-1" />
      <span class="flex-1"></span>
      <button type="button" data-q-del="${i}" aria-label="${t("qt.delete")}" class="px-1.5 text-slate-400 hover:text-red-600">🗑</button>
    </div>
    <textarea rows="2" placeholder="${t("qt.text")}" aria-label="${t("qt.text")}" data-q="${i}" data-qk="text" class="w-full mono bg-white border border-slate-300 rounded px-2 py-1">${q.text}</textarea>
  </li>`.value).join("") || `<li class="text-slate-400">${t("qt.none")}</li>`;
}
function renderQuickSelect(): void {
  const names = (config.quick_templates ?? []).map((q) => q.name.trim()).filter((n) => n);
  const sel = $<HTMLSelectElement>("comp-quick");
  sel.innerHTML = html`<option value="">${t("qt.insert")}</option>${names.map((n) => html`<option value="${n}">${n}</option>`)}`.value;
  sel.classList.toggle("hidden", names.length === 0);
}
$("quick-list").addEventListener("input", (e) => {
  const el = e.target as HTMLInputElement | HTMLTextAreaElement;
  const q = quickList()[Number(el.dataset.q)];
  if (!q || !el.dataset.qk) return;
  if (el.dataset.qk === "name") q.name = el.value; else q.text = el.value;
  quickChanged(false);
});
$("quick-list").addEventListener("click", (e) => {
  const del = (e.target as HTMLElement).closest<HTMLElement>("[data-q-del]");
  if (!del) return;
  quickList().splice(Number(del.dataset.qDel), 1);
  quickChanged(true);
});
$("btn-quick-new").addEventListener("click", () => {
  const list = quickList();
  let n = list.length + 1;
  while (list.some((q) => q.name === `${t("qt.newName")}${n}`)) n++;
  list.push({ name: `${t("qt.newName")}${n}`, text: "" });
  quickChanged(true);
});

/** Puts in the expanded Quick Template with the caret at its %Cursor. `back`: characters before the caret that go away (the typed name). */
async function insertQuickTemplate(q: QuickTemplate, back: number): Promise<void> {
  const { text, cursor, attach } = await expandTemplate(q.text, composeContext(state.parent));
  const clean = text.split(SIGNATURE_MARKER).join("");
  insertText(clean, back, cursor);
  draftEdited();
  await attachFromTemplate(attach);
}
$<HTMLSelectElement>("comp-quick").addEventListener("change", (e) => {
  const sel = e.target as HTMLSelectElement;
  const q = (config.quick_templates ?? []).find((x) => x.name.trim() === sel.value);
  sel.value = "";
  if (!q) return;
  void insertQuickTemplate(q, 0);
});
// ⌃Space after a Quick Template's name expands it in place, as in The Bat!. macOS often takes ⌃Space
// for switching input sources, so ⌥Space works too.
for (const id of ["comp-body", "comp-rich"]) $(id).addEventListener("keydown", (e) => {
  if (!((e.ctrlKey || e.altKey) && !e.metaKey && e.code === "Space")) return;
  const before = beforeCaret();
  const found = quickTemplateAt(before, before.length, config.quick_templates);
  if (!found) return;
  e.preventDefault();
  void insertQuickTemplate(found.template, before.length - found.start);
});
$("btn-filter-new").addEventListener("click", () => {
  const list = (config.filters ??= []) as FilterDef[];
  list.push(newFilter(list));
  saveConfig();
  $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
  renderFilterList();
});

// ----- import -----

$("btn-import").addEventListener("click", () => input("import-file").click());
input("import-file").addEventListener("change", () => {
  void (async () => {
    const files = [...(input("import-file").files ?? [])];
    const status = $("import-status");
    try {
      let added = 0, dup = 0, skipped = 0;
      for (const f of files) {
        const r = await backend.importMail(new Uint8Array(await f.arrayBuffer()), "Import");
        added += r.added; dup += r.duplicates; skipped += r.skipped;
      }
      // "On receive": freshly imported mail goes through the incoming filters right away
      // (local actions only: imported mail is never forwarded or answered).
      const fr = await sortingEvent("incoming");
      status.textContent = t("import.done", { added, dup, skipped, changed: fr?.changed ?? 0 });
      await selectLabel("Import");
    } catch (e) {
      status.textContent = String(e instanceof Error ? e.message : e);
    }
    input("import-file").value = "";
  })();
});

// ----- address book suggestions in the recipient field -----

let suggestSeq = 0;
function hideSuggestions(): void { $("to-suggestions").classList.add("hidden"); }
async function showSuggestions(): Promise<void> {
  const seq = ++suggestSeq;
  const field = input("comp-to");
  const token = field.value.split(/[,;]/).pop()?.trim() ?? "";
  if (token.length < 2) return hideSuggestions();
  const [found, groups]: [Contact[], ContactGroup[]] = await Promise.all([backend.suggestContacts(token, [...ownEmails()]), backend.listGroups()]);
  if (seq !== suggestSeq) return;
  const box = $("to-suggestions");
  const groupHits = matchingGroups(groups, token).slice(0, 3);
  box.innerHTML = groupHits.map((g) => html`
    <button type="button" role="option" data-group="${g.id}" class="w-full text-left px-2 py-1 text-xs hover:bg-blue-50 flex justify-between gap-2">
      <span class="truncate">👥 ${g.name}</span><span class="text-slate-400 truncate">${t(g.hidden ? "gr.suggestHidden" : "gr.suggestOpen", { count: g.members.length })}</span>
    </button>`.value).join("") + found.map((c) => html`
    <button type="button" role="option" data-email="${c.email}" class="w-full text-left px-2 py-1 text-xs hover:bg-blue-50 flex justify-between gap-2">
      <span class="truncate">${c.saved ? "★ " : ""}${c.name || c.email}</span><span class="text-slate-400 truncate">${c.name ? c.email : ""}</span>
    </button>`.value).join("");
  box.classList.toggle("hidden", found.length + groupHits.length === 0);
  // Directories are asked only when the typing pauses, and only those the user allowed.
  if (token.length < 3 || !directories.some((d) => d.suggest)) return;
  await new Promise((r) => setTimeout(r, 400));
  if (seq !== suggestSeq) return;
  const shown = new Set(found.map((c) => c.email.toLowerCase()));
  const more = (await books.suggest(token).catch(() => [])).filter((p) => !shown.has(p.email.toLowerCase())).slice(0, 5);
  if (seq !== suggestSeq || !more.length || document.activeElement !== field) return;
  box.insertAdjacentHTML("beforeend", more.map((p) => html`
    <button type="button" role="option" data-email="${p.email}" class="w-full text-left px-2 py-1 text-xs hover:bg-blue-50 flex justify-between gap-2">
      <span class="truncate">LDAP · ${p.name || p.email}</span><span class="text-slate-400 truncate">${p.name ? p.email : ""}</span>
    </button>`.value).join(""));
  box.classList.remove("hidden");
}
input("comp-to").addEventListener("input", () => void showSuggestions());
input("comp-to").addEventListener("blur", () => setTimeout(hideSuggestions, 150));
// mousedown fires before the field's blur, so the click is not lost.
$("to-suggestions").addEventListener("mousedown", (e) => {
  const groupId = Number((e.target as HTMLElement).closest<HTMLElement>("[data-group]")?.dataset.group);
  if (groupId) {
    e.preventDefault();
    hideSuggestions();
    void (async () => {
      const [groups, contacts] = await Promise.all([backend.listGroups(), backend.listContacts()]);
      const g = groups.find((x) => x.id === groupId);
      if (!g) return;
      const r = applyGroup({ to: input("comp-to").value, bcc: input("comp-bcc").value }, g, contacts, ownEmails());
      input("comp-to").value = r.to;
      input("comp-bcc").value = r.bcc;
      $("comp-status").textContent = t(g.hidden ? "gr.addedHidden" : "gr.addedOpen", { name: g.name, count: g.members.length });
      draftEdited();
      void updateComposerPreview();
    })();
    return;
  }
  const email = (e.target as HTMLElement).closest<HTMLElement>("[data-email]")?.dataset.email;
  if (!email) return;
  e.preventDefault();
  const field = input("comp-to");
  const parts = field.value.split(/([,;])/);
  parts[parts.length - 1] = ` ${email}`;
  field.value = parts.join("").replace(/^\s+/, "") + ", ";
  hideSuggestions();
  draftEdited();
  void updateComposerPreview();
});

$("btn-run-filters").addEventListener("click", () => {
  void (async () => {
    const out = $("filters-result");
    if ((await backend.folderMode()) !== "local" && !await confirmed(t("rules.confirmServer"))) return;
    const deleting = (config.filters ?? []).filter((f) => deletes(f as FilterDef)).map((f) => (f as FilterDef).name || (f as FilterDef).id);
    if (deleting.length && !await confirmed(t("rules.confirmDelete", { names: deleting.join(", ") }))) return;
    try {
      const r = await backend.runFilters(config.filters ?? []);
      out.textContent = r.skipped_effects
        ? t("rules.resultSkipped", { processed: r.processed, changed: r.changed, skipped: r.skipped_effects })
        : t("rules.result", { processed: r.processed, changed: r.changed });
      await Promise.all([renderFolders(), refreshList()]);
    } catch (e) {
      out.textContent = String(e instanceof Error ? e.message : e);
    }
  })();
});
$("btn-send-msg").addEventListener("click", () => void sendMessage());
$("comp-status").title = t("comp.engine", { name: runtimeName() });
renderIdentities();
renderQuickSelect();
if (alone) void startAlone();
else void dropIdentitiesWithoutAccount().catch(() => undefined)
  .then(() => Promise.all([renderFolders(), refreshList()]))
  .then(async () => { await followAccount(await backend.activeAccount()); await updateComposerPreview(); await firstStart(); });

/** Without any account the app has nothing to show, so it starts with adding one. */
async function firstStart(): Promise<void> {
  if ((await backend.listAccounts()).length) return;
  const v = await formDialog({
    title: t("fs.title"),
    note: t("fs.note"),
    fields: [{ id: "kind", label: t("fs.kind"), type: "select", options: [["gmail", t("fs.gmail")], ["other", t("fs.other")]] }],
    submit: t("fs.next"),
  });
  if (!v) return;
  switchTab("accounts");
  if (v.kind === "gmail") input("gm-client-id").focus();
  else await openAccountWizard();
}


// ---------- menu bar ----------

const cur = () => state.current;
initZoom();
initSecurity({
  rerenderReader: () => renderReader(),
  identity: () => {
    const alias = config.aliases[input("comp-from").value] ?? config.aliases[input("sidebar-alias").value];
    return { name: alias?.name ?? "", email: alias?.email ?? "" };
  },
});
/** Export entries, shared by the menu bar and the toolbar's Export button. */
const exportMessageItems = (): MenuItem[] => [
  { label: t("m.exportEml"), disabled: !cur(), run: () => { const m = cur(); if (m) void exportMessages({ kind: "messages", ids: [m.id] }, "eml", m.subject); } },
  { label: t("m.exportMsgMbox"), disabled: !cur(), run: () => { const m = cur(); if (m) void exportMessages({ kind: "messages", ids: [m.id] }, "mbox", m.subject || "wiadomosc"); } },
];
const exportFolderItems = (): MenuItem[] => [
  ...(["mbox", "eml", "csv"] as MessageFormat[]).map((f): MenuItem => ({
    label: t(`m.exportFolder.${f}` as Key, { name: labelName(state.activeLabel) }),
    disabled: !!finderOf(state.activeLabel),
    run: () => void exportMessages({ kind: "label", label: state.activeLabel }, f, labelName(state.activeLabel)),
  })),
];
const exportAllItems = (): MenuItem[] => [
  { label: t("m.exportAll"), run: () => void exportMessages({ kind: "all" }, "mbox", t("ex.allFileName")) },
  { label: t("m.exportAllCsv"), run: () => void exportMessages({ kind: "all" }, "csv", t("ex.allFileName")) },
];
let exportMenu: HTMLElement | null = null;
let exportMenuWasOpen = false;
// The press itself closes an open menu, so remember it: a second click on the button should only close it.
$("btn-export").addEventListener("pointerdown", () => { exportMenuWasOpen = !!exportMenu?.isConnected; });
$("btn-export").addEventListener("click", () => {
  const wasOpen = exportMenuWasOpen;
  exportMenuWasOpen = false;
  if (wasOpen) return;
  const r = $("btn-export").getBoundingClientRect();
  exportMenu = showContextMenu(r.left, r.bottom, [
    ...exportMessageItems(), { sep: true, label: "" }, ...exportFolderItems(), { sep: true, label: "" }, ...exportAllItems(),
  ]);
});
mountMenus($("menubar"), {
  message: () => [
    { label: t("m.newMessage"), hint: hintFor("new"), run: () => void startNew() },
    { sep: true, label: "" },
    { label: t("m.reply"), hint: hintFor("reply"), run: () => void startReply(false), disabled: !cur() },
    { label: t("m.replyAll"), hint: hintFor("replyAll"), run: () => void startReply(true), disabled: !cur() },
    { label: t("m.forward"), hint: hintFor("forward"), run: () => void startForward(), disabled: !cur() },
    { label: t("rd.menu"), disabled: !cur(), run: () => { const m = cur(); if (m) void redirectMessage(m); } },
    { label: t("dr.editAsNew"), disabled: !cur(), run: () => { const m = cur(); if (m) void editAsNew(m); } },
    { label: t("m.replySelection"), hint: hintFor("replySelection"), disabled: !cur() || !readerSelection(), run: () => void startReply(false, "selection") },
    { label: t("m.replyNoQuote"), hint: hintFor("replyNoQuote"), disabled: !cur(), run: () => void startReply(false, "none") },
    { label: t("pr.menu"), hint: hintFor("print"), disabled: !state.selection.size, run: () => void printMessages() },
    { label: t("m.source"), hint: hintFor("source"), disabled: !cur(), run: () => { const m = cur(); if (m) void showSource(m); } },
    { sep: true, label: "" },
    { label: t("m.moveTo"), disabled: !state.selection.size || state.activeLabel === TRASH || !moveTargets().length, items: () => moveItems(selectedIds()) },
    spamItem(selectedIds()),
    { label: t("rm.menu"), disabled: !cur(), run: () => { const m = cur(); if (m) void askReminder(m.id); } },
    { label: t("fd.withSender"), disabled: !cur(), run: () => { const m = cur(); if (m) void showPartyOf(m.id); } },
    { sep: true, label: "" },
    ...exportMessageItems(),
    { sep: true, label: "" },
    ...selectionItems(),
    { label: t("msg.emptyTrash"), run: () => void emptyTrash() },
    { sep: true, label: "" },
    { label: t("m.selectAll"), hint: hintFor("selectAll"), run: () => void runCommand("selectAll", false) },
    { label: t("m.nextUnread"), hint: hintFor("nextUnread"), run: () => void goToUnread(1) },
    { label: t("m.prevUnread"), hint: hintFor("prevUnread"), run: () => void goToUnread(-1) },
  ],
  specials: () => [
    { label: t("m.runFilters"), run: () => { switchTab("rules"); $("btn-run-filters").click(); } },
    { label: t("m.import"), run: () => $("btn-import").click() },
  ],
  folder: () => [
    ...folderItems(state.activeLabel),
    { sep: true, label: "" },
    ...Object.entries(FOLDER_COLORS).map(([id, [name]]): MenuItem => ({ label: t("m.folderColor", { name: t(name) }), run: () => setFolderColor(state.activeLabel, id) })),
    { label: t("m.folderColorNone"), run: () => setFolderColor(state.activeLabel, null) },
    { sep: true, label: "" },
    ...exportFolderItems(),
  ],
  account: () => [
    { label: t("m.newAccount"), run: () => void openAccountWizard() },
    { label: t("m.accountProps"), run: () => void activeImapEmail().then((e) => (e ? openAccountWizard(e) : switchTab("accounts"))) },
    { label: t("m.getMail"), hint: hintFor("getMail"), run: () => void getNewMail() },
    { label: t("m.sendQueued"), hint: hintFor("sendQueued"), run: () => void sendQueued() },
    ...(isTauri() ? [{ label: t("pd.menu"), run: () => void showDispatcher() }] : []),
    { label: t("m.deleteAccount"), run: () => void backend.activeAccount().then(deleteAccount) },
    { sep: true, label: "" },
    ...Array.from($<HTMLSelectElement>("sidebar-alias").options).map((o): MenuItem => ({
      label: o.textContent ?? o.value,
      hint: o.selected ? "✓" : "",
      run: () => { const sel = $<HTMLSelectElement>("sidebar-alias"); sel.value = o.value; sel.dispatchEvent(new Event("change")); void renderFolders(); },
    })),
  ],
  tools: () => [
    { label: t("fd.menu"), hint: hintFor("finder"), run: () => void openFinder() },
    { label: t("fd.new"), run: () => void openFinder(undefined, true) },
    { sep: true, label: "" },
    { label: t("tab.contacts"), run: () => switchTab("contacts") },
    { label: t("tab.rules"), run: () => switchTab("rules") },
    { label: t("nb.menu"), hint: hintFor("notes"), run: () => void showNotes() },
    { sep: true, label: "" },
    ...exportAllItems(),
    { label: t("m.contactsImport"), run: () => { switchTab("contacts"); $("btn-contacts-import").click(); } },
    { label: t("m.contactsExport"), run: () => { switchTab("contacts"); $("btn-contacts-export").click(); } },
    { sep: true, label: "" },
    { label: t("m.backup"), run: () => void makeBackup() },
    { label: t("bp.menu"), run: () => void autoBackupSettings() },
    { label: t("m.restore"), run: () => void restoreBackup() },
    ...(isTauri() ? [{ label: t("mt.menu"), run: () => void openMaintenance() }] : []),
  ],
  view: () => [
    ...([["all", "m.viewAll"], ["unread", "m.viewUnread"], ["flagged", "m.viewFlagged"], ["parked", "m.viewParked"]] as const).map(([f, n]): MenuItem => ({
      label: t(n), hint: state.filter === f ? "✓" : "", run: () => { state.filter = f; void restartList(); },
    })),
    { sep: true, label: "" },
    { label: t("th.menu"), hint: threadView ? "✓" : "", run: () => setThreadView(!threadView) },
    { label: t("th.expandAll"), hint: "→", disabled: !threadView, run: () => foldAll(true) },
    { label: t("th.collapseAll"), hint: "←", disabled: !threadView, run: () => foldAll(false) },
    { sep: true, label: "" },
    { label: t("m.themes"), items: () => THEMES.map((id): MenuItem => ({
      label: t(`theme.${id}`), hint: currentTheme() === id ? "✓" : "", run: () => setTheme(id),
      preview: () => previewTheme(id), endPreview: () => previewTheme(null),
    })) },
    { label: t("m.transparency"), items: () => TRANSPARENCY_LEVELS.map((n): MenuItem => ({
      label: `${n}%`, hint: currentTransparency() === n ? "✓" : "", run: () => setTransparency(n),
      preview: () => previewTransparency(n), endPreview: () => previewTransparency(null),
    })) },
    { sep: true, label: "" },
    { label: t("m.zoomIn"), hint: "⌘+", disabled: currentZoom() === 175, run: () => void setZoom(stepZoom(currentZoom(), 1)) },
    { label: t("m.zoomOut"), hint: "⌘−", disabled: currentZoom() === 100, run: () => void setZoom(stepZoom(currentZoom(), -1)) },
    { sep: true, label: "" },
    { label: t("m.showHtml"), hint: readerFormat === "html" ? "✓" : "", run: () => setReaderFormat("html") },
    { label: t("m.showText"), hint: readerFormat === "text" ? "✓" : "", run: () => setReaderFormat("text") },
    { sep: true, label: "" },
    { label: t("tab.mail"), run: () => switchTab("mail") },
  ],
  options: () => [
    { label: t("m.security"), run: () => switchTab("security") },
    { label: t("sk.menu"), run: () => openShortcuts(showKeys) },
    { label: t("tc.menu"), run: () => openToolbarSettings(showKeys) },
    { label: t("m.advanced"), run: () => openAdvanced() },
    { sep: true, label: "" },
    ...LANGS.map((l): MenuItem => ({ label: t("m.language", { name: LANG_NAMES[l] }), hint: lang() === l ? "✓" : "", run: () => setLang(l) })),
  ],
  help: () => [
    { label: t("m.checkUpdates"), run: () => void checkForUpdates() },
    ...(composerWindows.available() ? [{ label: t("cw.always"), hint: ownWindow() ? "✓" : "", run: () => setOwnWindow(!ownWindow()) }] : []),
    { label: t("m.autoUpdates"), hint: autoCheckEnabled() ? "✓" : "", run: () => setAutoCheck(!autoCheckEnabled()) },
    { sep: true, label: "" },
    { label: t("m.privacy"), run: openPrivacyPolicy },
    { label: t("m.about"), run: openAbout },
  ],
});

let version = "";
void appVersion().then((v) => { version = v; });
function openAbout(): void { showAbout(version, runtimeName()); }
// The logo at the left end of the menu bar opens the same window as Help → About.
$("btn-about").addEventListener("click", openAbout);
// A quiet check a few seconds after start: the window opens only when a newer version exists.
if (autoCheckEnabled() && !alone) setTimeout(() => void checkForUpdates(true), 5000);

// ---------- backup and restore (Tools menu, as in The Bat!) ----------

function backupStatus(text: string): void { $("import-status").textContent = text; }
const errorText = (e: unknown) => String(e instanceof Error ? e.message : e);

/** Shortest backup password accepted (the key is derived with PBKDF2, but short ones are guessable). */
const MIN_BACKUP_PASSWORD = 8;

/** Asks for the new backup's password; "" means no encryption (after a warning), null cancels. */
async function askBackupPassword(): Promise<string | null> {
  const v = await formDialog({
    title: t("bk.passTitle"),
    note: t("bk.passNote"),
    fields: [
      { id: "pass", label: t("bk.pass"), type: "password" },
      { id: "again", label: t("bk.passAgain"), type: "password" },
    ],
    submit: t("bk.save"),
    check: (v) => {
      const pass = String(v.pass);
      if (pass !== String(v.again)) return t("bk.passMismatch");
      if (pass && pass.length < MIN_BACKUP_PASSWORD) return t("bk.passShort", { n: MIN_BACKUP_PASSWORD });
      return null;
    },
  });
  if (!v) return null;
  const pass = String(v.pass);
  if (!pass && !await confirmed(t("bk.noPassConfirm"))) return null;
  return pass;
}

async function makeBackup(): Promise<void> {
  try {
    const password = await askBackupPassword();
    if (password === null) return;
    backupStatus(t("bk.creating"));
    const path = await backups.create(backupFileName(new Date()), collectSettings(localStorage), password);
    backupStatus(path ? t("bk.created", { path }) : "");
  } catch (e) {
    backupStatus("");
    alert(t("bk.failed", { e: errorText(e) }));
  }
}

async function restoreBackup(): Promise<void> {
  if (await composerWindows.count()) { alert(t("cw.closeFirst")); return; }
  try {
    const picked = await backups.pick();
    if (!picked) return;
    let info = picked.info;
    let password = "";
    if (picked.encrypted) {
      const v = await formDialog({
        title: t("bk.unlockTitle"),
        note: t("bk.unlockNote"),
        fields: [{ id: "pass", label: t("bk.pass"), type: "password" }],
        submit: t("bk.unlock"),
        check: async (v) => {
          try {
            info = await backups.inspect(picked.path, String(v.pass));
            return null;
          } catch (e) {
            return errorText(e) === BACKUP_WRONG_PASSWORD ? t("bk.wrongPass") : errorText(e);
          }
        },
      });
      if (!v) return;
      password = String(v.pass);
    }
    if (!info) return;
    const date = new Date(info.created_at * 1000).toLocaleString(locale());
    if (!await confirmed(t("bk.confirm", { date, version: info.app_version || "?", accounts: info.accounts, messages: info.messages, contacts: info.contacts }))) return;
    backupStatus(t("bk.restoring"));
    const restored = await backups.restore(picked.path, password);
    const { disabled } = applyRestoredSettings(localStorage, restored.ui_settings);
    alert(t("bk.restored") + (disabled.length ? "\n\n" + t("bk.filtersOff", { names: disabled.join(", ") }) : ""));
    // Settings are read at start-up, so the window starts afresh on the restored data.
    location.reload();
  } catch (e) {
    backupStatus("");
    alert(t("bk.failed", { e: errorText(e) }));
  }
}

// ---------- Gmail account tab ----------

function gmStatus(text: string, bad = false): void {
  const el = $("gm-status");
  el.textContent = text;
  el.className = bad ? "text-red-400" : "text-slate-500";
}

$("gm-mark-seen").addEventListener("change", (e) => {
  const box = e.target as HTMLInputElement;
  void gmail.setMarkSeen(box.checked).catch((err: unknown) => {
    box.checked = !box.checked;
    gmStatus(String(err instanceof Error ? err.message : err), true);
  });
});

async function renderAccounts(): Promise<void> {
  const st = await gmail.status();
  input("gm-client-id").value = st.client_id;
  input("gm-client-secret").value = "";
  input("gm-client-secret").placeholder = st.has_secret ? t("acc.secretSaved") : t("acc.secretOptional");
  input("gm-mark-seen").checked = st.mark_seen_on_server;
  gmStatus(st.connected ? t("acc.connectedAs", { email: st.email }) : t("acc.notConnected"));
  const accounts = await backend.listAccounts();
  const imap = new Set((await mailAccounts.list()).map((a) => a.email.toLowerCase()));
  $("acc-list").innerHTML = accounts.length
    ? accounts.map((a) => html`<li class="flex items-center gap-2 bg-white border border-slate-200 rounded px-2 py-1.5">
        ${logoOf(accountLogos, a.email) ? html`<img src="${logoOf(accountLogos, a.email)}" alt="" class="w-7 h-7 avatar object-cover shrink-0" />` : ""}
        <span class="flex-1 truncate mono">${a.email}</span>
        ${a.email === DEMO_EMAIL ? html`<span class="text-slate-400">${t("acc.demo")}</span>` : ""}
        ${imap.has(a.email.toLowerCase()) ? html`<span class="text-slate-400">IMAP</span><button data-edit-account="${a.email}" class="px-2 py-0.5 rounded border border-slate-300 hover:bg-slate-100">${t("ma.edit")}</button>` : ""}
        <button data-logo-account="${a.email}" title="${t("acc.logoHint")}" class="px-2 py-0.5 rounded border border-slate-300 hover:bg-slate-100">${t("acc.logoPick")}</button>
        ${logoOf(accountLogos, a.email) ? html`<button data-logo-clear="${a.email}" class="px-2 py-0.5 rounded border border-slate-300 hover:bg-slate-100">${t("acc.logoClear")}</button>` : ""}
        <button data-delete-account="${a.id}" class="px-2 py-0.5 rounded border border-red-300 text-red-700 hover:bg-red-50">${t("acc.delete")}</button>
      </li>`.value).join("")
    : html`<li class="text-slate-500">${t("acc.none")}</li>`.value;
}

$("acc-list").addEventListener("click", (e) => {
  const id = (e.target as HTMLElement).closest<HTMLElement>("[data-delete-account]")?.dataset.deleteAccount;
  if (id) void deleteAccount(Number(id));
  const edit = (e.target as HTMLElement).closest<HTMLElement>("[data-edit-account]")?.dataset.editAccount;
  if (edit) void openAccountWizard(edit);
  const logo = (e.target as HTMLElement).closest<HTMLElement>("[data-logo-account]")?.dataset.logoAccount;
  if (logo) { logoAccount = logo; input("acc-logo-file").click(); }
  const clear = (e.target as HTMLElement).closest<HTMLElement>("[data-logo-clear]")?.dataset.logoClear;
  if (clear) { setAccountLogo(clear, ""); void renderAccounts(); }
});

/** Account whose logo is being picked. */
let logoAccount = "";
input("acc-logo-file").addEventListener("change", () => {
  void (async () => {
    const file = input("acc-logo-file").files?.[0];
    const email = logoAccount;
    input("acc-logo-file").value = "";
    if (!file || !email) return;
    try {
      setAccountLogo(email, await shrinkPhoto(file, true));
      await renderAccounts();
    } catch (e) { alert(errorText(e)); }
  })();
});

/** Runs a slow Gmail action with the buttons disabled and any error shown in the status line. */
async function gmailAction(busy: string, run: () => Promise<string>): Promise<void> {
  const buttons = ["gm-save", "gm-connect", "gm-sync", "gm-disconnect"].map((id) => $<HTMLButtonElement>(id));
  buttons.forEach((b) => (b.disabled = true));
  gmStatus(busy);
  try {
    gmStatus(await run());
  } catch (e) {
    gmStatus(String(e instanceof Error ? e.message : e), true);
  } finally {
    buttons.forEach((b) => (b.disabled = false));
  }
}

const saveGmailSettings = () => gmail.saveSettings(input("gm-client-id").value, input("gm-client-secret").value, false);

$("gm-save").addEventListener("click", () => void gmailAction(t("acc.saving"), async () => {
  await saveGmailSettings();
  await renderAccounts();
  return t("acc.saved");
}));
$("gm-connect").addEventListener("click", () => void gmailAction(t("acc.waiting"), async () => {
  await saveGmailSettings();
  const email = await gmail.connect();
  await renderFolders();
  const account = (await backend.listAccounts()).find((a) => a.email.toLowerCase() === email.toLowerCase());
  if (account) {
    await backend.setActiveAccount(account.id);
    input("sidebar-alias").value = "__gmail_account";
    input("comp-from").value = "__gmail_account";
    await updateComposerPreview();
    await selectLabel("INBOX");
  }
  gmStatus(t("acc.connectedSync", { email }));
  return syncedText(await syncMail());
}));
const syncedText = (r: SyncSummary): string =>
  t("acc.syncDone", { folder: r.folder, added: r.added, refreshed: r.refreshed, skipped: r.skipped ? t("acc.syncSkipped", { n: r.skipped }) : "", marked: r.marked_seen ? t("acc.syncMarked", { n: r.marked_seen }) : "" });
$("gm-sync").addEventListener("click", () => void gmailAction(t("acc.syncing"), async () => syncedText(await syncMail())));
$("gm-disconnect").addEventListener("click", () => void gmailAction(t("acc.disconnecting"), async () => {
  await gmail.disconnect();
  return t("acc.disconnected");
}));

// ---------- getting new mail (toolbar, F2, Account menu, periodic check) ----------

/** One Gmail sync at a time, then the tree and list are redrawn (the selection is kept). */
const syncMail = singleFlight(async () => {
  let r: SyncSummary;
  try {
    r = await gmail.sync();
  } finally {
    // Also after an error: mail downloaded before it is kept.
    await renderFolders();
    await refreshList();
  }
  if (r.added > 0) {
    mailStatus(t("mc.new", { n: r.added, time: clock() }));
    await sortingEvent("incoming");
  }
  if (r.more) getOlderMail();
  return r;
});

/** The first download of a large mailbox goes on in further checks, each looking for new mail first. */
let olderMail: ReturnType<typeof setTimeout> | undefined;
function getOlderMail(): void {
  clearTimeout(olderMail);
  olderMail = setTimeout(() => void getNewMail(true), 500);
}

const clock = () => new Date().toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
function mailStatus(text: string, bad = false): void {
  const el = $("mailcheck-status");
  lastNews = { text, bad };
  if (alone) $("comp-status").textContent = text;
  el.textContent = text;
  el.title = text;
  el.className = `text-[11px] truncate ml-2 ${bad ? "text-red-400" : "text-slate-500"}`;
}

/** Every account at once (Gmail and IMAP), one run at a time; the tree and list are redrawn. */
const syncAllMail = singleFlight(async () => {
  const r = await mailAccounts.syncAll();
  await renderFolders();
  await refreshList();
  return r;
});

/** `quiet`: the periodic check says nothing when there is no account and shows only new mail or errors. */
async function getNewMail(quiet = false): Promise<void> {
  const btn = $<HTMLButtonElement>("btn-get-mail");
  btn.disabled = true;
  if (!quiet) mailStatus(t("mc.checking"));
  try {
    const results = await syncAllMail();
    if (!results.length) {
      if (!quiet) mailStatus(t("mc.notConnected"), true);
      return;
    }
    const { added, errors } = summarize(results);
    const big = results.reduce((n, r) => n + (r.too_big ?? 0), 0);
    // After an error the next periodic check goes on instead.
    const more = results.some((r) => r.more && !r.error);
    if (more) getOlderMail();
    if (errors.length) mailStatus(t("mc.error", { msg: errors.join("; ") }), true);
    else if (more) { /* the progress of the download stays shown */ }
    else if (added > 0 || !quiet) {
      mailStatus([added > 0 ? t("mc.new", { n: added, time: clock() }) : t("mc.none", { time: clock() }), big ? t("mc.tooBig", { n: big }) : ""].filter(Boolean).join(" "));
    }
    // New mail goes through the incoming and outgoing filters (each message once).
    if (added > 0) await sortingEvent("incoming");
    // After the filters, so mail they filed or marked read is not announced.
    await announceNewMail();
  } catch (e) {
    mailStatus(t("mc.error", { msg: String(e instanceof Error ? e.message : e) }), true);
  } finally {
    btn.disabled = false;
  }
}

/** The first download of an account takes a while: show how far it is and the mail so far. */
const showDownloaded = singleFlight(async () => {
  await renderFolders();
  await refreshList();
  await new Promise((r) => setTimeout(r, 15_000));
});
if (isTauri() && !alone) {
  void listen<{ email: string; done: number; total: number }>("download-progress", ({ payload: { email, done, total } }) => {
    const text = t("mc.progress", { email, done, total });
    mailStatus(text);
    if ($<HTMLButtonElement>("gm-sync").disabled) gmStatus(text);
    void showDownloaded();
  });
}

/** macOS notification about new mail in the Inbox; not while StormBox is the window in use. */
async function announceNewMail(): Promise<void> {
  try {
    const arrivals = await notifier.takeArrivals();
    if (document.hasFocus()) return;
    const text = notificationText(arrivals, notifySettings.mode, { count: (n) => t("nt.new", { n }), noSubject: t("comp.noSubject") });
    if (text) await notifier.show(text, notifySettings.sound);
  } catch (e) { console.warn("notification", e); }
}

function renderNotifySettings(): void {
  $<HTMLSelectElement>("notify-mode").value = notifySettings.mode;
  input("notify-sound").checked = notifySettings.sound;
  input("notify-badge").checked = notifySettings.badge;
}
for (const id of ["notify-mode", "notify-sound", "notify-badge"]) {
  $(id).addEventListener("change", () => {
    notifySettings = { mode: $<HTMLSelectElement>("notify-mode").value as NotifyMode, sound: input("notify-sound").checked, badge: input("notify-badge").checked };
    saveNotify(notifySettings);
    void notifier.badge(notifySettings.badge).catch(() => undefined);
  });
}
renderNotifySettings();

$("btn-get-mail").addEventListener("click", () => void getNewMail());

const mailTimer = new Scheduler(() => void getNewMail(true));
function renderIntervalSelect(): void {
  const sel = $<HTMLSelectElement>("gm-interval");
  sel.innerHTML = INTERVALS.map((n) => html`<option value="${String(n)}">${n === 0 ? t("acc.intervalOff") : t("acc.intervalMin", { n })}</option>`.value).join("");
  sel.value = String(checkInterval());
}
$<HTMLSelectElement>("gm-interval").addEventListener("change", (e) => {
  setCheckInterval(Number((e.target as HTMLSelectElement).value));
  mailTimer.restart(checkInterval());
  input("gm-instant").checked = instantMail();
  void mailAccounts.setInstant(instantMail());
});
renderIntervalSelect();
if (!alone) mailTimer.restart(checkInterval());

// ----- new mail at once (IMAP IDLE) -----

const INSTANT_KEY = "batmail.instantMail";
/** On, unless the user turned it off or checks mail only by hand. */
const instantMail = (): boolean => { const v = localStorage.getItem(INSTANT_KEY); return v === null ? checkInterval() > 0 : v === "1"; };
input("gm-instant").checked = instantMail();
input("gm-instant").addEventListener("change", () => {
  localStorage.setItem(INSTANT_KEY, input("gm-instant").checked ? "1" : "0");
  void mailAccounts.setInstant(instantMail());
});
if (!alone) void mailAccounts.setInstant(instantMail());

let arrivals = 0;
/** Mail that comes (or is sent) during a check is fetched by one more check after it. */
async function mailArrived(): Promise<void> {
  if (++arrivals > 1) return;
  try {
    // One already running may have passed the folder with the new message.
    await syncAllMail.running()?.catch(() => undefined);
    for (let seen = 0; seen < arrivals;) {
      seen = arrivals;
      await getNewMail(true);
    }
  } finally { arrivals = 0; }
}
if (isTauri() && !alone) void listen("mail-arrived", () => void mailArrived());

if (!alone) {
  void loadReminders().then(renderFolders).then(clockTick);
  setInterval(() => void clockTick().then(lockWhenIdle), 30_000);
  // Sent, saved or discarded in a composer window.
  composerWindows.onNews((news) => {
    if (news.text) mailStatus(news.text, news.bad);
    void Promise.all([renderFolders(), refreshList()]);
  });
}
// Like The Bat!'s "check mail at startup": a quiet check shortly after the window opens.
if (!alone) setTimeout(() => void getNewMail(true), 3000);

// ---------- Account > New… (IMAP/SMTP accounts with a password) ----------

/** Address of the account shown in the tree when it is an IMAP account, else null. */
async function activeImapEmail(): Promise<string | null> {
  const id = await backend.activeAccount();
  const email = (await backend.listAccounts()).find((a) => a.id === id)?.email.toLowerCase();
  return (await mailAccounts.list()).find((a) => a.email.toLowerCase() === email)?.email ?? null;
}

const wizard = { editing: null as string | null, lastDomain: "", busy: false };
const sel = (id: string) => $<HTMLSelectElement>(id);

function wizardStatus(text: string, bad = false): void {
  const el = $("ma-status");
  el.textContent = text;
  el.className = `whitespace-pre-line ${bad ? "text-red-600" : "text-slate-500"}`;
}

function readWizard(): MailAccount {
  const port = (id: string) => {
    const p = parsePort(input(id).value);
    if (!p) throw new Error(t("ma.badPort"));
    return p;
  };
  const max = input("ma-max-mb").value.trim() || "0";
  if (!/^\d{1,4}$/.test(max) || Number(max) > 1000) throw new Error(t("ma.badMax"));
  return {
    max_mb: Number(max),
    email: input("ma-email").value.trim(),
    name: input("ma-name").value.trim(),
    username: input("ma-username").value.trim(),
    imap_host: input("ma-imap-host").value.trim(),
    imap_port: port("ma-imap-port"),
    imap_security: sel("ma-imap-security").value as Security,
    smtp_host: input("ma-smtp-host").value.trim(),
    smtp_port: port("ma-smtp-port"),
    smtp_security: sel("ma-smtp-security").value as Security,
    incoming: sel("ma-incoming").value as Incoming,
  };
}

/** Shows which incoming protocol is chosen (POP3 note under the selector). */
function showIncoming(): void {
  const pop3 = sel("ma-incoming").value === "pop3";
  $("ma-pop3-note").classList.toggle("hidden", !pop3);
  $("ma-max-row").classList.toggle("hidden", !pop3);
  $("ma-max-row").classList.toggle("flex", pop3);
}

function fillServers(a: Pick<MailAccount, "imap_host" | "imap_port" | "imap_security" | "smtp_host" | "smtp_port" | "smtp_security">): void {
  input("ma-imap-host").value = a.imap_host;
  input("ma-imap-port").value = String(a.imap_port);
  sel("ma-imap-security").value = a.imap_security;
  input("ma-smtp-host").value = a.smtp_host;
  input("ma-smtp-port").value = String(a.smtp_port);
  sel("ma-smtp-security").value = a.smtp_security;
  sel("ma-incoming").value = "imap";
  showIncoming();
}

/** Fills the servers from the address, like The Bat!'s wizard, whenever the domain changes. */
async function applyPreset(): Promise<void> {
  const email = input("ma-email").value;
  const domain = domainOf(email);
  if (wizard.editing || !domain || domain === wizard.lastDomain) return;
  wizard.lastDomain = domain;
  const p = await mailAccounts.preset(email);
  if (!p || domainOf(input("ma-email").value) !== domain) return;
  fillServers(p);
  const notes = [p.provider ? t("ma.provider", { name: p.provider }) : "", p.note ? t(`ma.note.${p.note}` as Key) : ""].filter(Boolean);
  $("ma-note").textContent = notes.join(" ");
}

async function openAccountWizard(email?: string): Promise<void> {
  const existing = email ? (await mailAccounts.list()).find((a) => a.email.toLowerCase() === email.toLowerCase()) : undefined;
  wizard.editing = existing?.email ?? null;
  wizard.lastDomain = "";
  $<HTMLFormElement>("ma-form").reset();
  $("ma-title").textContent = existing ? t("ma.titleEdit", { email: existing.email }) : t("ma.titleNew");
  $("ma-note").textContent = isTauri() ? "" : t("ma.onlyApp");
  wizardStatus("");
  input("ma-email").readOnly = !!existing;
  input("ma-password").placeholder = existing?.has_password ? t("ma.passwordKeep") : "";
  if (existing) {
    input("ma-email").value = existing.email;
    input("ma-name").value = existing.name;
    input("ma-username").value = existing.username === existing.email ? "" : existing.username;
    fillServers(existing);
    sel("ma-incoming").value = existing.incoming ?? "imap";
    input("ma-max-mb").value = String(existing.max_mb ?? 0);
    showIncoming();
  } else {
    fillServers({ imap_host: "", imap_port: 993, imap_security: "tls", smtp_host: "", smtp_port: 465, smtp_security: "tls" });
  }
  $("ma-dialog").classList.remove("hidden");
  (existing ? input("ma-password") : input("ma-email")).focus();
}

function closeAccountWizard(): void {
  if (wizard.busy) return;
  $("ma-dialog").classList.add("hidden");
}

/** Runs a slow wizard step with its buttons disabled. */
async function wizardAction(busy: string, run: () => Promise<void>): Promise<void> {
  const buttons = ["ma-test", "ma-save", "ma-cancel"].map((id) => $<HTMLButtonElement>(id));
  buttons.forEach((b) => (b.disabled = true));
  wizard.busy = true;
  wizardStatus(busy);
  try {
    await run();
  } catch (e) {
    wizardStatus(String(e instanceof Error ? e.message : e), true);
  } finally {
    wizard.busy = false;
    buttons.forEach((b) => (b.disabled = false));
  }
}

input("ma-email").addEventListener("input", () => void applyPreset());
input("ma-email").addEventListener("change", () => void applyPreset());
for (const kind of ["imap", "smtp"] as const) {
  sel(`ma-${kind}-security`).addEventListener("change", () => {
    const port = input(`ma-${kind}-port`);
    const proto = kind === "imap" ? (sel("ma-incoming").value as Incoming) : kind;
    port.value = String(portForSecurity(proto, sel(`ma-${kind}-security`).value as Security, port.value));
  });
}
sel("ma-incoming").addEventListener("change", () => {
  const incoming = sel("ma-incoming").value as Incoming;
  const port = input("ma-imap-port");
  port.value = String(portForSecurity(incoming, sel("ma-imap-security").value as Security, port.value));
  input("ma-imap-host").value = hostForProtocol(incoming, input("ma-imap-host").value);
  showIncoming();
});
$("ma-cancel").addEventListener("click", closeAccountWizard);
$("ma-dialog").addEventListener("keydown", (e) => { if (e.key === "Escape") closeAccountWizard(); });
$("ma-new").addEventListener("click", () => void openAccountWizard());

$("ma-test").addEventListener("click", () => void wizardAction(t("ma.testing"), async () => {
  const r = await mailAccounts.test(readWizard(), input("ma-password").value);
  const lines = [
    sel("ma-incoming").value === "pop3"
      ? (r.imap_ok ? t("ma.pop3Ok", { n: r.imap }) : t("ma.pop3Bad", { e: r.imap }))
      : (r.imap_ok ? t("ma.imapOk", { n: r.imap }) : t("ma.imapBad", { e: r.imap })),
    r.smtp_ok ? t("ma.smtpOk") : t("ma.smtpBad", { e: r.smtp }),
  ];
  wizardStatus(lines.join("\n"), !(r.imap_ok && r.smtp_ok));
}));

$("ma-form").addEventListener("submit", (e) => {
  e.preventDefault();
  void wizardAction(t("ma.saving"), async () => {
    const account = readWizard();
    const wasNew = !wizard.editing;
    const id = await mailAccounts.save(account, input("ma-password").value);
    const saved = (await mailAccounts.list()).find((a) => a.email.toLowerCase() === account.email.toLowerCase());
    if (saved) addIdentity(aliasId(saved.email), saved.email, saved.name);
    wizard.busy = false;
    closeAccountWizard();
    if (state.activeTab === "accounts") await renderAccounts();
    if (wasNew) {
      await backend.setActiveAccount(id);
      await followAccount(id);
      await selectLabel("INBOX");
      mailStatus(t("ma.saved", { email: account.email }));
      await getNewMail();
    } else {
      await renderFolders();
      mailStatus(t("ma.updated", { email: account.email }));
    }
  });
});

// ---------- interface language ----------

applyStatic();
showKeys();
// Text built in code is redrawn in the new language; static text was already swapped by setLang.
onLangChange(() => {
  showKeys();
  $("comp-status").title = t("comp.engine", { name: runtimeName() });
  renderTable();
  renderReader();
  renderFilterList();
  if (state.activeTab === "contacts") void renderContacts();
  if (state.activeTab === "security") renderSecurity();
  if (state.activeTab === "accounts") void renderAccounts();
  renderIntervalSelect();
  if (editingContact !== null) $("contact-form-title").textContent = t("ct.formEdit");
  void renderFolders();
  void updateComposerPreview();
});
