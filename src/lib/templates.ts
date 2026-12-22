// Browser-preview fallback of crates/batmail-core/src/templates.rs (shared fixtures keep them in step).

export const SIGNATURE_MARKER = "[[STOPKA]]";

export interface Original {
  from_name?: string; from_addr?: string; subject?: string; date?: string; time?: string; message_id?: string; body?: string;
  to?: string; cc?: string; date_en?: string; time_en?: string;
}
export interface MacroContext {
  original?: Original | null;
  from_name?: string; from_addr?: string; to_name?: string; to_addr?: string;
  subject?: string; date?: string; time?: string;
  /** Quick Templates by name, for %QInclude. */
  quick_templates?: Record<string, string>;
  date_en?: string; time_en?: string;
  /** Text files for %Put and %Cookie, by path; the app fills it with files the user approved. */
  files?: Record<string, string>;
  /** Random number for %Cookie. */
  random?: number;
}
export interface Expanded { text: string; cursor: number | null; /** Files asked for with %AttachFile. */ attach: string[] }
export interface Templates { compose: string; reply: string; reply_all: string; forward: string }

/** A line that is already a quote: `> text`, or `AN> text` with initials. */
const QUOTED = /^\p{Lu}{0,3}>/u;
/** The same for finding where the quote begins; stricter, because "A>B" may be ordinary text. */
export const isQuoteLine = (line: string): boolean => /^(>|\p{Lu}{1,3}>+( |$))/u.test(line);

export function quote(body: string, prefix = "> "): string {
  if (!body.trim()) return "";
  const bare = prefix.trimEnd();
  return body.replace(/\r\n/g, "\n").replace(/\n+$/, "").split("\n").map((raw) => {
    const l = raw.trimEnd();
    return l === "" ? bare : bare.endsWith(">") && QUOTED.test(l) ? l.replace(">", ">>") : `${bare} ${l}`;
  }).join("\n");
}

const initials = (name: string): string => name.split(/[\s-]+/).map((w) => /[\p{L}\p{N}]/u.exec(w)?.[0] ?? "").filter(Boolean).slice(0, 3).join("").toUpperCase();

/** How deep %QInclude may nest (a template including itself stops here). */
const MAX_INCLUDE_DEPTH = 5;

function splitName(name: string): [string, string] {
  const n = name.trim();
  const i = n.search(/\s/);
  return i < 0 ? [n, ""] : [n.slice(0, i), n.slice(i).trim()];
}

function lookup(name: string, ctx: MacroContext): string | undefined {
  const o = ctx.original ?? undefined;
  switch (name.toLowerCase()) {
    case "text": return o?.body ?? "";
    case "ofromname": return o?.from_name ?? "";
    case "ofromaddr": return o?.from_addr ?? "";
    case "ofromfname": return splitName(o?.from_name ?? "")[0];
    case "ofromlname": return splitName(o?.from_name ?? "")[1];
    case "oto": return o?.to ?? "";
    case "occ": return o?.cc ?? "";
    case "osubj": return o?.subject ?? "";
    case "odate": return o?.date ?? "";
    case "otime": return o?.time ?? "";
    case "odateen": return o?.date_en ?? "";
    case "otimelongen": return o?.time_en ?? "";
    case "oinitials": return initials(o?.from_name ?? "");
    case "omsgid": return o?.message_id ?? "";
    case "fromname": return ctx.from_name ?? "";
    case "fromaddr": return ctx.from_addr ?? "";
    case "toname": return ctx.to_name ?? "";
    case "toaddr": return ctx.to_addr ?? "";
    case "tofname": return splitName(ctx.to_name ?? "")[0];
    case "tolname": return splitName(ctx.to_name ?? "")[1];
    case "subject": return ctx.subject ?? "";
    case "date": return ctx.date ?? "";
    case "dateen": return ctx.date_en ?? "";
    case "timelongen": return ctx.time_en ?? "";
    case "time": return ctx.time ?? "";
    case "signature": return SIGNATURE_MARKER;
    default: return undefined;
  }
}

/** What a macro changes for the rest of the template. */
interface State { prefix?: string; attach: string[] }

export function expandTemplateLocal(template: string, ctx: MacroContext): Expanded {
  const state: State = { attach: [] };
  return { ...expandAt(template, ctx, state, 0), attach: state.attach };
}

const Q = `(?:"([^"]*)"|'([^']*)'|\`([^\`]*)\`)`;
const ARGUMENT = new RegExp(`^(?:=${Q}|\\(${Q}\\))`);
const CHOICE = new RegExp(`^:${Q}(?:(=|<>)${Q})?:${Q}(?::${Q})?`);
/** The text of the quoted part whose three groups start at `i`. */
const part = (m: RegExpExecArray, i: number): string | undefined => m[i] ?? m[i + 1] ?? m[i + 2];

function expandAt(template: string, ctx: MacroContext, state: State, depth: number): { text: string; cursor: number | null } {
  let out = "";
  let cursor: number | null = null;
  let rest = template;
  const quick = (name: string) => Object.entries(ctx.quick_templates ?? {}).find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1];
  const value = (text: string) => expandAt(text, ctx, { attach: [] }, depth + 1).text;
  for (let i = rest.indexOf("%"); i >= 0; i = rest.indexOf("%")) {
    out += rest.slice(0, i);
    const name = /^(%|[A-Za-z0-9]*)/.exec(rest.slice(i + 1))?.[0] ?? "";
    rest = rest.slice(i + 1 + name.length);
    if (name === "%") { out += "%"; continue; }
    const lower = name.toLowerCase();
    // Text with macros of its own, put in at this place.
    let nested: string | undefined;
    if (lower === "cursor") { cursor ??= [...out].length; continue; }
    if (lower === "quotes") { out += quote(ctx.original?.body ?? "", state.prefix); continue; }
    if (["qinclude", "put", "cookie", "attachfile", "quotestyle"].includes(lower)) {
      const m = ARGUMENT.exec(rest);
      if (m) {
        rest = rest.slice(m[0].length);
        const arg = part(m, 1) ?? part(m, 4) ?? "";
        if (lower === "qinclude") nested = quick(arg);
        else if (lower === "put") out += (ctx.files?.[arg] ?? "").trimEnd();
        else if (lower === "cookie") {
          const lines = (quick(arg) ?? ctx.files?.[arg] ?? "").split(/\r?\n/).filter((l) => l.trim());
          if (lines.length) out += lines[(ctx.random ?? 0) % lines.length].trimEnd();
        } else if (lower === "attachfile") { if (!state.attach.includes(arg)) state.attach.push(arg); }
        else { const p = value(arg); state.prefix = p.trim() ? p : undefined; }
        if (nested === undefined) continue;
      }
    } else if (lower === "if") {
      const m = CHOICE.exec(rest);
      if (m) {
        rest = rest.slice(m[0].length);
        const left = value(part(m, 1) ?? "").trim().toLowerCase();
        const yes = m[4] ? (left === value(part(m, 5) ?? "").trim().toLowerCase()) === (m[4] === "=") : left !== "";
        nested = (yes ? part(m, 8) : part(m, 11)) ?? "";
      }
    }
    if (nested !== undefined) {
      if (depth < MAX_INCLUDE_DEPTH) {
        const inner = expandAt(nested, ctx, state, depth + 1);
        if (inner.cursor !== null) cursor ??= [...out].length + inner.cursor;
        out += inner.text;
      }
    } else out += lookup(name, ctx) ?? `%${name}`;
  }
  return { text: out + rest, cursor };
}
