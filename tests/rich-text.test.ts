// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { cleanRich, isFormatted, richFromText, textFromRich, withSignatureRich } from "../src/lib/rich-text";
import { SIGNATURE_MARKER } from "../src/lib/templates";

const PNG = "data:image/png;base64,iVBORw0K";

describe("formatted text of the composer", () => {
  it("keeps formatting and drops everything active or remote", () => {
    const out = cleanRich(`<style>x{}</style><p onclick="x()" class="a" style="color: red; position: fixed"><b>Hej</b> <script>1</script>
      <a href="javascript:x()">zły</a> <a href="https://a.pl" target="_top">dobry</a><img src="https://t.pl/x.gif"><img src="${PNG}" onerror="x()"></p><center>c</center>`);
    expect(out).toContain('<p style="color: red"><b>Hej</b>');
    expect(out).toContain("<a>zły</a>");
    expect(out).toContain('<a href="https://a.pl">dobry</a>');
    expect(out).toContain(`<img src="${PNG}">`);
    expect(out).not.toMatch(/script|onclick|onerror|t\.pl|class|<style|center|position/);
  });

  it("turns text into HTML and back without a change", () => {
    const text = "Cześć <Anno>,\n\nodpowiadam niżej\n> pierwsza\n> \n>> starsza\nkoniec";
    expect(textFromRich(richFromText(text))).toBe(text);
    expect(richFromText(text).match(/<blockquote/g)).toHaveLength(2);
    expect(textFromRich(richFromText("a\n"))).toBe("a\n");
    expect(textFromRich(richFromText(""))).toBe("");
  });

  it("writes lists, links and line breaks as text", () => {
    expect(textFromRich('Raz<br>dwa<div>trzy</div><ul><li>a</li><li>b</li></ul><ol><li>c</li><li>d</li></ol><a href="https://a.pl/x">tu</a>'))
      .toBe("Raz\ndwa\ntrzy\n- a\n- b\n1. c\n2. d\ntu <https://a.pl/x>");
    expect(textFromRich('<a href="https://a.pl">https://a.pl</a> <b>x</b>')).toBe("https://a.pl x");
  });

  it("knows whether plain text would lose something", () => {
    expect(isFormatted(richFromText("a\n> b"))).toBe(false);
    expect(isFormatted("<div><b>a</b></div>")).toBe(true);
    expect(isFormatted('<div style="text-align: center">a</div>')).toBe(true);
  });

  it("puts the signature at the marker, above the quotation or at the end", () => {
    const sig = (rich: string, placement: "above_quote" | "below_quote") => withSignatureRich(rich, "Jan", "<i>Jan</i>", "s1", placement);
    const own = '<div data-sig-id="s1"><i>Jan</i></div>';
    expect(sig(richFromText(`a\n${SIGNATURE_MARKER}\nb`), "below_quote").html).toBe(`<div>a</div><div>${own}</div><div>b</div>`);
    const quoted = sig(richFromText("a & b\n> q"), "above_quote");
    expect(quoted.html).toMatch(/^<div>a &amp; b<\/div><div data-sig-id="s1"><i>Jan<\/i><\/div><blockquote/);
    expect(quoted.text).toBe("a & b\n\n-- \nJan\n\n> q");
    expect(sig("<b>a</b>", "below_quote").html).toBe(`<b>a</b>\n${own}`);
  });
});
