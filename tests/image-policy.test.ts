import { describe, expect, it } from "vitest";
import { emptyPolicy, parsePolicy, trustFor, withDomain, withSender } from "../src/lib/image-policy";

describe("image policy", () => {
  it("blocks by default and trusts senders and domains", () => {
    let p = emptyPolicy();
    expect(trustFor(p, "news@shop.example")).toBeNull();
    p = withSender(p, "News@Shop.example", true);
    expect(trustFor(p, "news@shop.example")).toBe("sender");
    expect(trustFor(p, "other@shop.example")).toBeNull();
    p = withDomain(p, "shop.example", true);
    expect(trustFor(p, "other@mail.shop.example")).toBe("domain");
    expect(trustFor(p, "x@evilshop.example")).toBeNull();
    p = withSender(withDomain(p, "shop.example", false), "news@shop.example", false);
    expect(p).toEqual(emptyPolicy());
    expect(trustFor({ ...p, always: true }, "anyone@x.pl")).toBe("always");
  });

  it("survives broken settings", () => {
    expect(parsePolicy("not json")).toEqual(emptyPolicy());
    expect(parsePolicy('{"always":"yes","senders":["A@b.pl",1,"a@b.pl"]}')).toEqual({ always: false, senders: ["a@b.pl"], domains: [] });
  });
});
