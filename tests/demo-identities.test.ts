import { describe, expect, it } from "vitest";
import defaultConfig from "../src/lib/default-config.json";
import { identityLabel, pruneAccountIdentities, pruneDemoIdentities } from "../src/lib/demo-identities";
import type { SignatureConfig } from "../src/lib/types";

const fresh = () => structuredClone(defaultConfig) as unknown as SignatureConfig;

describe("demo identities", () => {
  it("removes the demo senders with their rules and templates, keeps the user's account", () => {
    const c = fresh();
    c.aliases["__gmail_account"] = { email: "me@gmail.com", name: "" };
    expect(pruneDemoIdentities(c)).toBe(true);
    expect(Object.keys(c.aliases)).toEqual(["__gmail_account"]);
    expect(c.rules?.some((r) => r.match?.alias_id === "alias_sales")).toBe(false);
    expect(c.rules?.length).toBeGreaterThan(0);
    expect(c.alias_templates?.alias_support).toBeUndefined();
    expect(pruneDemoIdentities(c)).toBe(false);
  });
  it("keeps a demo identity the user changed", () => {
    const c = fresh();
    c.aliases.alias_main.email = "jan@prawdziwa.pl";
    pruneDemoIdentities(c);
    expect(Object.keys(c.aliases)).toEqual(["alias_main"]);
  });
  it("labels identities", () => {
    expect(identityLabel({ email: "a@b.pl", name: "Ala", role: "Biuro" }, false)).toBe("a@b.pl (Biuro)");
    expect(identityLabel({ email: "a@b.pl", name: "Ala" }, true)).toBe("Ala <a@b.pl>");
    expect(identityLabel({ email: "a@b.pl", name: "" }, true)).toBe("a@b.pl");
  });
});

describe("identities of deleted accounts", () => {
  const withAccounts = () => {
    const c = fresh();
    c.aliases = {
      __gmail_account: { email: "Old@gmail.com", name: "" },
      "__acct_me@wp.pl": { email: "me@wp.pl", name: "Me" },
      own: { email: "office@firm.pl", name: "Office" },
    };
    c.alias_templates = { __gmail_account: {}, "__acct_me@wp.pl": {} };
    c.rules = [
      { id: "old", priority: 1, match: { alias_id: "__gmail_account" }, apply: { signature_id: "s" } },
      { id: "me", priority: 1, match: { alias_id: "__acct_me@wp.pl" }, apply: { signature_id: "s" } },
      { id: "any", priority: 1, apply: { signature_id: "s" } },
    ];
    return c;
  };
  it("removes the sender with its rules and templates, keeps signatures and other senders", () => {
    const c = withAccounts();
    const signatures = structuredClone(c.signatures);
    expect(pruneAccountIdentities(c, ["ME@wp.pl"])).toBe(true);
    expect(Object.keys(c.aliases)).toEqual(["__acct_me@wp.pl", "own"]);
    expect(Object.keys(c.alias_templates ?? {})).toEqual(["__acct_me@wp.pl"]);
    expect(c.rules?.map((r) => r.id)).toEqual(["me", "any"]);
    expect(c.signatures).toEqual(signatures);
    expect(pruneAccountIdentities(c, ["me@wp.pl"])).toBe(false);
  });
  it("keeps the senders of existing accounts", () => {
    expect(pruneAccountIdentities(withAccounts(), ["old@gmail.com", "me@wp.pl"])).toBe(false);
  });
  it("removes a hand-written sender only when its account is being deleted", () => {
    const c = withAccounts();
    expect(pruneAccountIdentities(c, ["old@gmail.com", "me@wp.pl"], "office@firm.pl")).toBe(true);
    expect(c.aliases.own).toBeUndefined();
  });
});
