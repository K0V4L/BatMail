// Browser-preview fallback of crates/batmail-core/src/templates.rs (shared fixtures keep them in step).

export const SIGNATURE_MARKER = "[[STOPKA]]";

export interface Original {
  from_name?: string; from_addr?: string; subject?: string; date?: string; time?: string; message_id?: string; body?: string;
  to?: string; cc?: string;
}
export interface MacroContext {
  original?: Original | null;
  from_name?: string; from_addr?: string; to_name?: string; to_addr?: string;
  subject?: string; date?: string; time?: string;
  /** Quick Templates by name, for %QInclude. */
  quick_templates?: Record<string, string>;
}
export interface Expanded { text: string; cursor: number | null }
export interface Templates { compose: string; reply: string; reply_all: string; forward: string }

export function quote(body: string): string {
  if (!body.trim()) return "";
  return body.replace(/\r\n/g, "\n").replace(/\n+$/, "").split("\n").map((raw) => {
    const l = raw.trimEnd();
    return l === "" ? ">" : l.startsWith(">") ? `>${l}` : `> ${l}`;
  }).join("\n");
}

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
    case "quotes": return o ? quote(o.body ?? "") : "";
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
    case "omsgid": return o?.message_id ?? "";
    case "fromname": return ctx.from_name ?? "";
    case "fromaddr": return ctx.from_addr ?? "";
    case "toname": return ctx.to_name ?? "";
    case "toaddr": return ctx.to_addr ?? "";
    case "tofname": return splitName(ctx.to_name ?? "")[0];
    case "tolname": return splitName(ctx.to_name ?? "")[1];
    case "subject": return ctx.subject ?? "";
    case "date": return ctx.date ?? "";
    case "time": return ctx.time ?? "";
    case "signature": return SIGNATURE_MARKER;
    default: return undefined;
  }
}

export function expandTemplateLocal(template: string, ctx: MacroContext): Expanded {
  return expandAt(template, ctx, 0);
}

function expandAt(template: string, ctx: MacroContext, depth: number): Expanded {
  let out = "";
  let cursor: number | null = null;
  const re = /%(%|[A-Za-z0-9]*)/g;
  let last = 0;
  for (const m of template.matchAll(re)) {
    if (m.index < last) continue; // inside a %QInclude argument
    out += template.slice(last, m.index);
    last = m.index + m[0].length;
    const name = m[1];
    if (name.toLowerCase() === "qinclude") {
      const arg = /^(?:="([^"]*)"|\("([^"]*)"\))/.exec(template.slice(last));
      if (arg) {
        last += arg[0].length;
        const wanted = (arg[1] ?? arg[2]).toLowerCase();
        const body = Object.entries(ctx.quick_templates ?? {}).find(([k]) => k.toLowerCase() === wanted)?.[1];
        if (body !== undefined && depth < MAX_INCLUDE_DEPTH) {
          const inner = expandAt(body, ctx, depth + 1);
          if (inner.cursor !== null) cursor ??= [...out].length + inner.cursor;
          out += inner.text;
        }
        continue;
      }
    }
    if (name === "%") out += "%";
    else if (name.toLowerCase() === "cursor") cursor ??= [...out].length;
    else {
      const v = lookup(name, ctx);
      out += v === undefined ? `%${name}` : v;
    }
  }
  return { text: out + template.slice(last), cursor };
}
