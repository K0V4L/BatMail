import { describe, expect, it } from "vitest";
import { aliasId, domainOf, hostForProtocol, parsePort, portForSecurity, summarize } from "../src/lib/accounts";

describe("portForSecurity", () => {
  it("follows the encryption while the port is a usual one", () => {
    expect(portForSecurity("imap", "starttls", "993")).toBe(143);
    expect(portForSecurity("imap", "tls", "143")).toBe(993);
    expect(portForSecurity("smtp", "starttls", "465")).toBe(587);
    expect(portForSecurity("smtp", "tls", "")).toBe(465);
  });
  it("keeps a port the user chose", () => {
    expect(portForSecurity("smtp", "starttls", "2525")).toBe(2525);
    expect(portForSecurity("pop3", "tls", "1995")).toBe(1995);
  });
  it("switches the incoming port between IMAP and POP3", () => {
    expect(portForSecurity("pop3", "tls", "993")).toBe(995);
    expect(portForSecurity("pop3", "starttls", "143")).toBe(110);
    expect(portForSecurity("imap", "tls", "995")).toBe(993);
  });
});

describe("hostForProtocol", () => {
  it("swaps the usual prefix and leaves other names alone", () => {
    expect(hostForProtocol("pop3", "imap.wp.pl")).toBe("pop3.wp.pl");
    expect(hostForProtocol("imap", "pop3.wp.pl")).toBe("imap.wp.pl");
    expect(hostForProtocol("imap", "pop.gmx.com")).toBe("imap.gmx.com");
    expect(hostForProtocol("pop3", "poczta.interia.pl")).toBe("poczta.interia.pl");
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
      { email: "a@wp.pl", added: 2, refreshed: 0, skipped: 0, folders: 3, pushed: 0, removed: 0, error: "" },
      { email: "b@o2.pl", added: 0, refreshed: 0, skipped: 0, folders: 0, pushed: 0, removed: 0, error: "LOGIN: NO" },
      { email: "c@gmail.com", added: 1, refreshed: 4, skipped: 0, folders: 1, pushed: 0, removed: 0, error: "" },
    ]);
    expect(r).toEqual({ added: 3, errors: ["b@o2.pl: LOGIN: NO"] });
    expect(aliasId("Jan@WP.pl")).toBe("__acct_jan@wp.pl");
  });
});
