import { describe, expect, it } from "vitest";
import { isKey, parseLang, setLang, t, LANGS } from "../src/i18n";
import { readFileSync } from "node:fs";

describe("i18n", () => {
  it("parses stored language and falls back to Polish", () => {
    expect(parseLang("en")).toBe("en");
    expect(parseLang("pl")).toBe("pl");
    expect(parseLang(null)).toBe("pl");
    expect(parseLang("de")).toBe("pl");
  });
  it("fills placeholders in both languages", () => {
    setLang("en");
    expect(t("acc.connectedAs", { email: "a@b.pl" })).toBe("Connected as a@b.pl.");
    setLang("pl");
    expect(t("acc.connectedAs", { email: "a@b.pl" })).toBe("Połączono jako a@b.pl.");
  });
  it("uses the same placeholders in every language", () => {
    const src = readFileSync(new URL("../src/i18n.ts", import.meta.url), "utf8");
    const keys = [...src.matchAll(/"([a-zA-Z.]+)":/g)].map((m) => m[1]).filter((k, i, a) => a.indexOf(k) === i);
    for (const k of keys) {
      const vars = LANGS.map((l) => { setLang(l); return (t(k as never).match(/\{\w+\}/g) ?? []).sort().join(); });
      expect(new Set(vars).size, k).toBe(1);
    }
    setLang("pl");
  });
  it("every data-i18n key in index.html exists", () => {
    const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
    for (const m of html.matchAll(/data-i18n(?:-\w+)?="([^"]+)"/g)) expect(isKey(m[1]), m[1]).toBe(true);
  });
});
