// In-memory stand-in for the Rust store, used only when the UI runs in a plain browser (`npm run dev`).
// Same data as crates/batmail-core/src/demo.rs.
import type { DraftPayload, EncodedFile, StoredDraft } from "./drafts";
import { t } from "../i18n";
import type { ListView, AttachmentInfo, SavedContact, Contact, ContactGroup, ContactInput, DeliveryResult, DueReport, Reminder, SendDraft, LabelInfo, MessageRow, MessageSource, OutboxEntry, StoredMessage } from "./types";
import { emptyDetails } from "./contacts";
import type { Finder } from "./finder";
import { html } from "./html";
import { buildMime } from "./mime";

interface MockMessage extends StoredMessage { labels: string[] }

const ts = (s: string) => Math.floor(Date.parse(s) / 1000);
const m = (id: number, thr: number, rfc: string, refs: string[], subject: string, name: string, email: string,
  to: string[], cc: string[], date: string, body: string, labels: string[], seen: boolean, starred: boolean): MockMessage =>
  ({ id, account_id: 1, gm_thrid: thr, rfc_message_id: rfc, references: refs, subject, from_name: name, from_email: email, to, cc,
     date_ts: ts(date), body_text: body, body_html: null, has_attachments: false, seen, starred, labels });

const parked = new Set<number>();
const trashed = new Set<number>();
const messages: MockMessage[] = [
  m(1, 101, "<abc101@klient.pl>", [], "Zapytanie ofertowe — wdrożenie", "Anna Nowak", "anna.nowak@klient.pl", ["oferta@firma.pl"], ["marek.wisniewski@klient.pl"], "2026-12-19T14:20:00+01:00",
    "Dzień dobry,\n\nprosimy o przygotowanie wyceny wdrożenia na Q1 2027. Czy możemy umówić się na krótką rozmowę w przyszłym tygodniu?\n\nPozdrawiam,\nAnna Nowak", ["INBOX"], false, true),
  m(2, 102, "<inv102@ksiegowosc.pl>", [], "Faktura VAT 12/2026", "Biuro Rachunkowe", "faktury@ksiegowosc.pl", ["jan.kowalski@firma.pl"], [], "2026-12-19T11:05:00+01:00",
    "W załączeniu przesyłamy fakturę za grudzień. Termin płatności: 14 dni.", ["INBOX", "Faktury"], true, false),
  m(3, 103, "<int103@firma.pl>", [], "Status projektu wewnętrznego", "Piotr Zieliński", "piotr@firma.pl", ["jan.kowalski@firma.pl"], [], "2026-12-18T16:40:00+01:00",
    "Hej, wrzuciłem poprawki do repozytorium. Daj znać, czy wszystko buduje się lokalnie. <b>to nie jest pogrubienie</b>", ["INBOX"], true, false),
  m(4, 103, "<int103b@firma.pl>", ["<int103@firma.pl>"], "Re: Status projektu wewnętrznego", "Jan Kowalski", "jan.kowalski@firma.pl", ["piotr@firma.pl"], [], "2026-12-19T09:10:00+01:00",
    "Buduje się, dzięki. Jutro scalę gałąź.", ["INBOX"], false, false),
  m(5, 104, "<sent104@firma.pl>", [], "Oferta wstępna", "Jan Kowalski", "jan.kowalski@firma.pl", ["anna.nowak@klient.pl"], [], "2026-12-17T10:00:00+01:00",
    "Dzień dobry, przesyłam ofertę wstępną. Pozdrawiam, Jan Kowalski", ["SENT"], true, false),
  m(6, 105, "<news105@sklep.example>", [], "Nowości grudnia", "Sklep Przykład", "newsletter@sklep.example", ["jan.kowalski@firma.pl"], [], "2026-12-18T08:30:00+01:00",
    "Sklep Przykład: nowości grudnia. Rabat 20% na całą zimową kolekcję do końca roku. Zobacz ofertę: https://example.com/promocja", ["INBOX"], false, false),
];
// HTML newsletter (message 6), as DEMO_NEWSLETTER_HTML in demo.rs.
messages[5].body_html = `<!DOCTYPE html>
<html lang="pl"><head><meta charset="utf-8"><title>Nowości grudnia</title>
<style>.box{border:1px solid #d0d7de;border-radius:6px;padding:12px;font-family:Helvetica,sans-serif}
.btn{display:inline-block;background:#1f6feb;color:#fff;padding:6px 12px;border-radius:4px;text-decoration:none}</style>
<script>document.title = "skrypt zadziałał";</script></head>
<body><div class="box"><p><img src="cid:logo@sklep.example" alt="Logo sklepu" width="16" height="16"> <b>Sklep Przykład</b></p>
<h2 style="color:#1f6feb">Nowości grudnia</h2>
<p><img src="https://example.invalid/banner.png" alt="Baner promocji" width="300" height="80"></p>
<p>Rabat 20% na całą zimową kolekcję do końca roku.</p>
<p><a class="btn" href="https://example.com/promocja">Zobacz ofertę</a></p>
<p>Pytania? <a href="mailto:pomoc@sklep.example">pomoc@sklep.example</a></p>
<form action="https://example.invalid/login"><input name="haslo" placeholder="hasło"></form>
<p style="font-size:11px;color:#666">Nie chcesz newslettera? <a href="https://example.com/wypisz" onclick="alert(1)">Wypisz się</a></p></div>
<img src="https://example.invalid/open-tracker.gif" width="1" height="1" alt="">
</body></html>`;

// Attachments of the demo invoice (message 2), as in demo.rs.
const enc = (text: string) => new TextEncoder().encode(text);
const DEMO_INVOICE_HTML = `<!DOCTYPE html><html lang="pl"><head><meta charset="utf-8"><title>Faktura VAT 12/2026</title>
<style>body{font-family:-apple-system,Helvetica,sans-serif;color:#222;margin:24px}h1{font-size:20px}table{border-collapse:collapse;width:100%}td,th{border:1px solid #ccc;padding:6px 8px;text-align:left}th{background:#eef3f8}.sum{font-weight:bold;text-align:right}</style></head>
<body><h1>Faktura VAT nr 12/2026</h1><p>Sprzedawca: Biuro Rachunkowe, ul. Przykładowa 1, 00-001 Warszawa<br>Nabywca: Jan Kowalski, Firma</p>
<table><tr><th>Usługa</th><th>Ilość</th><th>Netto</th><th>VAT</th><th>Brutto</th></tr><tr><td>Obsługa księgowa — grudzień 2026</td><td>1</td><td>800,00 zł</td><td>23%</td><td>984,00 zł</td></tr>
<tr><td colspan="4" class="sum">Razem do zapłaty</td><td class="sum">984,00 zł</td></tr></table>
<p>Termin płatności: 14 dni. <img src="https://example.invalid/tracker.png" alt="(zdalny obrazek zablokowany)"></p>
<script>document.body.append("Ten skrypt nie powinien się wykonać w podglądzie.")</script></body></html>`;
const DEMO_PNG = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFklEQVR42mOwbvpGEmIY1TCqYfhqAACHB7MQtp/9lwAAAABJRU5ErkJggg=="), (c) => c.charCodeAt(0));
const attachmentFiles = new Map<number, { info: AttachmentInfo; message: number; data: Uint8Array | null }>([
  [1, { message: 2, info: { id: 1, filename: "Faktura_12_2026.html", content_type: "text/html; charset=UTF-8", size: 0, available: true, risky: false }, data: enc(DEMO_INVOICE_HTML) }],
  [2, { message: 2, info: { id: 2, filename: "uwagi.txt", content_type: "text/plain; charset=UTF-8", size: 0, available: true, risky: false }, data: enc("Uwagi do faktury 12/2026\n\n- płatność przelewem\n- w tytule podaj numer faktury\n") }],
  [3, { message: 2, info: { id: 3, filename: "logo.png", content_type: "image/png", size: 0, available: true, risky: false }, data: DEMO_PNG }],
  [4, { message: 6, info: { id: 4, filename: "logo.png", content_type: "image/png", size: 0, available: true, content_id: "logo@sklep.example", risky: false }, data: DEMO_PNG }],
]);
for (const a of attachmentFiles.values()) a.info.size = a.data?.length ?? 0;
messages[1].has_attachments = true;
messages[5].has_attachments = true;

/** Folders created in the preview (they may be empty). */
const extraFolders: string[] = [];
/** One message with everything the reader can show about it. */
Object.assign(messages[0], { priority: 1, receipt_to: messages[0].from_email, reply_to: ["Biuro <biuro@klient.pl>"] });

/** Samples of both states a message can wait in. */
const outboxRows: OutboxEntry[] = [
  { id: 1, subject: "Oferta dla Klienta X", to: ["zakupy@klient.pl"], status: "pending", error: "" },
  { id: 2, subject: "Re: Umowa", to: ["biuro@klient.pl", "jan@klient.pl"], status: "failed", error: "550 user unknown" },
];
const drafts = new Map<number, StoredDraft & { files: EncodedFile[] }>();
let draftSeq = 0;
/** Drafts of messages waiting to be sent, by outbox id. */
const heldDrafts = new Map<number, number>();
const reminders = new Map<number, { due_ts: number; note: string; notified: boolean }>();
const contacts: SavedContact[] = [];
let contactSeq = 0;
const groups: ContactGroup[] = [];
let groupSeq = 0;
const validEmail = (e: string) => /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(e);
let demoDeleted = false;
const fold = (s: string) => s.replace(/[łŁ]/g, "l").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

const matches = (x: MockMessage, label: string, q: string) =>
  (label === "TRASH" ? trashed.has(x.id) || x.labels.includes("TRASH") : !trashed.has(x.id)) &&
  (label === "TRASH" ? true : label === "STARRED" ? x.starred : label === "ALL" ? !x.labels.includes("SPAM") : label === "UNREAD" ? !x.seen : label === "PARKED" ? parked.has(x.id) : label === "ATTACHMENTS" ? x.has_attachments : x.labels.includes(label)) &&
  (!q || q.split(/\s+/).every((w) => fold(`${x.subject} ${x.from_name} ${x.from_email} ${x.body_text}`).includes(w)));

const snippet = (x: MockMessage) => x.body_text.split(/\s+/).join(" ").slice(0, 120);

/** A message sent later only waits in the browser preview. */
export async function scheduleMock(draft: SendDraft): Promise<DeliveryResult> {
  const id = Math.max(0, ...outboxRows.map((r) => r.id)) + 1;
  const d = drafts.get(draft.draft_id ?? -1);
  if (d) heldDrafts.set(id, d.id);
  outboxRows.push({ id, subject: draft.subject, to: [...draft.to, ...draft.cc, ...draft.bcc], status: "pending", error: "", send_at: draft.send_at, editable: !!d });
  return { id, status: "scheduled", error: "" };
}

/** Search over fields, simplified from crates/batmail-core/src/finder.rs. */
function found(x: MockMessage, f: Finder): boolean {
  const has = (text: string, words?: string) => !words || fold(words).split(/\s+/).every((w) => fold(text).includes(w));
  const size = new TextEncoder().encode(x.body_text).length;
  const party = f.party?.trim().toLowerCase();
  const addresses = [x.from_email, ...x.to, ...x.cc].map((a) => (/<([^>]+)>/.exec(a)?.[1] ?? a).toLowerCase());
  return (!party || addresses.some((a) => (/.@./.test(party) ? a === party : a.includes(party)))) && has([x.subject, x.from_name, x.from_email, x.body_text].join(" "), f.text) && has(`${x.from_name} ${x.from_email}`, f.from)
    && has([...x.to, ...x.cc].join(" "), f.to) && has(x.subject, f.subject) && has(x.body_text, f.body)
    && (!f.label || x.labels.includes(f.label)) && (f.account === undefined || f.account === x.account_id)
    && x.date_ts >= (f.since ?? 0) && x.date_ts < (f.until ?? Infinity) && size >= (f.min_size ?? 0) && size <= (f.max_size ?? Infinity)
    && (!f.attachments || x.has_attachments) && (!f.unread || !x.seen) && (!f.starred || x.starred) && (!f.reminder || reminders.has(x.id));
}

export const mockBackend = {
  async listMessages(label: string, query = "", view: ListView = { sort: "date", desc: true, only: "all", limit: 1000 }): Promise<MessageRow[]> {
    const q = fold(query.trim());
    const key = (x: MockMessage) => (view.sort === "date" ? x.date_ts : view.sort === "from" ? (x.from_name || x.from_email).toLowerCase() : x.subject.toLowerCase());
    const dir = view.desc ? -1 : 1;
    const found = messages
      .filter((x) => matches(x, label, q))
      .filter((x) => (view.only === "unread" ? !x.seen : view.only === "flagged" ? x.starred : view.only === "parked" ? parked.has(x.id) : true))
      .sort((a, b) => (key(a) < key(b) ? -dir : key(a) > key(b) ? dir : b.id - a.id));
    // Good enough for the preview: threads in the order of their first message in the list.
    const order = [...new Set(found.map((x) => x.gm_thrid))];
    const sorted = view.threads
      ? order.flatMap((thread) => found.filter((x) => x.gm_thrid === thread).sort((a, b) => a.date_ts - b.date_ts || a.id - b.id))
      : found;
    return sorted
      .slice(0, view.limit)
      .map((x) => ({
        id: x.id, account_id: 1, gm_thrid: x.gm_thrid, from_name: x.from_name, from_email: x.from_email, subject: x.subject,
        date_ts: x.date_ts, snippet: snippet(x), has_attachments: x.has_attachments, seen: x.seen, starred: x.starred, color: null,
        priority: x.priority ?? 0, parked: parked.has(x.id), trashed: trashed.has(x.id), size: new TextEncoder().encode(x.body_text).length,
      }));
  },
  async findMessages(finder: Finder, query: string, view: ListView): Promise<MessageRow[]> {
    const rows = await mockBackend.listMessages("ALL", query, { ...view, limit: 1e6 });
    return rows.filter((r) => found(messages.find((x) => x.id === r.id)!, finder)).slice(0, view.limit);
  },
  async countFound(finders: Finder[]): Promise<{ total: number; unread: number }[]> {
    return finders.map((f) => {
      const hits = messages.filter((x) => matches(x, "ALL", "") && found(x, f));
      return { total: hits.length, unread: hits.filter((x) => !x.seen).length };
    });
  },
  async listLabels(): Promise<LabelInfo[]> {
    const inTrash = messages.filter((x) => trashed.has(x.id) || x.labels.includes("TRASH"));
    const messagesShown = messages.filter((x) => !trashed.has(x.id));
    const labels = [...new Set(messagesShown.flatMap((x) => x.labels))].filter((l) => l !== "TRASH").sort();
    const starred = messagesShown.filter((x) => x.starred);
    return [
      ...labels.map((label) => {
        const ms = messagesShown.filter((x) => x.labels.includes(label));
        return { label, total: ms.length, unread: ms.filter((x) => !x.seen).length };
      }),
      ...extraFolders.filter((l) => !labels.includes(l)).map((label) => ({ label, total: 0, unread: 0 })),
      { label: "ALL", total: messagesShown.filter((x) => matches(x, "ALL", "")).length, unread: messagesShown.filter((x) => matches(x, "ALL", "") && !x.seen).length },
      { label: "STARRED", total: starred.length, unread: starred.filter((x) => !x.seen).length },
      { label: "UNREAD", total: messagesShown.filter((x) => !x.seen).length, unread: messagesShown.filter((x) => !x.seen).length },
      { label: "PARKED", total: messagesShown.filter((x) => parked.has(x.id)).length, unread: messagesShown.filter((x) => parked.has(x.id) && !x.seen).length },
      { label: "ATTACHMENTS", total: messagesShown.filter((x) => x.has_attachments).length, unread: messagesShown.filter((x) => x.has_attachments && !x.seen).length },
      { label: "TRASH", total: inTrash.length, unread: inTrash.filter((x) => !x.seen).length },
    ];
  },
  async getMessage(id: number): Promise<StoredMessage | null> { return messages.find((x) => x.id === id) ?? null; },
  async deleteLocalMessage(id: number): Promise<void> {
    const index = messages.findIndex((message) => message.id === id);
    if (index < 0) throw new Error(t("msg.notFound"));
    messages.splice(index, 1);
    parked.delete(id);
    trashed.delete(id);
    for (const [attachmentId, attachment] of attachmentFiles) {
      if (attachment.message === id) attachmentFiles.delete(attachmentId);
    }
  },
  async trashLocalMessage(id: number): Promise<void> {
    if (!messages.some((m) => m.id === id)) throw new Error(t("msg.notFound"));
    trashed.add(id);
  },
  async restoreFromTrash(id: number): Promise<void> { trashed.delete(id); },
  async emptyTrash(): Promise<number> {
    const ids = messages.filter((m) => trashed.has(m.id) || m.labels.includes("TRASH")).map((m) => m.id);
    for (const id of ids) await mockBackend.deleteLocalMessage(id);
    return ids.length;
  },
  async deleteMessagesOnServer(): Promise<never> {
    // The browser preview has no mail server; only local deletion exists here.
    throw new Error(t("msg.noServer"));
  },
  async listAttachments(id: number) {
    return { state: "ready", items: [...attachmentFiles.values()].filter((a) => a.message === id).map((a) => ({ ...a.info, available: !!a.data })) };
  },
  async attachmentBytes(id: number): Promise<Uint8Array> {
    const data = attachmentFiles.get(id)?.data;
    if (!data) throw new Error(t("att.unavailable"));
    return data;
  },
  async openAttachment(): Promise<void> { throw new Error(t("att.onlyApp")); },
  async saveAllAttachments(): Promise<number> { throw new Error(t("att.onlyApp")); },
  async deleteAttachment(id: number) { const a = attachmentFiles.get(id); if (a) a.data = null; },
  async saveAttachment(): Promise<boolean> { throw new Error(t("be.onlyAppGmail")); },
  async recoverAttachments(): Promise<void> { throw new Error(t("be.onlyAppGmail")); },
  async setMessagesSeen(ids: number[], seen: boolean) { for (const m of messages) if (ids.includes(m.id)) m.seen = seen; },
  async listAccounts() { return demoDeleted ? [] : [{ id: 1, email: "jan.kowalski@firma.pl", display_name: "Jan Kowalski" }]; },
  async activeAccount() { return demoDeleted ? 0 : 1; },
  async setActiveAccount() { /* a single demo account */ },
  async deleteAccount(id: number): Promise<number> {
    if (id === 1 && !demoDeleted) {
      demoDeleted = true;
      messages.length = 0;
      contacts.length = 0;
      groups.length = 0;
      outboxRows.length = 0;
      drafts.clear();
      parked.clear();
      trashed.clear();
    }
    return 0;
  },
  async setMessagesParked(ids: number[], value: boolean) { for (const id of ids) { if (value) parked.add(id); else parked.delete(id); } },
  async setMessagesStarred(ids: number[], starred: boolean) { for (const m of messages) if (ids.includes(m.id)) m.starred = starred; },
  async moveMessages(ids: number[], from: string, to: string): Promise<number> {
    let n = 0;
    for (const x of messages.filter((m) => ids.includes(m.id))) {
      if (from === to) continue;
      x.labels = [...x.labels.filter((l) => l !== from && l !== "INBOX" && l !== to), to];
      n++;
    }
    return n;
  },
  async markFolderRead(label: string): Promise<number> {
    const unread = messages.filter((x) => matches(x, label, "") && !x.seen);
    for (const x of unread) x.seen = true;
    return unread.length;
  },
  async createFolder(name: string): Promise<void> { extraFolders.push(name.trim()); },
  async renameFolder(label: string, name: string): Promise<string> {
    const renamed = (l: string) => (l === label ? name : l.startsWith(`${label}/`) ? name + l.slice(label.length) : l);
    for (const x of messages) x.labels = x.labels.map(renamed);
    extraFolders.splice(0, extraFolders.length, ...extraFolders.map(renamed));
    return "/";
  },
  async deleteFolder(label: string): Promise<void> {
    for (const x of messages) x.labels = x.labels.filter((l) => l !== label);
    const i = extraFolders.indexOf(label);
    if (i >= 0) extraFolders.splice(i, 1);
  },
  async folderMode() { return "local" as const; },
  async listDrafts(): Promise<StoredDraft[]> {
    return [...drafts.values()].filter((d) => ![...heldDrafts.values()].includes(d.id)).map(({ files: _, ...d }) => structuredClone(d)).sort((a, b) => b.updated_ts - a.updated_ts || b.id - a.id);
  },
  async saveDraft(id: number | null, payload: DraftPayload, files: EncodedFile[] | null): Promise<number> {
    const old = id === null ? undefined : drafts.get(id);
    if (id !== null && !old) throw new Error(t("dr.gone"));
    const key = id ?? ++draftSeq;
    drafts.set(key, { id: key, payload: structuredClone(payload), files: files ?? old?.files ?? [], updated_ts: Math.floor(Date.now() / 1000) });
    return key;
  },
  async draftFiles(id: number): Promise<EncodedFile[]> { return drafts.get(id)?.files ?? []; },
  async deleteDraft(id: number): Promise<void> { drafts.delete(id); },
  async outbox(): Promise<OutboxEntry[]> { return structuredClone(outboxRows); },
  async reopenQueued(id: number): Promise<number> {
    const at = outboxRows.findIndex((r) => r.id === id);
    const draft = [...drafts.values()].find((d) => d.id === heldDrafts.get(id));
    if (at < 0 || !draft) throw new Error(t("dr.gone"));
    outboxRows.splice(at, 1);
    heldDrafts.delete(id);
    return draft.id;
  },
  async sendDue(): Promise<DueReport> { return { sent: 0, failed: 0, errors: [] }; },
  async listReminders(): Promise<Reminder[]> {
    return [...reminders].flatMap(([id, r]) => {
      const m = messages.find((x) => x.id === id);
      return m ? [{ message_id: id, account_id: 1, from_name: m.from_name, from_email: m.from_email, subject: m.subject, ...r }] : [];
    }).sort((a, b) => a.due_ts - b.due_ts);
  },
  async setReminder(id: number, due: number | null, note: string): Promise<void> {
    if (due === null) reminders.delete(id); else reminders.set(id, { due_ts: due, note, notified: false });
  },
  async remindersNotified(): Promise<void> { for (const r of reminders.values()) if (r.due_ts <= Date.now() / 1000) r.notified = true; },
  async deleteQueued(id: number): Promise<void> {
    const at = outboxRows.findIndex((r) => r.id === id);
    if (at >= 0) outboxRows.splice(at, 1);
    const held = heldDrafts.get(id);
    if (held !== undefined) { drafts.delete(held); heldDrafts.delete(id); }
  },
  async redirect(): Promise<DeliveryResult> { throw new Error(t("be.onlyAppGmail")); },
  async answerReceipt(id: number, sender: { name: string; email: string } | null): Promise<DeliveryResult | null> {
    if (sender) throw new Error(t("be.onlyAppGmail"));
    const m = messages.find((x) => x.id === id);
    if (m) m.receipt_to = "";
    return null;
  },
  async print(_title: string): Promise<void> { window.print(); },
  async messageSource(id: number): Promise<MessageSource> {
    const m = messages.find((x) => x.id === id);
    if (!m) throw new Error("no such message");
    const text = buildMime({
      fromName: m.from_name, fromEmail: m.from_email, to: m.to.join(", "), cc: m.cc.join(", ") || undefined, subject: m.subject,
      bodyText: m.body_text, bodyHtml: html`<p>${m.body_text}</p>`.value, messageId: m.rfc_message_id, references: m.references, date: new Date(m.date_ts * 1000),
    });
    return { text, original: false, reason: "", size: text.length, truncated: false };
  },
  async suggestContacts(prefix: string, exclude: string[]): Promise<Contact[]> {
    const skip = new Set(exclude.map((e) => e.toLowerCase()));
    const byEmail = new Map<string, Contact>();
    for (const x of messages) {
      for (const [name, email] of [[x.from_name, x.from_email], ...x.to.map((e) => ["", e]), ...x.cc.map((e) => ["", e])]) {
        const key = email.toLowerCase();
        if (skip.has(key)) continue;
        const c = byEmail.get(key) ?? { name: "", email, count: 0, saved: false };
        c.count += 1;
        if (!c.name && name) c.name = name;
        byEmail.set(key, c);
      }
    }
    for (const c of contacts) {
      for (const email of [c.email, ...c.details.emails]) {
        const key = email.toLowerCase();
        if (skip.has(key)) continue;
        const m = byEmail.get(key) ?? { name: "", email, count: 0, saved: false };
        m.saved = true;
        if (c.name) m.name = c.name;
        byEmail.set(key, m);
      }
    }
    const q = fold(prefix.trim());
    return [...byEmail.values()]
      .filter((c) => !q || fold(`${c.name} ${c.email}`).split(/[^a-z0-9]+/).some((w) => w.startsWith(q)) || fold(c.email).includes(`@${q}`) || fold(c.email).startsWith(q))
      .sort((a, b) => Number(b.saved) - Number(a.saved) || b.count - a.count || a.email.localeCompare(b.email)).slice(0, 6);
  },
  async listContacts(): Promise<SavedContact[]> {
    return structuredClone([...contacts].sort((a, b) => a.name.localeCompare(b.name, "pl") || a.email.localeCompare(b.email)));
  },
  async saveContact(id: number | null, input: ContactInput): Promise<SavedContact> {
    const email = input.email.trim();
    if (!validEmail(email)) throw new Error(`niepoprawny adres e-mail: „${email}”`);
    const owner = (e: string) => contacts.find((c) => c.id !== id && [c.email, ...c.details.emails].some((x) => x.toLowerCase() === e.toLowerCase()));
    const seen = new Set([email.toLowerCase()]);
    const emails = input.details.emails.map((e) => e.trim()).filter((e) => e && !seen.has(e.toLowerCase()) && seen.add(e.toLowerCase()));
    const bad = emails.find((e) => !validEmail(e));
    if (bad) throw new Error(`niepoprawny adres e-mail: „${bad}”`);
    const taken = [email, ...emails].find((e) => owner(e));
    if (taken) throw new Error(`adres ${taken} ma już inny kontakt`);
    const value = {
      name: input.name.trim(), email, note: input.note.trim(), details: { ...emptyDetails(), ...input.details, emails },
      photo: input.photo, groups: input.groups.filter((g) => groups.some((x) => x.id === g)),
    };
    let c: SavedContact | undefined;
    if (id === null) {
      c = { id: ++contactSeq, ...value };
      contacts.push(c);
    } else {
      c = contacts.find((x) => x.id === id);
      if (!c) throw new Error("nie ma takiego kontaktu");
      Object.assign(c, value);
    }
    for (const g of groups) {
      g.members = g.members.filter((m) => m !== c.id);
      if (c.groups.includes(g.id)) g.members.push(c.id);
    }
    return structuredClone(c);
  },
  async listGroups(): Promise<ContactGroup[]> {
    return structuredClone([...groups].sort((a, b) => a.name.localeCompare(b.name, "pl")));
  },
  async saveGroup(id: number | null, name: string, note: string, hidden: boolean, members: number[] | null): Promise<ContactGroup> {
    name = name.trim();
    if (!name) throw new Error("podaj nazwę grupy");
    const dup = groups.find((g) => g.name.toLowerCase() === name.toLowerCase());
    if (dup && dup.id !== id) throw new Error(`grupa „${name}” już istnieje`);
    let g = id === null ? undefined : groups.find((x) => x.id === id);
    if (id !== null && !g) throw new Error("nie ma takiej grupy");
    if (!g) { g = { id: ++groupSeq, name, note: "", hidden, members: [] }; groups.push(g); }
    Object.assign(g, { name, note: note.trim(), hidden });
    if (members) g.members = members.filter((m) => contacts.some((c) => c.id === m));
    for (const c of contacts) {
      c.groups = c.groups.filter((x) => x !== g.id);
      if (g.members.includes(c.id)) c.groups.push(g.id);
    }
    return structuredClone(g);
  },
  async deleteGroup(id: number): Promise<void> {
    const i = groups.findIndex((g) => g.id === id);
    if (i >= 0) groups.splice(i, 1);
    for (const c of contacts) c.groups = c.groups.filter((g) => g !== id);
  },
  async deleteContact(id: number): Promise<void> {
    const i = contacts.findIndex((c) => c.id === id);
    if (i >= 0) contacts.splice(i, 1);
    for (const g of groups) g.members = g.members.filter((m) => m !== id);
  },
  async importMail(): Promise<never> { throw new Error(t("be.onlyAppImport")); },
  async checkPattern(pattern: string): Promise<string | null> {
    try { new RegExp(pattern); return null; } catch (e) { return String(e instanceof Error ? e.message : e); }
  },
  async runFilters(): Promise<never> { throw new Error(t("be.onlyAppFilters")); },
};
