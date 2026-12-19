import { describe, expect, it } from "vitest";
import cfgJson from "../src/lib/default-config.json";
import { domainOf, resolveSignatureLocal, splitRecipients } from "../src/lib/signatures";
import type { ComposeAction, SignatureConfig } from "../src/lib/types";

// Same cases as crates/batmail-core/src/signatures.rs, so both engines stay in step.
const cfg = () => structuredClone(cfgJson) as SignatureConfig;
const ctx = (alias_id: string, action: ComposeAction, to: string) => ({ alias_id, action, recipients: splitRecipients(to) });

describe("signature rules (TS fallback)", () => {
  it("internal recipients get the minimal signature", () => {
    const r = resolveSignatureLocal(cfg(), ctx("alias_main", "compose", "piotr@firma.pl; ola@FIRMA.pl"));
    expect(r.rule_id).toBe("rule_internal_only");
    expect(r.text).toBe("Dzięki,\nJan Kowalski");
  });
  it("mixed recipients are not internal", () => {
    expect(resolveSignatureLocal(cfg(), ctx("alias_main", "compose", "piotr@firma.pl, anna@klient.pl")).rule_id).toBe("rule_default_full");
  });
  it("sales alias, external compose", () => {
    const r = resolveSignatureLocal(cfg(), ctx("alias_sales", "compose", "Anna Nowak <anna.nowak@klient.pl>"));
    expect(r.rule_id).toBe("rule_sales_compose");
    expect(r.text).toContain("Dział Handlowy");
  });
  it("external reply gets the short signature", () => {
    expect(resolveSignatureLocal(cfg(), ctx("alias_main", "reply_all", "anna@klient.pl")).signature_id).toBe("sig_short_re");
  });
  it("no match falls back to the default signature", () => {
    const c = cfg();
    c.rules = [];
    const r = resolveSignatureLocal(c, ctx("alias_main", "reply", "anna@klient.pl"));
    expect(r.rule_id).toBeNull();
    expect(r.signature_id).toBe("sig_full_pl");
  });
  it("empty recipients never count as internal", () => {
    expect(resolveSignatureLocal(cfg(), ctx("alias_main", "compose", "")).rule_id).not.toBe("rule_internal_only");
  });
  it("escapes values in HTML but not in text", () => {
    const c = cfg();
    c.aliases.alias_main.name = "<script>x</script> & Co";
    const r = resolveSignatureLocal(c, ctx("alias_main", "compose", "piotr@firma.pl"));
    expect(r.html).toContain("&lt;script&gt;x&lt;/script&gt; &amp; Co");
    expect(r.text).toContain("<script>x</script> & Co");
  });
  it("unknown alias throws", () => {
    expect(() => resolveSignatureLocal(cfg(), ctx("nope", "compose", "a@b.pl"))).toThrow("unknown alias");
  });
  it("parses domains", () => {
    expect(domainOf("Anna <anna@Klient.PL>")).toBe("klient.pl");
    expect(domainOf("no-at-sign")).toBeNull();
  });
});
