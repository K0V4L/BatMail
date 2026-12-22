// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { domains, orderRules, setTemplate, signatureHtml, templatesOf } from "../src/template-editor";
import { isQuoteLine } from "../src/lib/templates";
import { richFromText, textFromRich } from "../src/lib/rich-text";
import { resolveSignatureLocal } from "../src/lib/signatures";
import type { Rule, SignatureConfig } from "../src/lib/types";

const config = (): SignatureConfig => ({
  aliases: { a: { email: "a@x.pl", name: "A" } }, signatures: { s: { name: "S", text: "x", html: "x" }, z: { name: "Z", text: "z", html: "z" } },
  templates: { compose: "nowa", reply: "odp", reply_all: "wsz", forward: "fwd" },
});

describe("template editor", () => {
  it("creates an account's own template and gives it up again", () => {
    const c = config();
    setTemplate(c, "alias:a", "reply", "moja");
    expect(templatesOf(c, "alias:a")).toEqual({ reply: "moja" });
    setTemplate(c, "alias:a", "reply", undefined);
    expect(c.alias_templates).toEqual({});
    expect(c.templates?.reply).toBe("odp");
  });
  it("takes folder names and domains with colons and at signs as they are", () => {
    const c = config();
    setTemplate(c, "folder:Praca: 2026", "compose", "f");
    setTemplate(c, "contact:@klient.pl", "compose", "k");
    expect(c.folder_templates).toEqual({ "Praca: 2026": { compose: "f" } });
    expect(c.contact_templates).toEqual({ "@klient.pl": { compose: "k" } });
  });
  it("gives rules priorities that follow their order", () => {
    const rule = (id: string, signature_id: string): Rule => ({ id, priority: 5, apply: { signature_id } });
    const c = { ...config(), rules: orderRules([rule("1", "z"), rule("2", "s")]) };
    expect(resolveSignatureLocal(c, { alias_id: "a", action: "compose", recipients: ["b@y.pl"] }).signature_id).toBe("z");
  });
  it("reads domains typed in different ways", () => {
    expect(domains("@Firma.pl, klient.pl;  x.eu ")).toEqual(["firma.pl", "klient.pl", "x.eu"]);
  });
  it("escapes a text signature in its HTML", () => {
    expect(signatureHtml("A <b>\nC")).toContain("A &lt;b&gt;<br>C");
  });
});

describe("quotes with initials", () => {
  it("are recognised, ordinary text is not", () => {
    expect(["> a", "AN> a", "AN>", "AN>> a"].map(isQuoteLine)).toEqual([true, true, true, true]);
    expect(["A>B", "x> y", "ABCD> y", "tekst"].map(isQuoteLine)).toEqual([false, false, false, false]);
  });
  it("become a quotation in the HTML editor", () => {
    expect(textFromRich(richFromText("Hej\nAN> raz\nAN>> dwa"))).toBe("Hej\n> raz\n>> dwa");
  });
});
