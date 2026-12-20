import { describe, expect, it } from "vitest";
import { attachmentIcon, blobType, blockedRemoteCount, decodeText, htmlPreviewDocument, HTML_PREVIEW_CSP, previewKind } from "../src/lib/attachment-preview";

describe("attachment preview", () => {
  it("chooses the preview by MIME type, then by extension", () => {
    expect(previewKind("faktura.html", "text/html; charset=UTF-8")).toBe("html");
    expect(previewKind("strona.HTM", "application/octet-stream")).toBe("html");
    expect(previewKind("umowa.pdf", "application/octet-stream")).toBe("pdf");
    expect(previewKind("foto.JPG", "application/octet-stream")).toBe("image");
    expect(previewKind("x", "image/png")).toBe("image");
    expect(previewKind("logo.svg", "image/svg+xml")).toBe("none");
    expect(previewKind("dane.csv", "application/vnd.ms-excel")).toBe("text");
    expect(previewKind("notatka", "text/plain")).toBe("text");
    expect(previewKind("arch.zip", "application/zip")).toBe("none");
  });

  it("gives the web view a type it can render", () => {
    expect(blobType("pdf", "a.pdf", "application/octet-stream")).toBe("application/pdf");
    expect(blobType("image", "a.jpeg", "application/octet-stream")).toBe("image/jpeg");
    expect(blobType("image", "a", "image/gif")).toBe("image/gif");
  });

  it("decodes Polish text in the declared charset", () => {
    const cp1250 = new Uint8Array([0xb3, 0xb9, 0x9c]); // łąś
    expect(decodeText(cp1250, "text/plain; charset=windows-1250")).toBe("łąś");
    const html = new TextEncoder().encode('<meta charset="iso-8859-2">');
    expect(decodeText(new Uint8Array([...html, 0xb3]), "text/html", true).endsWith("ł")).toBe(true);
    expect(decodeText(new TextEncoder().encode("zażółć"), "text/plain")).toBe("zażółć");
    expect(decodeText(new TextEncoder().encode("ok"), "text/plain; charset=nonsense")).toBe("ok");
  });

  it("puts a blocking policy in front of the attachment's HTML", () => {
    const doc = htmlPreviewDocument("<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"script-src *\"></head><script>x()</script></html>");
    expect(doc.indexOf(HTML_PREVIEW_CSP)).toBeLessThan(doc.indexOf("script-src *"));
    expect(HTML_PREVIEW_CSP).toContain("default-src 'none'");
    expect(HTML_PREVIEW_CSP).not.toMatch(/script-src|https?:/);
  });

  it("counts remote images that will not load", () => {
    expect(blockedRemoteCount('<img src="https://t.example/p.gif"><img src="data:image/png;base64,AA"><div style="background:url(//x.y/z)">')).toBe(2);
  });

  it("marks risky files with a warning icon", () => {
    expect(attachmentIcon("x.app", "application/octet-stream", true)).toBe("⚠️");
    expect(attachmentIcon("x.pdf", "application/pdf", false)).toBe("📕");
  });
});
