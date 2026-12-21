// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { MESSAGE_CSP, cidOf, deceptiveLink, renderMessageHtml } from "../src/lib/html-message";

const body = (doc: string) => new DOMParser().parseFromString(doc, "text/html");

describe("renderMessageHtml", () => {
  it("puts the content policy first and removes everything active", () => {
    const { document } = renderMessageHtml(`<html><head><meta http-equiv="refresh" content="0;url=https://evil.example"><base href="https://evil.example/"><link rel="stylesheet" href="https://evil.example/a.css"><script>alert(1)</script></head>
      <body onload="alert(2)"><p onclick="x()" style="color:red">Hi</p><iframe src="https://evil.example"></iframe><object data="x.swf"></object>
      <form action="https://evil.example/login"><input name="password"><button formaction="https://e">Send</button></form>
      <a href="javascript:alert(3)">js</a><a href="https://example.com/x" target="_blank" ping="https://t">ok</a><svg><use href="https://e/x#a"/></svg></body></html>`);
    expect(document.startsWith("<!DOCTYPE html>")).toBe(true);
    const d = body(document);
    const first = d.head.firstElementChild!;
    expect(first.getAttribute("http-equiv")).toBe("Content-Security-Policy");
    expect(first.getAttribute("content")).toBe(MESSAGE_CSP);
    expect(d.querySelectorAll("meta[http-equiv]").length).toBe(1);
    for (const sel of ["script", "iframe", "object", "form", "input", "button", "base", "link", "svg"]) expect(d.querySelector(sel), sel).toBeNull();
    expect(d.body.getAttribute("onload")).toBeNull();
    expect(d.querySelector("p")!.getAttribute("onclick")).toBeNull();
    expect(d.querySelector("p")!.getAttribute("style")).toBe("color:red");
    expect(document).toContain("Send");
    const links = d.querySelectorAll("a");
    expect(links[0].hasAttribute("href")).toBe(false);
    expect(links[1].getAttribute("href")).toBe("https://example.com/x");
    expect(links[1].getAttribute("rel")).toBe("noopener noreferrer");
    expect(links[1].getAttribute("target")).toBe("_top");
    expect(links[1].getAttribute("title")).toBe("https://example.com/x");
    expect(links[1].hasAttribute("ping")).toBe(false);
  });

  it("blocks remote images by default and counts them", () => {
    const r = renderMessageHtml(`<img src="https://img.example/banner.png" alt="Banner" width="300">
      <img src="//cdn.example/logo.png"><img src="https://t.example/open.gif" width="1" height="1">
      <table><tr><td background="http://img.example/bg.jpg"></td></tr></table><div style="background:url('https://img.example/bg2.png') no-repeat">x</div>
      <style>@import url(https://e/x.css); .a{background-image:url(https://img.example/c.png)}</style>`);
    expect(r.remote.sort()).toEqual([
      "http://img.example/bg.jpg", "https://cdn.example/logo.png", "https://img.example/banner.png",
      "https://img.example/bg2.png", "https://img.example/c.png", "https://t.example/open.gif",
    ]);
    expect(r.blocked).toBe(6);
    expect(r.document).not.toMatch(/https?:\/\/(img|cdn|t)\.example/);
    expect(r.document).not.toContain("@import");
    const d = body(r.document);
    const imgs = d.querySelectorAll("img");
    expect(imgs.length).toBe(2); // the 1×1 tracker is gone
    expect(imgs[0].classList.contains("bm-blocked")).toBe(true);
    expect(imgs[0].getAttribute("alt")).toBe("Banner");
    expect(d.querySelector("div")!.getAttribute("style")).toContain("background:none no-repeat");
  });

  it("shows remote images the manager downloaded and inline cid: images", () => {
    const data = "data:image/png;base64,iVBORw0K";
    const r = renderMessageHtml(`<img src="https://img.example/a.png"><img src="https://img.example/b.png"><img src="cid:Logo@X"><img src="data:image/png;base64,AAAA"><img src="data:text/html,<script>">`, {
      remote: (u) => (u.endsWith("a.png") ? data : undefined),
      cid: (id) => (id === "logo@x" ? data : undefined),
    });
    expect(r.blocked).toBe(1);
    const srcs = Array.from(body(r.document).querySelectorAll("img")).map((i) => i.getAttribute("src"));
    expect(srcs).toEqual([data, null, data, "data:image/png;base64,AAAA", null]);
  });

  it("never lets a downloaded URL close a <style> element", () => {
    const r = renderMessageHtml(`<style>.a{background:url(https://img.example/x.png)}</style><p>t</p>`, {
      remote: () => "data:image/png</style><form action=https://e><input name=p></form>;base64,AAAA",
    });
    const d = body(r.document);
    expect(d.querySelector("form")).toBeNull();
    expect(r.document).toContain(".a{background:none}");
    const ok = renderMessageHtml(`<style>.a{background:url(https://img.example/x.png)}</style>`, { remote: () => "data:image/png;base64,iVBORw0K" });
    expect(ok.document).toContain('url("data:image/png;base64,iVBORw0K")');
  });

  it("reads Content-IDs from cid: URLs", () => {
    expect(cidOf("cid:%3Cpart1.abc%40mail%3E")).toBe("part1.abc@mail");
    expect(cidOf("CID:Image001.PNG@01D")).toBe("image001.png@01d");
    expect(cidOf("https://x")).toBeNull();
  });
});

describe("deceptive links", () => {
  it("get the real host next to them", () => {
    const d = body(renderMessageHtml(`<a href="https://mbank.pl.evil.example/l">https://mbank.pl</a> <a href="https://shop.example">Shop</a>`).document);
    expect(d.querySelectorAll(".bm-warn").length).toBe(1);
    expect(d.querySelector(".bm-warn")!.textContent).toBe(" [⚠ mbank.pl.evil.example]");
  });
});

describe("deceptiveLink", () => {
  it("flags link text showing another host than the target", () => {
    expect(deceptiveLink("https://mbank.pl", "https://mbank.pl.evil.example/login")).toBe(true);
    expect(deceptiveLink("www.bank.pl", "https://bank.pl/x")).toBe(false);
    expect(deceptiveLink("Zobacz ofertę", "https://example.com")).toBe(false);
    expect(deceptiveLink("https://example.com/a", "https://example.com/b")).toBe(false);
  });
});
