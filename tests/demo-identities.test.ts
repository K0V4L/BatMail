import { describe, expect, it } from "vitest";
import defaultConfig from "../src/lib/default-config.json";
import { identityLabel, pruneDemoIdentities } from "../src/lib/demo-identities";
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
