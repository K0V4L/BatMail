// Browser-preview fallback of crates/batmail-core/src/templates.rs (shared fixtures keep them in step).

export const SIGNATURE_MARKER = "[[STOPKA]]";

export interface Original {
  from_name?: string; from_addr?: string; subject?: string; date?: string; time?: string; message_id?: string; body?: string;
}
export interface MacroContext {
  original?: Original | null;
  from_name?: string; from_addr?: string; to_name?: string; to_addr?: string;
  subject?: string; date?: string; time?: string;
}
export interface Expanded { text: string; cursor: number | null }
export interface Templates { compose: string; reply: string; reply_all: string; forward: string }

export function quote(body: string): string {
  return body.replace(/\r\n/g, "\n").replace(/\n+$/, "").split("\n").map((raw) => {
    const l = raw.trimEnd();
    return l === "" ? ">" : l.startsWith(">") ? `>${l}` : `> ${l}`;
  }).join("\n");
}

function lookup(name: string, ctx: MacroContext): string | undefined {
  const o = ctx.original ?? undefined;
  switch (name.toLowerCase()) {
    case "quotes": return o ? quote(o.body ?? "") : "";
    case "text": return o?.body ?? "";
    case "ofromname": return o?.from_name ?? "";
    case "ofromaddr": return o?.from_addr ?? "";
    case "osubj": return o?.subject ?? "";
    case "odate": return o?.date ?? "";
    case "otime": return o?.time ?? "";
    case "omsgid": return o?.message_id ?? "";
    case "fromname": return ctx.from_name ?? "";
    case "fromaddr": return ctx.from_addr ?? "";
    case "toname": return ctx.to_name ?? "";
    case "toaddr": return ctx.to_addr ?? "";
    case "subject": return ctx.subject ?? "";
    case "date": return ctx.date ?? "";
    case "time": return ctx.time ?? "";
    case "signature": return SIGNATURE_MARKER;
    default: return undefined;
  }
}

export function expandTemplateLocal(template: string, ctx: MacroContext): Expanded {
  let out = "";
  let cursor: number | null = null;
  const re = /%(%|[A-Za-z0-9]*)/g;
  let last = 0;
  for (const m of template.matchAll(re)) {
    out += template.slice(last, m.index);
    last = m.index + m[0].length;
    const name = m[1];
    if (name === "%") out += "%";
    else if (name.toLowerCase() === "cursor") cursor ??= [...out].length;
    else {
      const v = lookup(name, ctx);
      out += v === undefined ? `%${name}` : v;
    }
  }
  return { text: out + template.slice(last), cursor };
}
