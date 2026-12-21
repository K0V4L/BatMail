import { describe, expect, it } from "vitest";
import { chooseTemplate, quickTemplateAt, quickTemplateMap } from "../src/lib/template-choice";
import { expandTemplateLocal } from "../src/lib/templates";
import type { SignatureConfig } from "../src/lib/types";

const config = {
  aliases: {}, signatures: {},
  templates: { compose: "G", reply: "G-re", reply_all: "G-all", forward: "G-fwd" },
  alias_templates: { alias_sales: { reply: "A-re", compose: "A" } },
  folder_templates: { Klienci: { reply: "F-re" } },
  contact_templates: { "Anna@Klient.pl": { reply: "C-anna" }, "@klient.pl": { reply: "C-domain", compose: "C-new" } },
} as SignatureConfig;

describe("template choice (contact > folder > account > global)", () => {
  const where = (recipients: string[], folder = "INBOX", aliasId = "alias_sales") => ({ recipients, folder, aliasId });
  it("prefers the contact's address, then its domain", () => {
    expect(chooseTemplate(config, "reply", where(["Anna <anna@klient.pl>"])).template).toBe("C-anna");
    expect(chooseTemplate(config, "reply", where(["piotr@klient.pl"]))).toEqual({ template: "C-domain", source: { kind: "contact", key: "@klient.pl" } });
  });
  it("falls back to folder, account, global and the built-in template", () => {
    expect(chooseTemplate(config, "reply", where(["x@inny.pl"], "Klienci")).source).toEqual({ kind: "folder", key: "Klienci" });
    expect(chooseTemplate(config, "reply", where(["x@inny.pl"])).template).toBe("A-re");
    expect(chooseTemplate(config, "forward", where([], "INBOX", "alias_main")).template).toBe("G-fwd");
    const bare = { aliases: {}, signatures: {} } as SignatureConfig;
    expect(chooseTemplate(bare, "compose", where([])).source.kind).toBe("builtin");
  });
  it("a missing action in a more specific template falls through", () => {
    expect(chooseTemplate(config, "forward", where(["anna@klient.pl"], "Klienci")).template).toBe("G-fwd");
  });
});

describe("Quick Templates", () => {
  const list = [{ name: "adr", text: "ul. Długa 1" }, { name: "pozdr", text: "Pozdrawiam, %FromName" }, { name: "ADR", text: "drugi" }];
  it("finds the template named by the word before the caret", () => {
    const text = "Mój adres: adr";
    expect(quickTemplateAt(text, text.length, list)).toEqual({ start: 11, template: list[0] });
    expect(quickTemplateAt("xadr", 4, list)).toBeNull();
    expect(quickTemplateAt("adr ", 4, list)).toBeNull();
  });
  it("feeds %QInclude", () => {
    const quick = quickTemplateMap(list);
    expect(quick).toEqual({ adr: "ul. Długa 1", pozdr: "Pozdrawiam, %FromName" });
    expect(expandTemplateLocal('%QInclude="POZDR"', { from_name: "Jan", quick_templates: quick }).text).toBe("Pozdrawiam, Jan");
  });
});
