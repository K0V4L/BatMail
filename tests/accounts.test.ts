import { describe, expect, it } from "vitest";
import { aliasId, domainOf, parsePort, portForSecurity, summarize } from "../src/lib/accounts";

describe("portForSecurity", () => {
  it("follows the encryption while the port is a usual one", () => {
    expect(portForSecurity("imap", "starttls", "993")).toBe(143);
    expect(portForSecurity("imap", "tls", "143")).toBe(993);
    expect(portForSecurity("smtp", "starttls", "465")).toBe(587);
    expect(portForSecurity("smtp", "tls", "")).toBe(465);
  });
  it("keeps a port the user chose", () => {
    expect(portForSecurity("smtp", "starttls", "2525")).toBe(2525);
  });
});

describe("helpers", () => {
  it("parses ports and domains", () => {
    expect(parsePort(" 587 ")).toBe(587);
    expect(parsePort("0")).toBe(0);
    expect(parsePort("70000")).toBe(0);
    expect(parsePort("abc")).toBe(0);
    expect(domainOf("Jan@WP.pl ")).toBe("wp.pl");
    expect(domainOf("jan@wp")).toBe("");
    expect(domainOf("jan")).toBe("");
  });
  it("sums new mail and lists errors per account", () => {
    const r = summarize([
      { email: "a@wp.pl", added: 2, refreshed: 0, skipped: 0, folders: 3, error: "" },
      { email: "b@o2.pl", added: 0, refreshed: 0, skipped: 0, folders: 0, error: "LOGIN: NO" },
      { email: "c@gmail.com", added: 1, refreshed: 4, skipped: 0, folders: 1, error: "" },
    ]);
    expect(r).toEqual({ added: 3, errors: ["b@o2.pl: LOGIN: NO"] });
    expect(aliasId("Jan@WP.pl")).toBe("__acct_jan@wp.pl");
  });
});
