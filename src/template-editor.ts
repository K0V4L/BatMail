// Editor of message templates, signatures and the rules that choose a signature. It edits the
// configuration in place and reports changes, so the JSON view stays the single source of truth.
import { escapeHtml, html, NO_AUTOCORRECT, SafeHtml } from "./lib/html";
import { t, type Key } from "./i18n";
import { confirmed } from "./lib/confirm";
import { renderTemplate } from "./lib/signatures";
import type { Expanded, MacroContext, Templates } from "./lib/templates";
import type { ComposeAction, Rule, Signature, SignatureConfig } from "./lib/types";

export const ACTIONS: [ComposeAction, Key][] = [["compose", "te.compose"], ["reply", "te.reply"], ["reply_all", "te.replyAll"], ["forward", "te.forward"]];

/** Macros by group, as inserted; `|` marks the part to select for typing over. */
const MACROS: [Key, [string, Key][]][] = [
  ["te.g.original", [
    ["%Quotes", "mc.quotes"], ["%Text", "mc.text"], ["%OFromName", "mc.oFromName"], ["%OFromFName", "mc.oFromFName"], ["%OFromLName", "mc.oFromLName"],
    ["%OFromAddr", "mc.oFromAddr"], ["%OInitials", "mc.oInitials"], ["%OSubj", "mc.oSubj"], ["%ODate", "mc.oDate"], ["%OTime", "mc.oTime"],
    ["%ODateEn", "mc.oDateEn"], ["%OTimeLongEn", "mc.oTimeEn"], ["%OTo", "mc.oTo"], ["%OCC", "mc.oCc"],
  ]],
  ["te.g.message", [
    ["%ToName", "mc.toName"], ["%ToFName", "mc.toFName"], ["%ToAddr", "mc.toAddr"], ["%FromName", "mc.fromName"], ["%FromAddr", "mc.fromAddr"],
    ["%Subject", "mc.subject"], ["%Date", "mc.date"], ["%Time", "mc.time"], ["%DateEn", "mc.dateEn"], ["%Signature", "mc.signature"], ["%Cursor", "mc.cursor"],
  ]],
  ["te.g.advanced", [
    ['%QuoteStyle="%OInitials>"', "mc.quoteStyle"], ['%If:"%ToFName"="|Jan|":"":""', "mc.if"], ['%QInclude="||"', "mc.include"], ['%Cookie="||"', "mc.cookie"],
  ]],
];

const PLACEHOLDERS: [string, Key][] = [["sender.name", "sg.p.name"], ["sender.role", "sg.p.role"], ["sender.phone", "sg.p.phone"], ["sender.email", "sg.p.email"]];
/** Company details every configuration offers, also when it has none yet. */
const GLOBALS: [string, Key][] = [["company_name", "sg.company"], ["website", "sg.website"], ["phone_main", "sg.phoneMain"]];

/** HTML of a signature that the user wrote only as text. */
export const signatureHtml = (text: string): string =>
  `<div style="font-family:Arial,sans-serif;font-size:12px;">${escapeHtml(text).replace(/\n/g, "<br>")}</div>`;
const ownHtml = (s: Signature): boolean => s.html !== "" && s.html !== signatureHtml(s.text);

/** Whose templates are edited: "global", "alias:id", "folder:label" or "contact:address". */
export function templatesOf(config: SignatureConfig, scope: string): Partial<Templates> | undefined {
  const [kind, key] = [scope.split(":", 1)[0], scope.slice(scope.indexOf(":") + 1)];
  switch (kind) {
    case "alias": return config.alias_templates?.[key];
    case "folder": return config.folder_templates?.[key];
    case "contact": return config.contact_templates?.[key];
    default: return config.templates;
  }
}

/** Sets a template; `undefined` takes it away, so the next wider one applies again. */
export function setTemplate(config: SignatureConfig, scope: string, action: ComposeAction, text: string | undefined): void {
  if (scope === "global") {
    config.templates ??= { compose: "", reply: "", reply_all: "", forward: "" };
    if (text !== undefined) config.templates[action] = text;
    return;
  }
  const [kind, key] = [scope.split(":", 1)[0], scope.slice(scope.indexOf(":") + 1)];
  const all = kind === "alias" ? (config.alias_templates ??= {}) : kind === "folder" ? (config.folder_templates ??= {}) : (config.contact_templates ??= {});
  const own = (all[key] ??= {});
  if (text === undefined) delete own[action]; else own[action] = text;
  // A contact stays on the list while its templates are being written.
  if (!Object.keys(own).length && kind !== "contact") delete all[key];
}

/** Rules in the order they are tried, with priorities that say the same. */
export function orderRules(rules: Rule[]): Rule[] {
  rules.forEach((r, i) => { r.priority = (rules.length - i) * 10; });
  return rules;
}
const sorted = (config: SignatureConfig): Rule[] => [...(config.rules ?? [])].sort((a, b) => b.priority - a.priority);

export const domains = (text: string): string[] => text.split(/[\s,;]+/).map((d) => d.replace(/^@/, "").toLowerCase()).filter(Boolean);

export interface EditorHooks {
  config: () => SignatureConfig;
  changed: () => void;
  folders: () => string[];
  folderName: (label: string) => string;
  /** Asks for an address or a domain; null when given up. */
  askContact: () => Promise<string | null>;
  /** A text file to insert or a file to attach, approved in the system's dialog. */
  pickFile: () => Promise<string | null>;
  expand: (template: string, sample: MacroContext) => Promise<Expanded>;
  sample: () => MacroContext;
}

const field = "bg-white border border-slate-300 rounded px-2 py-1";
const link = "text-blue-700 hover:underline";
const option = (value: string, label: string, on: boolean) => html`<option value="${value}" ${on ? "selected" : ""}>${label}</option>`;

/** Puts `text` at the caret; the part between `|` marks is selected. */
function insertAt(area: HTMLTextAreaElement, text: string): void {
  const [before, chosen = "", after = ""] = text.split("|");
  const start = area.selectionStart;
  area.setRangeText(before + chosen + after, start, area.selectionEnd, "end");
  if (text.includes("|")) area.setSelectionRange(start + before.length, start + before.length + chosen.length);
  area.focus();
  area.dispatchEvent(new Event("input", { bubbles: true }));
}

export function mountTemplateEditor(root: HTMLElement, hooks: EditorHooks): { render: () => void } {
  let scope = "global";
  let action: ComposeAction = "compose";
  let previews = 0;

  function render(): void {
    const c = hooks.config();
    const groups: [Key, string, [string, string][]][] = [
      ["te.accounts", "alias", Object.entries(c.aliases).map(([id, a]) => [id, a.email])],
      ["te.folders", "folder", [...new Set([...hooks.folders(), ...Object.keys(c.folder_templates ?? {})])].map((f) => [f, hooks.folderName(f)])],
      ["te.contacts", "contact", Object.keys(c.contact_templates ?? {}).map((k) => [k, k])],
    ];
    if (scope !== "global" && !groups.some(([, kind, list]) => list.some(([key]) => scope === `${kind}:${key}`))) scope = "global";
    const own = templatesOf(c, scope)?.[action];
    const text = own ?? c.templates?.[action] ?? "";
    /** Which of the listed owners have a template of their own. */
    const mark = (kind: string, key: string) => (Object.keys(templatesOf(c, `${kind}:${key}`) ?? {}).length ? " ●" : "");
    root.innerHTML = html`
      <div class="flex flex-wrap items-center gap-2">
        <label class="flex items-center gap-1.5">${t("te.for")} <select data-te="scope" class="${field} max-w-xs">
          ${option("global", t("te.global"), scope === "global")}
          ${groups.filter(([, , list]) => list.length).map(([label, kind, list]) => html`<optgroup label="${t(label)}">${list.map(([key, name]) => option(`${kind}:${key}`, name + mark(kind, key), scope === `${kind}:${key}`))}</optgroup>`)}
        </select></label>
        <button type="button" data-te-do="contact" class="${link}">${t("te.addContact")}</button>
        <span class="flex-1"></span>
        <div role="tablist" class="flex gap-1">${ACTIONS.map(([a, label]) => html`<button type="button" role="tab" aria-selected="${String(a === action)}" data-te-action="${a}" class="px-2.5 py-1 rounded border border-slate-300 ${a === action ? "bg-blue-600 text-white" : "bg-white hover:bg-slate-100"}">${t(label)}</button>`)}</div>
      </div>
      <textarea rows="9" spellcheck="false" data-te="text" aria-label="${t("te.text")}" class="mt-2 w-full mono ${field}">${text}</textarea>
      <div class="mt-1 flex flex-wrap items-center gap-3">
        <select data-te="macro" aria-label="${t("te.macro")}" class="${field} max-w-xs"><option value="">${t("te.macro")}</option>
          ${MACROS.map(([label, list]) => html`<optgroup label="${t(label)}">${list.map(([m, about]) => html`<option value="${m}">${m.replace(/\|/g, "").replace(/[=:].*/, "")}: ${t(about)}</option>`)}</optgroup>`)}</select>
        <button type="button" data-te-do="put" class="${link}">${t("te.putFile")}</button>
        <button type="button" data-te-do="attach" class="${link}">${t("te.attachFile")}</button>
        <span class="flex-1"></span>
        <span data-te-note class="text-slate-500"></span>
      </div>
      <details class="mt-2"><summary class="cursor-pointer text-slate-600">${t("te.preview")}</summary>
        <pre data-te-preview class="mt-1 whitespace-pre-wrap break-words border border-slate-200 rounded p-2 max-h-60 overflow-y-auto"></pre></details>`.value;
    note();
    root.querySelector("details")?.addEventListener("toggle", () => void preview());
  }

  /** Says if the template shown is this owner's own, and offers to give it up. */
  function note(): void {
    const el = root.querySelector<HTMLElement>("[data-te-note]");
    if (!el) return;
    const own = templatesOf(hooks.config(), scope)?.[action] !== undefined;
    el.innerHTML = scope === "global" ? "" : own
      ? html`<button type="button" data-te-do="reset" class="${link}">${t("te.reset")}</button>`.value
      : escapeHtml(t("te.inherited"));
  }

  async function preview(): Promise<void> {
    const out = root.querySelector<HTMLElement>("[data-te-preview]");
    if (!out || !(out.parentElement as HTMLDetailsElement).open) return;
    const mine = ++previews;
    const e = await hooks.expand(root.querySelector<HTMLTextAreaElement>("[data-te=text]")?.value ?? "", hooks.sample());
    if (mine === previews) out.textContent = e.text + (e.attach.length ? `\n\n📎 ${e.attach.join(", ")}` : "");
  }

  root.addEventListener("input", (e) => {
    const el = e.target as HTMLTextAreaElement;
    if (el.dataset.te !== "text") return;
    setTemplate(hooks.config(), scope, action, el.value);
    hooks.changed();
    note();
    void preview();
  });
  root.addEventListener("change", (e) => {
    const el = e.target as HTMLSelectElement;
    if (el.dataset.te === "scope") { scope = el.value; render(); }
    else if (el.dataset.te === "macro" && el.value) {
      const macro = el.value;
      el.value = "";
      insertAt(root.querySelector<HTMLTextAreaElement>("[data-te=text]")!, macro);
    }
  });
  root.addEventListener("click", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-te-do],[data-te-action]");
    if (!el) return;
    if (el.dataset.teAction) { action = el.dataset.teAction as ComposeAction; render(); return; }
    const what = el.dataset.teDo;
    if (what === "reset") { setTemplate(hooks.config(), scope, action, undefined); hooks.changed(); render(); return; }
    void (async () => {
      if (what === "contact") {
        const key = (await hooks.askContact())?.trim().toLowerCase();
        if (!key) return;
        (hooks.config().contact_templates ??= {})[key] ??= {};
        scope = `contact:${key}`;
        hooks.changed();
        render();
        return;
      }
      const path = await hooks.pickFile();
      // The path ends the macro where its quotation mark does.
      const mark = path && ['"', "'", "`"].find((q) => !path.includes(q));
      if (mark) insertAt(root.querySelector<HTMLTextAreaElement>("[data-te=text]")!, `%${what === "put" ? "Put" : "AttachFile"}=${mark}${path}${mark}`);
    })().catch((err: unknown) => alert(String(err instanceof Error ? err.message : err)));
  });
  return { render };
}

export function mountSignatureEditor(root: HTMLElement, hooks: Pick<EditorHooks, "config" | "changed">): { render: () => void } {
  let current = "";

  function render(): void {
    const c = hooks.config();
    const ids = Object.keys(c.signatures);
    if (!c.signatures[current]) current = c.default_signature_id && c.signatures[c.default_signature_id] ? c.default_signature_id : ids[0] ?? "";
    const s = c.signatures[current];
    const custom = !!s && ownHtml(s);
    const rules = sorted(c);
    const globals: [string, string][] = [...GLOBALS.map(([k, label]): [string, string] => [k, t(label)]), ...Object.keys(c.globals ?? {}).filter((k) => !GLOBALS.some(([g]) => g === k)).map((k): [string, string] => [k, k])];
    root.innerHTML = html`
      <div class="flex flex-wrap items-center gap-2">
        <select data-sg="pick" aria-label="${t("sg.title")}" class="${field} max-w-xs">${ids.map((id) => option(id, c.signatures[id].name || id, id === current))}</select>
        <button type="button" data-sg-do="new" class="${link}">${t("sg.new")}</button>
        ${ids.length > 1 ? html`<button type="button" data-sg-do="delete" class="text-red-600 hover:underline">${t("sg.delete")}</button>` : ""}
        <span class="flex-1"></span>
        ${s ? html`<label class="flex items-center gap-1.5"><input type="checkbox" data-sg="default" ${c.default_signature_id === current ? "checked disabled" : ""} /> ${t("sg.default")}</label>` : ""}
      </div>
      ${s ? html`<div class="mt-2 grid grid-cols-1 md:grid-cols-2 gap-3">
        <div class="space-y-1">
          <input type="text" data-sg="name" value="${s.name}" aria-label="${t("sg.name")}" placeholder="${t("sg.name")}" class="w-full font-semibold ${field}" />
          <textarea rows="6" data-sg="text" aria-label="${t("sg.text")}" class="w-full mono ${field}">${s.text}</textarea>
          <div class="flex flex-wrap items-center gap-3">
            <select data-sg="placeholder" aria-label="${t("sg.placeholder")}" class="${field}"><option value="">${t("sg.placeholder")}</option>
              ${PLACEHOLDERS.map(([p, label]) => option(p, t(label), false))}${globals.map(([k, label]) => option(`globals.${k}`, label, false))}</select>
            <label class="flex items-center gap-1.5"><input type="checkbox" data-sg="custom" ${custom ? "checked" : ""} /> ${t("sg.custom")}</label>
          </div>
          ${custom ? html`<textarea rows="6" data-sg="html" spellcheck="false" aria-label="HTML" class="w-full mono ${field}">${s.html}</textarea>` : ""}
        </div>
        <div><p class="text-slate-500 mb-1">${t("sg.preview")}</p>
          <iframe data-sg-preview sandbox="" title="${t("sg.preview")}" class="w-full h-40 bg-white border border-slate-200 rounded"></iframe></div>
      </div>` : ""}
      <details class="mt-3"><summary class="cursor-pointer font-semibold text-slate-800">${t("sg.details")}</summary>
        <div class="mt-2 grid grid-cols-1 md:grid-cols-3 gap-2">${globals.map(([k, label]) => html`<label class="text-slate-600">${label}<input type="text" value="${c.globals?.[k] ?? ""}" data-sg-global="${k}" class="mt-0.5 w-full ${field}" /></label>`)}</div>
        ${Object.entries(c.aliases).map(([id, a]) => html`<div class="mt-2 flex flex-wrap items-center gap-2"><span class="w-56 truncate" title="${a.email}">${a.email}</span>
          <input type="text" value="${a.role ?? ""}" placeholder="${t("sg.p.role")}" aria-label="${t("sg.p.role")}" data-sg-alias="${id}" data-part="role" class="${field}" />
          <input type="text" value="${a.phone ?? ""}" placeholder="${t("sg.p.phone")}" aria-label="${t("sg.p.phone")}" data-sg-alias="${id}" data-part="phone" class="${field}" /></div>`)}
      </details>
      <details class="mt-3" data-sg-rules><summary class="cursor-pointer font-semibold text-slate-800">${t("sg.rules")}</summary>
        <p class="my-1 text-slate-500">${t("sg.rulesNote")}</p>
        <ul class="space-y-2">${rules.map((r, i) => ruleRow(c, r, i, rules.length))}</ul>
        <button type="button" data-sg-do="rule" class="mt-2 ${link}">${t("sg.addRule")}</button>
      </details>`.value;
    preview();
  }

  function ruleRow(c: SignatureConfig, r: Rule, i: number, count: number): SafeHtml {
    const m = r.match ?? {};
    const at = new SafeHtml(`data-r="${i}"`);
    return html`<li class="border border-slate-200 rounded-lg p-2 space-y-1.5">
      <div class="flex flex-wrap items-center gap-2">
        <input type="checkbox" ${at} data-rk="enabled" ${r.enabled === false ? "" : "checked"} aria-label="${t("sg.on")}" />
        <select ${at} data-rk="signature" aria-label="${t("sg.title")}" class="${field}">${Object.entries(c.signatures).map(([id, s]) => option(id, s.name || id, id === r.apply.signature_id))}</select>
        <select ${at} data-rk="placement" aria-label="${t("sg.placement")}" class="${field}">${option("above_quote", t("sg.above"), r.apply.placement !== "below_quote")}${option("below_quote", t("sg.below"), r.apply.placement === "below_quote")}</select>
        <select ${at} data-rk="alias" aria-label="${t("sg.account")}" class="${field} max-w-xs">${option("", t("sg.anyAccount"), !m.alias_id)}${Object.entries(c.aliases).map(([id, a]) => option(id, a.email, id === m.alias_id))}</select>
        <span class="flex-1"></span>
        <button type="button" ${at} data-rmove="-1" ${i === 0 ? "disabled" : ""} aria-label="${t("fe.up")}" class="px-1.5 disabled:opacity-30">↑</button>
        <button type="button" ${at} data-rmove="1" ${i === count - 1 ? "disabled" : ""} aria-label="${t("fe.down")}" class="px-1.5 disabled:opacity-30">↓</button>
        <button type="button" ${at} data-rdel aria-label="${t("sg.delRule")}" class="px-1.5 text-slate-400 hover:text-red-600">🗑</button>
      </div>
      <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-slate-600">${ACTIONS.map(([a, label]) => html`<label class="flex items-center gap-1"><input type="checkbox" ${at} data-rk="action" value="${a}" ${!m.actions || m.actions.includes(a) ? "checked" : ""} /> ${t(label)}</label>`)}
        <label>${t("sg.onlyDomains")} <input type="text" ${NO_AUTOCORRECT} ${at} data-rk="only" value="${(m.all_recipients_match_domain ?? []).join(", ")}" placeholder="firma.pl" class="w-36 ${field}" /></label>
        <label>${t("sg.notDomains")} <input type="text" ${NO_AUTOCORRECT} ${at} data-rk="not" value="${(m.recipient_domains_exclude ?? []).join(", ")}" placeholder="firma.pl" class="w-36 ${field}" /></label></div>
    </li>`;
  }

  function preview(): void {
    const frame = root.querySelector<HTMLIFrameElement>("[data-sg-preview]");
    const c = hooks.config();
    const s = c.signatures[current];
    const sender = Object.values(c.aliases)[0] ?? { email: "", name: "" };
    if (frame && s) frame.srcdoc = `<body style="margin:8px;background:#fff;color:#0f172a;font:13px Arial,sans-serif">${renderTemplate(s.html, sender, c.globals ?? {}, true)}</body>`;
  }

  /** Renders again and keeps the parts the user opened. */
  function again(): void {
    const open = [...root.querySelectorAll("details")].map((d) => d.open);
    render();
    root.querySelectorAll("details").forEach((d, i) => { d.open = open[i] ?? false; });
  }

  root.addEventListener("input", (e) => {
    const el = e.target as HTMLInputElement;
    const c = hooks.config();
    const s = c.signatures[current];
    if (el.dataset.sgGlobal) (c.globals ??= {})[el.dataset.sgGlobal] = el.value;
    else if (el.dataset.sgAlias) c.aliases[el.dataset.sgAlias][el.dataset.part as "role" | "phone"] = el.value;
    else if (el.dataset.sg === "name" && s) {
      s.name = el.value;
      for (const o of root.querySelectorAll<HTMLOptionElement>("select option")) if (o.value === current) o.textContent = el.value;
    } else if (el.dataset.sg === "text" && s) {
      if (!ownHtml(s)) s.html = signatureHtml(el.value);
      s.text = el.value;
    } else if (el.dataset.sg === "html" && s) s.html = el.value;
    else return;
    hooks.changed();
    preview();
  });
  root.addEventListener("change", async (e) => {
    const el = e.target as HTMLInputElement;
    const c = hooks.config();
    const s = c.signatures[current];
    if (el.dataset.r !== undefined) { editRule(el); return; }
    switch (el.dataset.sg) {
      case "pick": current = el.value; again(); return;
      case "default": c.default_signature_id = current; break;
      case "placeholder": {
        const p = el.value;
        el.value = "";
        if (p) insertAt(root.querySelector<HTMLTextAreaElement>("[data-sg=text]")!, `{{ ${p} }}`);
        return;
      }
      case "custom":
        if (!s) return;
        // The line break makes it differ from the generated HTML, so it counts as the user's own.
        if (el.checked) s.html = `${signatureHtml(s.text)}\n`;
        else if (!s.html.trim() || await confirmed(t("sg.dropHtml"))) s.html = signatureHtml(s.text);
        break;
      default: return;
    }
    hooks.changed();
    again();
  });

  function editRule(el: HTMLInputElement): void {
    const c = hooks.config();
    const rules = sorted(c);
    const r = rules[Number(el.dataset.r)];
    if (!r) return;
    const m = (r.match ??= {});
    switch (el.dataset.rk) {
      case "enabled": r.enabled = el.checked; break;
      case "signature": r.apply.signature_id = el.value; break;
      case "placement": r.apply.placement = el.value as "above_quote" | "below_quote"; break;
      case "alias": if (el.value) m.alias_id = el.value; else delete m.alias_id; break;
      case "action": {
        const on = ACTIONS.map(([a]) => a).filter((a) => root.querySelector<HTMLInputElement>(`[data-r="${el.dataset.r}"][data-rk=action][value=${a}]`)?.checked);
        if (on.length === ACTIONS.length) delete m.actions; else m.actions = on;
        break;
      }
      case "only": case "not": {
        const list = domains(el.value);
        const key = el.dataset.rk === "only" ? "all_recipients_match_domain" : "recipient_domains_exclude";
        if (list.length) m[key] = list; else delete m[key];
        break;
      }
    }
    hooks.changed();
  }

  root.addEventListener("click", async (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-sg-do],[data-rmove],[data-rdel]");
    if (!el) return;
    const c = hooks.config();
    const rules = sorted(c);
    const i = Number(el.dataset.r);
    if ("rdel" in el.dataset) { rules.splice(i, 1); c.rules = orderRules(rules); }
    else if (el.dataset.rmove) {
      const to = i + Number(el.dataset.rmove);
      if (to < 0 || to >= rules.length) return;
      [rules[i], rules[to]] = [rules[to], rules[i]];
      c.rules = orderRules(rules);
    } else if (el.dataset.sgDo === "rule") {
      rules.unshift({ id: `rule_${crypto.randomUUID().slice(0, 8)}`, priority: 0, enabled: true, match: {}, apply: { signature_id: current, placement: "above_quote" } });
      c.rules = orderRules(rules);
    } else if (el.dataset.sgDo === "new") {
      current = `sig_${crypto.randomUUID().slice(0, 8)}`;
      const text = "{{ sender.name }}";
      c.signatures[current] = { name: t("sg.newName"), text, html: signatureHtml(text) };
    } else if (el.dataset.sgDo === "delete") {
      if (Object.keys(c.signatures).length < 2 || !await confirmed(t("sg.confirmDelete", { name: c.signatures[current].name }))) return;
      delete c.signatures[current];
      c.rules = rules.filter((r) => r.apply.signature_id !== current);
      if (c.default_signature_id === current) c.default_signature_id = Object.keys(c.signatures)[0];
    } else return;
    hooks.changed();
    again();
  });
  return { render: () => { if (root.childElementCount) again(); else render(); } };
}
