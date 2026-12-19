import { describe, expect, it } from "vitest";
import { buildMime, encodeHeaderWord, formatAddress } from "../src/lib/mime";
import { html } from "../src/lib/html";

describe("mime", () => {
  it("encodes non-ASCII headers (RFC 2047)", () => {
    expect(encodeHeaderWord("Faktura")).toBe("Faktura");
    expect(encodeHeaderWord("Zażółć")).toBe("=?UTF-8?B?WmHFvMOzxYLEhw==?=");
    expect(formatAddress("Jan Kowalski", "jan@firma.pl")).toBe('"Jan Kowalski" <jan@firma.pl>');
  });
  it("adds Date, Message-ID and a full References chain", () => {
    const raw = buildMime({
      fromName: "Jan", fromEmail: "jan@firma.pl", to: "a@b.pl", subject: "Re: Wycena",
      bodyText: "t", bodyHtml: "<p>t</p>", inReplyTo: "<m2@x>", references: ["<m1@x>", "<m2@x>"],
      date: new Date("2026-12-19T12:00:00Z"), messageId: "<id@firma.pl>", boundarySeed: "s",
    });
    expect(raw).toContain("Date: Sat, 19 Dec 2026 12:00:00 +0000\r\n");
    expect(raw).toContain("Message-ID: <id@firma.pl>\r\n");
    expect(raw).toContain("References: <m1@x> <m2@x>\r\n");
    expect(raw).toContain('boundary="bm_rel_s"');
  });
});

describe("html template", () => {
  it("escapes interpolated values", () => {
    expect(html`<b>${"<img src=x onerror=alert(1)>"}</b>`.value).toBe("<b>&lt;img src=x onerror=alert(1)&gt;</b>");
  });
});
