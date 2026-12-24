/**
 * OpenPGP and S/MIME in the UI, as in The Bat!'s "Privacy" menu: sign/encrypt switches in the
 * composer, a security bar in the reader, the "Keys" tab and the passphrase prompt.
 * All cryptography runs in Rust (`crates/batmail-core/src/crypto`); passphrases are kept only
 * in the app's memory.
 */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { html, SafeHtml } from "./lib/html";
import { locale, t, type Key } from "./i18n";
import { confirmed } from "./lib/confirm";

export type Scheme = "pgp" | "smime";
export interface SecurityRequest { scheme: Scheme; sign: boolean; encrypt: boolean }
export interface KeyInfo {
  id: number; kind: Scheme; fingerprint: string; emails: string[]; label: string; algorithm: string;
  created_ts: number; expires_ts: number | null; can_sign: boolean; can_encrypt: boolean; revoked: boolean;
  has_secret: boolean; source: string;
}
export interface NeedsPassphrase { kind: Scheme; fingerprint: string; label: string }
interface Readiness { needs_passphrase: NeedsPassphrase | null; missing: string[]; error: string }
export interface SignatureReport {
  kind: Scheme; status: "valid" | "invalid" | "unknown_key" | "error"; signer: string; emails: string[];
  fingerprint: string; key_id: string; created_ts: number; trusted: boolean | null; sender_matches: boolean; detail: string;
}
interface OpenedAttachment { filename: string; content_type: string; size: number; content_base64: string }
export interface Opened {
  kind: string; encrypted: boolean; decrypted: boolean; signatures: SignatureReport[];
  needs_passphrase: NeedsPassphrase | null; error: string; body_text: string | null; body_html: string | null;
  attachments: OpenedAttachment[]; collected: number;
  /** Inline PGP had text outside the protected block; it is left out of body_text. */
  unprotected_text?: boolean;
}
interface ImportReport { added: number; updated: number; keys: string[] }
interface ImportOutcome { needs: "password" | "new_password" | null; report: ImportReport | null }

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const errorText = (e: unknown) => String(e instanceof Error ? e.message : e);
const shortFp = (fp: string) => fp.slice(-16).replace(/(.{4})(?=.)/g, "$1 ");
const schemeName = (s: string) => (s.startsWith("pgp") ? "OpenPGP" : "S/MIME");

// ---------- dialogs ----------

type Field =
  | { id: string; label: string; type: "text" | "email" | "password" | "date" | "number" | "datetime-local"; value?: string; autofocus?: boolean }
  | { id: string; label: string; type: "select"; options: [string, string][]; value?: string }
  | { id: string; label: string; type: "checkbox"; value?: boolean };

/** A small modal form; resolves to the values, or null when cancelled. `check` may reject them. */
export function formDialog(opts: {
  title: string; note?: string; fields: Field[]; submit: string;
  check?: (values: Record<string, string | boolean>) => Promise<string | null> | string | null;
}): Promise<Record<string, string | boolean> | null> {
  return new Promise((resolve) => {
    const overlay = document.createElement("div");
    overlay.id = "sec-dialog";
    overlay.className = "fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4";
    overlay.setAttribute("role", "dialog");
    overlay.setAttribute("aria-modal", "true");
    const form = document.createElement("form");
    // A long form is laid out in two columns.
    const wide = opts.fields.length > 8;
    form.className = `bg-white text-slate-800 rounded-lg shadow-xl w-full max-h-full overflow-y-auto p-4 text-xs ${wide ? "max-w-2xl grid grid-cols-2 gap-3" : "max-w-md space-y-3"}`;
    form.noValidate = true;
    const h = document.createElement("h2");
    h.className = "text-sm font-semibold text-slate-900 col-span-2";
    h.textContent = opts.title;
    form.append(h);
    if (opts.note) {
      const p = document.createElement("p");
      p.className = "text-slate-500 whitespace-pre-line col-span-2";
      p.textContent = opts.note;
      form.append(p);
    }
    const inputs = new Map<string, HTMLInputElement | HTMLSelectElement>();
    for (const f of opts.fields) {
      const label = document.createElement("label");
      if (f.type === "checkbox") {
        label.className = "flex items-center gap-2 text-slate-700";
        const box = document.createElement("input");
        box.type = "checkbox";
        box.checked = !!f.value;
        label.append(box, document.createTextNode(f.label));
        inputs.set(f.id, box);
      } else {
        label.className = "block text-slate-600";
        label.append(document.createTextNode(f.label));
        let control: HTMLInputElement | HTMLSelectElement;
        if (f.type === "select") {
          control = document.createElement("select");
          for (const [value, text] of f.options) control.add(new Option(text, value));
          if (f.value) control.value = f.value;
        } else {
          control = document.createElement("input");
          control.type = f.type;
          control.autocomplete = "off";
          control.spellcheck = false;
          control.setAttribute("autocapitalize", "off");
          control.setAttribute("autocorrect", "off");
          if (f.type === "number") control.min = "0";
          control.value = f.value ?? "";
        }
        control.className = "block w-full mt-0.5 bg-white border border-slate-300 rounded px-2 py-1";
        label.append(control);
        inputs.set(f.id, control);
      }
      form.append(label);
    }
    const status = document.createElement("p");
    status.className = "text-red-600 min-h-[1rem] whitespace-pre-line col-span-2";
    status.setAttribute("role", "status");
    const buttons = document.createElement("div");
    buttons.className = "flex justify-end gap-2 col-span-2";
    const cancel = Object.assign(document.createElement("button"), { type: "button", textContent: t("sec.cancel"), className: "px-3 py-1.5 rounded border border-slate-300 bg-white hover:bg-slate-100 font-medium" });
    const ok = Object.assign(document.createElement("button"), { type: "submit", textContent: opts.submit, className: "px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white font-medium" });
    buttons.append(cancel, ok);
    form.append(status, buttons);
    overlay.append(form);
    document.body.append(overlay);
    const values = () => Object.fromEntries([...inputs].map(([id, el]) => [id, el instanceof HTMLInputElement && el.type === "checkbox" ? el.checked : el.value]));
    const finish = (v: Record<string, string | boolean> | null) => {
      overlay.remove();
      document.removeEventListener("keydown", onKey, true);
      resolve(v);
    };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); finish(null); } };
    document.addEventListener("keydown", onKey, true);
    cancel.addEventListener("click", () => finish(null));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      ok.disabled = true;
      status.textContent = "";
      void Promise.resolve(opts.check?.(values()) ?? null).then((problem) => {
        if (problem) { status.textContent = problem; ok.disabled = false; return; }
        finish(values());
      }, (err) => { status.textContent = errorText(err); ok.disabled = false; });
    });
    const first = [...inputs.values()].find((el) => !(el instanceof HTMLInputElement && el.type === "checkbox"));
    (first ?? ok).focus();
  });
}

/** Asks for a key's passphrase and checks it in Rust; false when the user cancels. */
export async function askPassphrase(need: NeedsPassphrase): Promise<boolean> {
  const result = await formDialog({
    title: t(need.kind === "pgp" ? "sec.passTitlePgp" : "sec.passTitleSmime"),
    note: t("sec.passNote", { key: need.label, fp: shortFp(need.fingerprint) }),
    fields: [
      { id: "pass", label: t("sec.passphrase"), type: "password" },
      { id: "remember", label: t("sec.remember"), type: "checkbox" },
    ],
    submit: t("sec.unlock"),
    check: async (v) => {
      try {
        await invoke("crypto_unlock", { fingerprint: need.fingerprint, passphrase: String(v.pass), remember: !!v.remember });
        return null;
      } catch (e) {
        return errorText(e) === "Nieprawidłowe hasło" ? t("sec.wrongPass") : errorText(e);
      }
    },
  });
  return result !== null;
}

// ---------- composer ----------

/** The switches under the composer (null when no protection is chosen). */
export function composerSecurity(): SecurityRequest | null {
  const scheme = $<HTMLSelectElement>("comp-sec-scheme").value;
  const sign = $<HTMLInputElement>("comp-sec-sign").checked;
  const encrypt = $<HTMLInputElement>("comp-sec-encrypt").checked;
  if ((scheme !== "pgp" && scheme !== "smime") || !(sign || encrypt)) return null;
  return { scheme, sign, encrypt };
}

function syncComposerControls(): void {
  const off = $<HTMLSelectElement>("comp-sec-scheme").value === "";
  for (const id of ["comp-sec-sign", "comp-sec-encrypt"]) $<HTMLInputElement>(id).disabled = off;
  $("comp-sec-box").classList.toggle("opacity-60", off);
}

export function setComposerSecurity(req: SecurityRequest | null): void {
  $<HTMLSelectElement>("comp-sec-scheme").value = req?.scheme ?? "";
  $<HTMLInputElement>("comp-sec-sign").checked = req?.sign ?? false;
  $<HTMLInputElement>("comp-sec-encrypt").checked = req?.encrypt ?? false;
  syncComposerControls();
}

/** Replying to an encrypted message: encrypt the reply the same way (The Bat! does too). */
export function prefillForReply(parentId: number | null): void {
  const opened = parentId === null ? undefined : openedCache.get(parentId);
  if (opened?.encrypted) setComposerSecurity({ scheme: opened.kind.startsWith("pgp") ? "pgp" : "smime", sign: true, encrypt: true });
  else setComposerSecurity(null);
}

/** Makes sure the keys and passphrases are there before sending; throws with the reason. */
export async function ensureSendReady(req: SecurityRequest, from: string, to: string[]): Promise<void> {
  for (let attempt = 0; attempt < 4; attempt++) {
    const r = await invoke<Readiness>("crypto_readiness", { security: req, from, to });
    if (r.error) throw new Error(r.error);
    if (r.missing.length) throw new Error(t("sec.missingKeys", { list: r.missing.join(", "), scheme: schemeName(req.scheme) }));
    if (!r.needs_passphrase) return;
    if (!(await askPassphrase(r.needs_passphrase))) throw new Error(t("sec.cancelled"));
  }
  throw new Error(t("sec.cancelled"));
}

// ---------- reader ----------

const openedCache = new Map<number, Opened>();
let shownId: number | null = null;
let busy = false;
let rerender: () => void = () => {};

/** Text to show in place of the stored body (decrypted or opaque-signed content). */
export function decryptedBody(id: number | null | undefined): string | null {
  return id == null ? null : openedCache.get(id)?.body_text ?? null;
}

/** Was this message sent encrypted? (Known once it has been opened.) */
export const wasEncrypted = (id: number): boolean => openedCache.get(id)?.encrypted ?? false;

/** Forgets decrypted content of other messages (it is never written to disk). */
function forgetOthers(id: number): void {
  for (const k of [...openedCache.keys()]) if (k !== id) openedCache.delete(k);
}

/** Checks and, if possible, decrypts message `id`; the bar shows the result. */
export async function showMessageSecurity(id: number): Promise<void> {
  shownId = id;
  forgetOthers(id);
  renderBar();
  if (!isTauri()) return;
  try {
    const opened = await invoke<Opened | null>("crypto_open_message", { id });
    if (shownId !== id) return;
    if (opened) openedCache.set(id, opened); else openedCache.delete(id);
  } catch (e) {
    if (shownId !== id) return;
    openedCache.set(id, { kind: "", encrypted: false, decrypted: false, signatures: [], needs_passphrase: null, error: errorText(e), body_text: null, body_html: null, attachments: [], collected: 0 });
  }
  renderBar();
  rerender();
}

async function decryptShown(): Promise<void> {
  const id = shownId;
  const need = id === null ? null : openedCache.get(id)?.needs_passphrase;
  if (id === null || !need || busy) return;
  busy = true;
  try {
    if (await askPassphrase(need)) await showMessageSecurity(id);
  } finally {
    busy = false;
  }
}

function sigLine(s: SignatureReport): { tone: string; text: string } {
  const who = s.signer || s.emails[0] || "?";
  const fp = s.fingerprint ? ` · ${shortFp(s.fingerprint)}` : s.key_id ? ` · ID ${s.key_id}` : "";
  const when = s.created_ts ? ` · ${new Date(s.created_ts * 1000).toLocaleString(locale())}` : "";
  const detail = s.detail ? ` (${s.detail})` : "";
  switch (s.status) {
    case "valid":
      if (s.trusted === false || !s.sender_matches) return { tone: "warn", text: t("sec.sigValidWarn", { who }) + fp + when + detail };
      return { tone: "ok", text: t("sec.sigValid", { who }) + fp + when };
    case "invalid": return { tone: "bad", text: t("sec.sigInvalid", { who }) + fp + detail };
    case "unknown_key": return { tone: "info", text: t("sec.sigUnknown", { id: s.key_id || "?" }) };
    default: return { tone: "bad", text: t("sec.sigError") + detail };
  }
}

const TONES: Record<string, string> = {
  ok: "border-emerald-500/40 bg-emerald-500/10 text-emerald-600",
  warn: "border-amber-500/40 bg-amber-500/10 text-amber-600",
  bad: "border-red-500/40 bg-red-500/10 text-red-600",
  info: "border-slate-300 bg-slate-100 text-slate-600",
};

function renderBar(): void {
  const bar = $("reader-security");
  const o = shownId === null ? undefined : openedCache.get(shownId);
  if (!o) { bar.replaceChildren(); bar.classList.add("hidden"); return; }
  bar.classList.remove("hidden");
  const lines: string[] = [];
  const row = (tone: string, text: string, extra: SafeHtml | "" = "") =>
    lines.push(html`<div class="flex items-center gap-2 px-2 py-1 rounded border ${TONES[tone]}"><span class="flex-1 break-words">${text}</span>${extra}</div>`.value);
  if (o.encrypted) {
    if (o.decrypted) row("ok", t("sec.decrypted", { scheme: schemeName(o.kind) }));
    else if (o.needs_passphrase) row("info", t("sec.locked", { scheme: schemeName(o.kind), key: o.needs_passphrase.label }), html`<button id="sec-decrypt" class="att-tool">${t("sec.decrypt")}</button>`);
  }
  for (const s of o.signatures) {
    const { tone, text } = sigLine(s);
    row(tone, text, s.status === "unknown_key" ? html`<button data-sec-import class="att-tool">${t("sec.importKey")}</button>` : "");
  }
  if (o.unprotected_text) row("warn", t("sec.unprotected"));
  if (o.error) row("bad", t("sec.error", { e: o.error }));
  if (o.collected) row("info", t("sec.collected"));
  if (o.attachments.length) {
    lines.push(html`<div class="att-bar"><span class="text-slate-400 mr-1">🔓📎</span>${o.attachments.map((a, i) => html`
      <span class="att-chip" title="${a.filename} (${a.content_type})"><span class="att-name">${a.filename}</span>
        <button class="att-tool" data-sec-save="${i}">${t("att.save")}</button>
        ${isKeyFile(a) ? html`<button class="att-tool" data-sec-import-att="${i}">${t("sec.importKey")}</button>` : ""}
      </span>`)}</div>`.value);
  }
  bar.innerHTML = lines.join("");
}

const isKeyFile = (a: OpenedAttachment) =>
  a.content_type === "application/pgp-keys" || /\.(asc|pem|crt|cer)$/i.test(a.filename);

function decodeBase64(b64: string): string {
  const bin = atob(b64);
  return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
}

// ---------- keys tab ----------

let keysStatus = "";
let defaults: () => { name: string; email: string } = () => ({ name: "", email: "" });

function keysNote(text: string): void {
  keysStatus = text;
  const el = document.getElementById("keys-status");
  if (el) el.textContent = text;
}

async function finishImport(first: ImportOutcome | null): Promise<void> {
  let outcome = first;
  while (outcome?.needs) {
    const kind = outcome.needs;
    const v = await formDialog({
      title: t(kind === "password" ? "sec.pkcsTitle" : "sec.newPassTitle"),
      note: t(kind === "password" ? "sec.pkcsNote" : "sec.newPassNote"),
      fields: kind === "password"
        ? [{ id: "pass", label: t("sec.password"), type: "password" }]
        : [{ id: "pass", label: t("sec.passphrase"), type: "password" }, { id: "again", label: t("sec.passphraseAgain"), type: "password" }],
      submit: t("sec.import"),
      check: (x) => kind === "new_password" && x.pass !== x.again ? t("sec.passMismatch") : null,
    });
    if (!v) { keysNote(t("sec.importCancelled")); return; }
    try {
      outcome = await invoke<ImportOutcome>("crypto_import_pending", { password: String(v.pass) });
    } catch (e) {
      keysNote(t("sec.error", { e: errorText(e) }));
      if (kind !== "password") return;
    }
  }
  const r = outcome?.report;
  if (r) keysNote(t("sec.imported", { added: r.added, updated: r.updated, keys: r.keys.join(", ") }));
  await renderKeys();
}

async function importText(text: string): Promise<void> {
  try {
    await finishImport(await invoke<ImportOutcome>("crypto_import_text", { text }));
    if (shownId !== null) await showMessageSecurity(shownId);
  } catch (e) {
    keysNote(t("sec.error", { e: errorText(e) }));
    window.alert(t("sec.error", { e: errorText(e) }));
  }
}

/** Imports a key from a received attachment (context menu in the attachment bar). */
export async function importKeyFromAttachment(attachmentId: number): Promise<void> {
  try {
    await finishImport(await invoke<ImportOutcome>("crypto_import_attachment", { id: attachmentId }));
    window.alert(keysStatus);
    if (shownId !== null) await showMessageSecurity(shownId);
  } catch (e) {
    window.alert(t("sec.error", { e: errorText(e) }));
  }
}

async function generateKey(): Promise<void> {
  const d = defaults();
  const v = await formDialog({
    title: t("sec.genTitle"),
    note: t("sec.genNote"),
    fields: [
      { id: "name", label: t("sec.genName"), type: "text", value: d.name },
      { id: "email", label: t("sec.genEmail"), type: "email", value: d.email },
      { id: "algorithm", label: t("sec.genAlgo"), type: "select", options: [["rsa", t("sec.algoRsa")], ["ed25519", t("sec.algoEd")]], value: "rsa" },
      { id: "pass", label: t("sec.passphrase"), type: "password" },
      { id: "again", label: t("sec.passphraseAgain"), type: "password" },
    ],
    submit: t("sec.generate"),
    check: (x) => {
      if (!String(x.email).includes("@")) return t("sec.badEmail");
      if (String(x.pass).length < 8) return t("sec.passShort");
      if (x.pass !== x.again) return t("sec.passMismatch");
      return null;
    },
  });
  if (!v) return;
  keysNote(t("sec.generating"));
  try {
    const key = await invoke<KeyInfo>("crypto_generate_key", { name: String(v.name), email: String(v.email), passphrase: String(v.pass), algorithm: String(v.algorithm) });
    keysNote(t("sec.generated", { key: key.label, fp: shortFp(key.fingerprint) }));
  } catch (e) {
    keysNote(t("sec.error", { e: errorText(e) }));
  }
  await renderKeys();
}

const date = (ts: number | null) => (ts ? new Date(ts * 1000).toLocaleDateString(locale()) : "—");

function keyState(k: KeyInfo): { text: string; tone: string } {
  if (k.revoked) return { text: t("sec.stRevoked"), tone: "text-red-500" };
  if (k.expires_ts && k.expires_ts * 1000 < Date.now()) return { text: t("sec.stExpired"), tone: "text-red-500" };
  return { text: t("sec.stValid"), tone: "text-emerald-500" };
}

export async function renderKeys(): Promise<void> {
  const list = $("keys-list");
  if (!isTauri()) { list.innerHTML = html`<p class="p-4 text-slate-500">${t("sec.onlyApp")}</p>`.value; return; }
  let keys: KeyInfo[];
  try {
    keys = await invoke<KeyInfo[]>("crypto_list_keys");
  } catch (e) {
    list.innerHTML = html`<p class="p-4 text-red-600">${errorText(e)}</p>`.value;
    return;
  }
  const sourceKey = (s: string): Key => (s === "generated" ? "sec.srcGenerated" : s === "signature" ? "sec.srcSignature" : "sec.srcImport");
  list.innerHTML = keys.length ? html`<table class="w-full text-xs">
    <thead><tr class="text-left text-slate-500 border-b border-slate-200">
      <th class="py-1 pr-2">${t("sec.colType")}</th><th class="pr-2">${t("sec.colOwner")}</th><th class="pr-2">${t("sec.colFp")}</th>
      <th class="pr-2">${t("sec.colExpires")}</th><th class="pr-2">${t("sec.colState")}</th><th></th></tr></thead>
    <tbody>${keys.map((k) => { const st = keyState(k); return html`<tr class="border-b border-slate-100 align-top">
      <td class="py-1.5 pr-2 whitespace-nowrap">${k.kind === "pgp" ? "OpenPGP" : "S/MIME"}${k.has_secret ? html` <span title="${t("sec.hasSecret")}">🔑</span>` : ""}</td>
      <td class="pr-2"><div class="font-medium text-slate-800 break-all">${k.label}</div><div class="text-slate-500">${k.algorithm} · ${t(sourceKey(k.source))} · ${t("sec.created", { d: date(k.created_ts) })}</div></td>
      <td class="pr-2 mono text-[10px] break-all">${k.fingerprint.replace(/(.{4})(?=.)/g, "$1 ")}</td>
      <td class="pr-2 whitespace-nowrap">${date(k.expires_ts)}</td>
      <td class="pr-2 whitespace-nowrap ${st.tone}">${st.text}</td>
      <td class="whitespace-nowrap text-right space-x-1">
        <button class="att-tool" data-key-export="${k.id}">${t("sec.exportPublic")}</button>
        ${k.has_secret ? html`<button class="att-tool" data-key-export-secret="${k.id}">${t("sec.exportSecret")}</button>` : ""}
        <button class="att-tool text-red-500" data-key-delete="${k.id}" data-key-secret="${k.has_secret ? "1" : ""}" data-key-label="${k.label}">${t("sec.delete")}</button>
      </td></tr>`; })}</tbody></table>`.value
    : html`<p class="p-4 text-slate-500">${t("sec.noKeys")}</p>`.value;
}

/** Wires the composer switches, the reader bar and the Keys tab. */
export function initSecurity(opts: { rerenderReader: () => void; identity: () => { name: string; email: string } }): void {
  rerender = opts.rerenderReader;
  defaults = opts.identity;
  $("comp-sec-scheme").addEventListener("change", () => {
    if ($<HTMLSelectElement>("comp-sec-scheme").value && !$<HTMLInputElement>("comp-sec-sign").checked && !$<HTMLInputElement>("comp-sec-encrypt").checked) {
      $<HTMLInputElement>("comp-sec-sign").checked = true;
    }
    syncComposerControls();
  });
  syncComposerControls();
  $("reader-security").addEventListener("click", (e) => {
    const target = e.target as HTMLElement;
    const o = shownId === null ? undefined : openedCache.get(shownId);
    if (target.closest("#sec-decrypt")) void decryptShown();
    else if (target.closest("[data-sec-import]")) void pickImport();
    else if (o && target.closest("[data-sec-save]")) {
      const a = o.attachments[Number(target.closest<HTMLElement>("[data-sec-save]")!.dataset.secSave)];
      if (a) void invoke("save_decrypted_attachment", { filename: a.filename, contentBase64: a.content_base64 }).catch((err) => window.alert(errorText(err)));
    } else if (o && target.closest("[data-sec-import-att]")) {
      const a = o.attachments[Number(target.closest<HTMLElement>("[data-sec-import-att]")!.dataset.secImportAtt)];
      if (a) void importText(decodeBase64(a.content_base64));
    }
  });
  $("btn-key-generate").addEventListener("click", () => void generateKey());
  $("btn-key-import").addEventListener("click", () => void pickImport());
  $("btn-key-forget").addEventListener("click", () => {
    void invoke("crypto_forget_passphrases").then(() => keysNote(t("sec.forgotten")), (e) => keysNote(errorText(e)));
  });
  $("keys-list").addEventListener("click", async (e) => {
    const target = e.target as HTMLElement;
    const exp = target.closest<HTMLElement>("[data-key-export]");
    const expSecret = target.closest<HTMLElement>("[data-key-export-secret]");
    const del = target.closest<HTMLElement>("[data-key-delete]");
    if (exp) void invoke<boolean>("crypto_export_key", { id: Number(exp.dataset.keyExport), secret: false }).then((ok) => ok && keysNote(t("sec.exported")), (err) => keysNote(errorText(err)));
    if (expSecret && await confirmed(t("sec.exportSecretConfirm"))) {
      void invoke<boolean>("crypto_export_key", { id: Number(expSecret.dataset.keyExportSecret), secret: true }).then((ok) => ok && keysNote(t("sec.exported")), (err) => keysNote(errorText(err)));
    }
    if (del) {
      const label = del.dataset.keyLabel ?? "";
      const question = del.dataset.keySecret ? t("sec.deleteSecretConfirm", { key: label }) : t("sec.deleteConfirm", { key: label });
      if (await confirmed(question)) {
        void invoke("crypto_delete_key", { id: Number(del.dataset.keyDelete) }).then(() => { keysNote(t("sec.deleted")); return renderKeys(); }, (err) => keysNote(errorText(err)));
      }
    }
  });
  keysNote(keysStatus);
}

async function pickImport(): Promise<void> {
  if (!isTauri()) { window.alert(t("sec.onlyApp")); return; }
  try {
    const outcome = await invoke<ImportOutcome | null>("crypto_import_pick");
    if (!outcome) return;
    await finishImport(outcome);
    if (shownId !== null) await showMessageSecurity(shownId);
  } catch (e) {
    keysNote(t("sec.error", { e: errorText(e) }));
    if (document.getElementById("view-keys")?.classList.contains("hidden")) window.alert(t("sec.error", { e: errorText(e) }));
  }
}
