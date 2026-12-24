import { describe, expect, it } from "vitest";
import { logoOf, parseLogos, withLogo } from "../src/lib/account-logos";

const PNG = "data:image/png;base64,iVBORw0KGgo=";

describe("account logos", () => {
  it("finds a logo whatever the case of the address", () => {
    const logos = withLogo({}, "Biuro@Firma.pl", PNG);
    expect(logoOf(logos, "biuro@firma.PL")).toBe(PNG);
    expect(logoOf(logos, "inny@firma.pl")).toBe("");
    expect(logoOf(logos, "constructor")).toBe("");
  });

  it("removes only the logo of the given address", () => {
    const logos = withLogo(withLogo({}, "a@firma.pl", PNG), "b@firma.pl", PNG);
    expect(withLogo(logos, "A@firma.pl", "")).toEqual({ "b@firma.pl": PNG });
  });

  it("reads back what was saved and skips anything but embedded pictures", () => {
    expect(parseLogos(JSON.stringify({ "A@firma.pl": PNG, "b@firma.pl": "https://example.com/x.png", "c@firma.pl": 1, "d@firma.pl": "data:image/svg+xml;base64,PHN2Zz4=" })))
      .toEqual({ "a@firma.pl": PNG });
    for (const bad of [null, "", "{", "[]", "null", "3"]) expect(parseLogos(bad)).toEqual({});
  });
});
