import "./styles.css";
import defaultConfig from "./lib/default-config.json";
import { resolveSignature, runtimeName } from "./lib/backend";
import { html } from "./lib/html";
import { buildMime, toBase64Url } from "./lib/mime";
import { db, type Message } from "./lib/mock-db";
import { domainOf, splitRecipients } from "./lib/signatures";
import type { ComposeAction, ResolvedSignature, SignatureConfig } from "./lib/types";

type Tab = "mail" | "rules" | "mime" | "sqlite";

let config: SignatureConfig = structuredClone(defaultConfig) as SignatureConfig;
const state = {
  activeTab: "mail" as Tab,
  activeLabel: "INBOX",
  selectedThreadId: "th_101" as string | null,
  action: "compose" as ComposeAction,
  /** Message the composer replies to / forwards. */
  parent: null as Message | null,
  mimeMode: "raw" as "raw" | "b64",
  resolved: null as ResolvedSignature | null,
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => {
  const el = document.getElementById(id);
  if (!el) throw new Error(`#${id} missing`);
  return el as T;
};
const input = (id: string) => $<HTMLInputElement>(id);

const stripDiacritics = (s: string) => s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
const ownEmails = () => new Set(Object.values(config.aliases).map((a) => a.email.toLowerCase()));
const lastMessageOf = (threadId: string | null) => db.messages.filter((m) => m.thread_id === threadId).at(-1) ?? null;
const emailOnly = (addr: string) => (addr.match(/<([^>]+)>/)?.[1] ?? addr).trim();

// ---------- composer ----------

let resolveSeq = 0;
async function updateComposerPreview(): Promise<void> {
  const seq = ++resolveSeq;
  const badge = $("matched-rule-badge");
  try {
    const res = await resolveSignature(config, {
      alias_id: input("comp-from").value,
      action: state.action,
      recipients: splitRecipients(input("comp-to").value),
    });
    if (seq !== resolveSeq) return; // a newer request already answered
    state.resolved = res;
    badge.textContent = res.rule_id ? `Reguła: ${res.rule_id} → ${res.signature_id}` : `Domyślna → ${res.signature_id}`;
    // Signature HTML comes from the user's own template; substituted values are escaped by the engine.
    $("comp-sig-preview").innerHTML = res.html;
  } catch (e) {
    if (seq !== resolveSeq) return;
    state.resolved = null;
    badge.textContent = `Błąd: ${String(e)}`;
    $("comp-sig-preview").textContent = "";
  }
  if (state.activeTab === "mime") renderMimeInspector();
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

const withPrefix = (prefix: string, subject: string) =>
  new RegExp(`^${prefix}:`, "i").test(subject) ? subject : `${prefix}: ${subject}`;

function startReply(all: boolean): void {
  const parent = lastMessageOf(state.selectedThreadId);
  if (!parent) return;
  state.parent = parent;
  const own = ownEmails();
  const recipients = [parent.from_email];
  if (all) {
    for (const a of [...parent.to, ...(parent.cc ?? [])]) {
      const e = emailOnly(a).toLowerCase();
      if (!own.has(e) && !recipients.some((r) => r.toLowerCase() === e)) recipients.push(emailOnly(a));
    }
  }
  input("comp-to").value = recipients.join(", ");
  input("comp-subject").value = withPrefix("Re", parent.subject);
  setAction(all ? "reply_all" : "reply");
}

function startForward(): void {
  const parent = lastMessageOf(state.selectedThreadId);
  if (!parent) return;
  state.parent = parent;
  input("comp-to").value = "";
  input("comp-subject").value = withPrefix("Fwd", parent.subject);
  setAction("forward");
}

function currentMime(): string {
  const res = state.resolved;
  const alias = config.aliases[input("comp-from").value];
  const body = input("comp-body").value.trim() || "Treść wiadomości...";
  const isReply = state.action === "reply" || state.action === "reply_all";
  const parent = isReply ? state.parent : null;
  return buildMime({
    fromName: alias?.name ?? "",
    fromEmail: alias?.email ?? "nieznany@localhost",
    to: input("comp-to").value.trim() || "odbiorca@example.com",
    subject: input("comp-subject").value.trim() || "(bez tematu)",
    bodyText: res ? `${body}\n\n-- \n${res.text}` : body,
    bodyHtml: html`<div>${body}</div>`.value.replace(/\n/g, "<br>") +
      (res ? `\n<div data-sig-id="${res.signature_id}">${res.html}</div>` : ""),
    inReplyTo: parent?.rfc_message_id,
    references: parent?.references,
  });
}

function renderMimeInspector(): void {
  const raw = currentMime();
  $("mime-output").textContent = state.mimeMode === "raw" ? raw : toBase64Url(raw);
}

function sendSimulated(): void {
  const res = state.resolved;
  const alias = config.aliases[input("comp-from").value];
  if (!alias) return;
  const to = input("comp-to").value.trim() || "odbiorca@example.com";
  const subject = input("comp-subject").value.trim() || "(bez tematu)";
  const body = input("comp-body").value.trim() || "(pusta wiadomość)";
  const now = Date.now();
  const tid = `th_${now}`, mid = `msg_${now}`;
  db.threads.unshift({ id: tid, subject_norm: subject, snippet: body.slice(0, 70), last_message_at: "Teraz", unread: false, starred: false, labels: ["SENT"] });
  db.messages.push({
    id: mid, thread_id: tid, rfc_message_id: `<${mid}@${alias.email.split("@")[1]}>`,
    from_name: alias.name, from_email: alias.email, to: splitRecipients(to), subject,
    body_text: res ? `${body}\n\n-- \n${res.text}` : body,
  });
  for (const r of splitRecipients(to)) {
    const email = emailOnly(r);
    db.message_recipients.push({ message_id: mid, kind: "to", email, domain: domainOf(email) ?? "" });
  }
  db.outbox_mutations.push({
    id: `out_${now}`, kind: "send_message", target_thread_id: tid,
    rule_applied: res?.rule_id ?? "default", payload_size_b64: toBase64Url(currentMime()).length,
  });
  $("comp-status").textContent = `Zapisano w Wysłanych i outbox_mutations (reguła: ${res?.rule_id ?? "domyślna"}).`;
  renderCounts();
  renderThreadList();
}

// ---------- lists & reader ----------

function renderCounts(): void {
  $("count-INBOX").textContent = String(db.threads.filter((t) => t.labels.includes("INBOX") && t.unread).length);
  $("count-STARRED").textContent = String(db.threads.filter((t) => t.starred).length);
  $("count-SENT").textContent = String(db.threads.filter((t) => t.labels.includes("SENT")).length);
}

function renderThreadList(): void {
  const q = stripDiacritics(input("search-input").value.trim());
  const container = $("thread-list");
  const filtered = db.threads.filter((t) => {
    if (state.activeLabel === "STARRED" ? !t.starred : !t.labels.includes(state.activeLabel)) return false;
    return !q || stripDiacritics(`${t.subject_norm} ${t.snippet}`).includes(q);
  });
  if (!filtered.length) {
    container.innerHTML = `<div class="p-4 text-xs text-slate-400 text-center">Brak wątków.</div>`;
    return;
  }
  container.innerHTML = filtered.map((t) => html`
    <div data-thread="${t.id}" class="p-3 cursor-pointer transition ${t.id === state.selectedThreadId ? "bg-blue-50 border-l-2 border-blue-600" : "hover:bg-slate-50"}">
      <div class="flex items-center justify-between gap-2">
        <span class="text-xs truncate ${t.unread ? "font-bold text-slate-900" : "font-medium text-slate-700"}">${t.subject_norm}</span>
        <span class="text-[10px] text-slate-400 shrink-0">${t.last_message_at}</span>
      </div>
      <div class="flex items-center justify-between mt-1 gap-2">
        <p class="text-[11px] text-slate-500 truncate">${t.snippet}</p>
        <button class="star-btn text-sm leading-none ${t.starred ? "text-amber-400" : "text-slate-300 hover:text-amber-400"}" data-star="${t.id}" aria-label="Gwiazdka">★</button>
      </div>
    </div>`.value).join("");
}

function renderReader(): void {
  const t = db.threads.find((x) => x.id === state.selectedThreadId);
  $("reader-empty").classList.toggle("hidden", !!t);
  $("reader-content").classList.toggle("hidden", !t);
  if (!t) return;
  $("reader-subject").textContent = t.subject_norm;
  const msgs = db.messages.filter((m) => m.thread_id === t.id);
  $("reader-meta").textContent = `Wątek ID: ${t.id} • Wiadomości: ${msgs.length}`;
  $("reader-messages").innerHTML = msgs.map((m) => html`
    <div class="p-3.5 rounded-lg border border-slate-200 bg-slate-50/60">
      <div class="flex items-center justify-between text-xs mb-2">
        <span class="font-semibold text-slate-800">${m.from_name} <span class="font-normal text-slate-500">&lt;${m.from_email}&gt;</span></span>
        <span class="mono text-[10px] text-slate-400">${m.rfc_message_id}</span>
      </div>
      <div class="text-xs text-slate-700 whitespace-pre-wrap leading-relaxed">${m.body_text}</div>
    </div>`.value).join("");
}

function renderSqlite(): void {
  const tables = Object.entries(db).map(([name, rows]) => html`
    <div class="bg-white border border-slate-200 rounded-lg overflow-hidden">
      <div class="px-3 py-2 bg-slate-100 border-b border-slate-200 flex items-center justify-between">
        <span class="mono text-xs font-semibold text-slate-800">${name}</span>
        <span class="text-[11px] text-slate-500">${rows.length} rekordów</span>
      </div>
      <pre class="p-3 text-[11px] mono text-slate-700 overflow-x-auto max-h-48">${JSON.stringify(rows, null, 2)}</pre>
    </div>`);
  $("sqlite-tables").innerHTML = html`${tables}`.value;
}

function switchTab(tab: Tab): void {
  state.activeTab = tab;
  (["mail", "rules", "mime", "sqlite"] as Tab[]).forEach((id) => $(`view-${id}`).classList.toggle("hidden", id !== tab));
  document.querySelectorAll<HTMLElement>(".tab-btn").forEach((btn) => {
    btn.className = btn.dataset.tab === tab
      ? "tab-btn px-3 py-1 rounded-md bg-white text-slate-900 shadow-sm"
      : "tab-btn px-3 py-1 rounded-md text-slate-600 hover:text-slate-900";
  });
  if (tab === "mime") renderMimeInspector();
  if (tab === "sqlite") renderSqlite();
  if (tab === "rules") $<HTMLTextAreaElement>("rules-editor").value = JSON.stringify(config, null, 2);
}

// ---------- wiring ----------

document.querySelectorAll<HTMLElement>(".tab-btn").forEach((btn) => btn.addEventListener("click", () => switchTab(btn.dataset.tab as Tab)));
document.querySelectorAll<HTMLElement>(".label-btn").forEach((btn) => btn.addEventListener("click", () => {
  state.activeLabel = btn.dataset.label ?? "INBOX";
  document.querySelectorAll<HTMLElement>(".label-btn").forEach((b) => {
    b.className = b === btn
      ? "label-btn w-full flex items-center justify-between px-2.5 py-1.5 rounded-md bg-blue-100/70 text-blue-900 font-medium"
      : "label-btn w-full flex items-center justify-between px-2.5 py-1.5 rounded-md text-slate-700 hover:bg-slate-200/60";
  });
  renderThreadList();
}));

$("thread-list").addEventListener("click", (e) => {
  const target = e.target as HTMLElement;
  const starId = target.closest<HTMLElement>("[data-star]")?.dataset.star;
  if (starId) {
    const t = db.threads.find((x) => x.id === starId);
    if (t) t.starred = !t.starred;
    renderCounts(); renderThreadList();
    return;
  }
  const id = target.closest<HTMLElement>("[data-thread]")?.dataset.thread;
  const t = db.threads.find((x) => x.id === id);
  if (!t) return;
  state.selectedThreadId = t.id;
  t.unread = false;
  renderCounts(); renderThreadList(); renderReader();
});

document.querySelectorAll<HTMLElement>(".action-pill").forEach((p) => p.addEventListener("click", () => setAction(p.dataset.action as ComposeAction)));
input("search-input").addEventListener("input", renderThreadList);
["comp-from", "comp-to", "comp-subject", "comp-body"].forEach((id) => $(id).addEventListener("input", () => void updateComposerPreview()));
$("sidebar-alias").addEventListener("change", (e) => {
  input("comp-from").value = (e.target as HTMLSelectElement).value;
  void updateComposerPreview();
});

$("btn-compose-new").addEventListener("click", () => {
  switchTab("mail");
  state.parent = null;
  input("comp-subject").value = "";
  setAction("compose");
  $("comp-body").focus();
});
$("btn-reply").addEventListener("click", () => startReply(false));
$("btn-reply-all").addEventListener("click", () => startReply(true));
$("btn-forward").addEventListener("click", startForward);

$("btn-inspect-mime").addEventListener("click", () => switchTab("mime"));
$("btn-mime-raw").addEventListener("click", () => { state.mimeMode = "raw"; renderMimeInspector(); });
$("btn-mime-b64").addEventListener("click", () => { state.mimeMode = "b64"; renderMimeInspector(); });
$("btn-copy-mime").addEventListener("click", () => void navigator.clipboard.writeText($("mime-output").textContent ?? ""));

$("btn-apply-rules").addEventListener("click", () => {
  const err = $("rules-error");
  try {
    const parsed = JSON.parse($<HTMLTextAreaElement>("rules-editor").value) as SignatureConfig;
    if (!parsed.aliases || !parsed.signatures) throw new Error("wymagane pola: aliases, signatures");
    config = parsed;
    err.classList.add("hidden");
    void updateComposerPreview();
  } catch (e) {
    err.textContent = `Błąd JSON: ${(e as Error).message}`;
    err.classList.remove("hidden");
  }
});
$("btn-send-msg").addEventListener("click", sendSimulated);

$("comp-status").title = `Silnik reguł: ${runtimeName()}`;
renderCounts();
renderThreadList();
renderReader();
void updateComposerPreview();
