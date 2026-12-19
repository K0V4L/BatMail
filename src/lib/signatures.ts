// Browser-preview fallback of the Rust engine (crates/batmail-core/src/signatures.rs).
// Inside the Tauri app the Rust implementation is used; keep both in sync until the UI moves to Rust only.
import { escapeHtml } from "./html";
import type { Alias, ComposeContext, ResolvedSignature, RuleMatch, SignatureConfig } from "./types";

export function domainOf(address: string): string | null {
  const at = address.lastIndexOf("@");
  if (at < 0) return null;
  const m = address.slice(at + 1).match(/^[^\s>]+/);
  return m ? m[0].toLowerCase() : null;
}

export function splitRecipients(field: string): string[] {
  return field.split(/[,;]/).map((s) => s.trim()).filter(Boolean);
}

export function renderTemplate(tpl: string, sender: Alias, globals: Record<string, string>, escape: boolean): string {
  return tpl.replace(/\{\{([^}]*)\}\}/g, (_, raw: string) => {
    const [scope, field] = raw.trim().split(".", 2);
    let v = "";
    if (scope === "sender" && field && ["name", "email", "role", "phone"].includes(field)) {
      v = (sender as unknown as Record<string, string | undefined>)[field] ?? "";
    } else if (scope === "globals" && field) {
      v = globals[field] ?? "";
    }
    return escape ? escapeHtml(v) : v;
  });
}

function matches(m: RuleMatch, ctx: ComposeContext, domains: string[]): boolean {
  if (m.alias_id && m.alias_id !== ctx.alias_id) return false;
  if (m.actions && !m.actions.includes(ctx.action)) return false;
  if (m.recipient_domains_exclude?.length) {
    const ex = new Set(m.recipient_domains_exclude.map((d) => d.toLowerCase()));
    if (domains.some((d) => ex.has(d))) return false;
  }
  if (m.all_recipients_match_domain?.length) {
    const ok = new Set(m.all_recipients_match_domain.map((d) => d.toLowerCase()));
    if (!domains.length || !domains.every((d) => ok.has(d))) return false;
  }
  return true;
}

export function resolveSignatureLocal(cfg: SignatureConfig, ctx: ComposeContext): ResolvedSignature {
  const sender = cfg.aliases[ctx.alias_id];
  if (!sender) throw new Error(`unknown alias: ${ctx.alias_id}`);
  const domains = ctx.recipients.map(domainOf).filter((d): d is string => !!d);
  const rule = [...(cfg.rules ?? [])]
    .filter((r) => r.enabled !== false)
    .sort((a, b) => b.priority - a.priority)
    .find((r) => matches(r.match ?? {}, ctx, domains));

  let ruleId: string | null = null;
  let sigId: string | undefined;
  let placement = rule?.apply.placement ?? "above_quote";
  if (rule && cfg.signatures[rule.apply.signature_id]) {
    ruleId = rule.id;
    sigId = rule.apply.signature_id;
  } else {
    placement = "above_quote";
    sigId = cfg.default_signature_id && cfg.signatures[cfg.default_signature_id]
      ? cfg.default_signature_id
      : Object.keys(cfg.signatures).sort()[0];
  }
  if (!sigId) throw new Error("no signatures defined");
  const sig = cfg.signatures[sigId];
  const globals = cfg.globals ?? {};
  return {
    rule_id: ruleId,
    signature_id: sigId,
    placement,
    text: renderTemplate(sig.text, sender, globals, false),
    html: renderTemplate(sig.html, sender, globals, true),
  };
}
