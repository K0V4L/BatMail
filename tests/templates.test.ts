import { describe, expect, it } from "vitest";
import fixtures from "./fixtures/templates.json";
import { withSignature } from "../src/lib/compose";
import { expandTemplateLocal, quote, SIGNATURE_MARKER, type MacroContext } from "../src/lib/templates";

describe("template macros (TS fallback)", () => {
  // Same fixtures as crates/batmail-core/src/templates.rs.
  for (const c of fixtures) {
    it(c.name, () => {
      const e = expandTemplateLocal(c.template, c.context as MacroContext);
      expect(e.text).toBe(c.expected_text);
      expect(e.cursor).toBe(c.expected_cursor);
      expect(e.attach).toEqual((c as { expected_attach?: string[] }).expected_attach ?? []);
    });
  }
  it("quotes lines and nests existing quotes", () => {
    expect(quote("a\r\n\r\nb\n\n")).toBe("> a\n>\n> b");
    expect(quote("> już cytat\nnowa")).toBe(">> już cytat\n> nowa");
  });
});

describe("signature placement", () => {
  const sig = (body: string, placement: "above_quote" | "below_quote") =>
    withSignature(body, "Jan", "<b>Jan</b>", "sig1", placement);

  it("replaces the %Signature marker in place", () => {
    const r = sig(`Hej\n\n${SIGNATURE_MARKER}\n\n> cytat`, "below_quote");
    expect(r.text).toBe("Hej\n\n-- \nJan\n\n> cytat");
    expect(r.html).toContain('data-sig-id="sig1"');
  });
  it.each([[1, 0], [2, 1], [4, 3]])("%i line ends before the signature leave %i empty lines", (ends, empty) => {
    const r = sig(`Hej${"\n".repeat(ends)}${SIGNATURE_MARKER}`, "below_quote");
    expect(r.html).toBe(`<div>Hej</div>${"<div><br></div>".repeat(empty)}\n<div data-sig-id="sig1"><b>Jan</b></div>`);
    expect(r.text).toBe(`Hej${"\n".repeat(Math.max(1, empty) + 1)}-- \nJan`);
  });
  it("keeps empty lines before the signature without a marker too", () => {
    expect(sig("Hej\n", "below_quote").html).toContain("<div>Hej</div><div><br></div>\n<div data-sig-id");
    expect(sig("Hej\n\n> cytat", "above_quote").html).toContain("<div>Hej</div><div><br></div>\n<div data-sig-id");
  });
  it("without a marker, above_quote puts the signature before the quote", () => {
    expect(sig("Hej\n> cytat", "above_quote").text).toBe("Hej\n\n-- \nJan\n\n> cytat");
  });
  it("without a marker, below_quote appends the signature", () => {
    expect(sig("Hej\n> cytat", "below_quote").text).toBe("Hej\n> cytat\n\n-- \nJan");
  });
  it("escapes the message body in HTML but keeps the signature markup", () => {
    const r = sig("<script>x</script>", "below_quote");
    expect(r.html).toContain("&lt;script&gt;x&lt;/script&gt;");
    expect(r.html).toContain("<b>Jan</b>");
  });
  it("a body that starts with the marker has no empty paragraph", () => {
    expect(sig(`${SIGNATURE_MARKER}\n\n> cytat`, "above_quote").text).toBe("-- \nJan\n\n> cytat");
  });
});
