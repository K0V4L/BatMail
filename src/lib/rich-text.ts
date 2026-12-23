// Formatted text of the HTML composer: what may be in it, and its plain text version.
import { escapeHtml } from "./html";
import { withSignature } from "./compose";
import { isQuoteLine, SIGNATURE_MARKER } from "./templates";
import type { Placement } from "./types";

/** Elements the editor keeps, with the attributes allowed on each. Others leave only their text. */
const KEEP: Record<string, string[]> = {
  a: ["href"], b: [], strong: [], i: [], em: [], u: [], s: [], strike: [], sub: [], sup: [], code: [], br: [], hr: [],
  p: [], div: [], span: [], font: ["color", "face", "size"], pre: [], blockquote: [], ul: [], ol: ["start"], li: [],
  h1: [], h2: [], h3: [], h4: [], img: ["src", "alt", "width", "height"],
  table: ["border", "cellpadding", "cellspacing", "width"], thead: [], tbody: [], tfoot: [], tr: [], td: ["colspan", "rowspan", "width"], th: ["colspan", "rowspan", "width"],
};
const DROP = new Set(["script", "style", "template", "noscript", "iframe", "object", "embed", "svg", "math", "head", "title", "meta", "link", "input", "select", "textarea"]);
const STYLES = ["color", "background-color", "font-family", "font-size", "font-weight", "font-style", "text-decoration", "text-decoration-line", "text-align", "margin-left", "padding-left", "border-left"];
const LINK = /^(?:https?:|mailto:)/i;
/** Pictures only as data already in the message: one on a server would tell who opened the mail. */
const PICTURE = /^data:image\/(?:png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$/;

const parse = (html: string) => new DOMParser().parseFromString(html, "text/html").body;

/** HTML from the clipboard, a draft or an old message, reduced to plain formatting. */
export function cleanRich(source: string): string {
  const body = parse(source);
  for (const el of [...body.querySelectorAll("*")]) {
    if (!body.contains(el)) continue;
    const tag = el.localName;
    if (DROP.has(tag)) { el.remove(); continue; }
    const allowed = Object.hasOwn(KEEP, tag) ? KEEP[tag] : undefined;
    if (!allowed) { el.replaceWith(...el.childNodes); continue; }
    const style = (el as HTMLElement).style;
    const css = STYLES.map((p) => [p, style.getPropertyValue(p)]).filter(([, v]) => v && !/url\(|expression|var\(/i.test(v)).map(([p, v]) => `${p}: ${v}`).join("; ");
    for (const a of [...el.attributes]) if (!allowed.includes(a.name)) el.removeAttribute(a.name);
    if (css) el.setAttribute("style", css);
    if (tag === "a" && !LINK.test(el.getAttribute("href")?.trim() ?? "")) el.removeAttribute("href");
    if (tag === "img" && !PICTURE.test(el.getAttribute("src") ?? "")) el.remove();
  }
  for (const c of [...body.childNodes]) if (c.nodeType === Node.COMMENT_NODE) c.remove();
  return body.innerHTML;
}

/** Plain text as formatted text: a line is a block, quoted lines become a quotation. */
export function richFromText(text: string): string {
  const out: string[] = [];
  let quote: string[] = [];
  const flush = () => {
    if (!quote.length) return;
    out.push(`<blockquote style="${QUOTE_STYLE}">${richFromText(quote.join("\n"))}</blockquote>`);
    quote = [];
  };
  for (const line of text.split("\n")) {
    if (isQuoteLine(line)) { quote.push(line.replace(/^\p{Lu}{0,3}> ?/u, "")); continue; }
    flush();
    out.push(`<div>${escapeHtml(line) || "<br>"}</div>`);
  }
  flush();
  return out.join("");
}
/** Mail programs without a style of their own for quotations show it as a line on the left. */
export const QUOTE_STYLE = "margin-left: 0; padding-left: 10px; border-left: 2px solid #b8c0cc";

const BLOCK = new Set(["p", "div", "pre", "blockquote", "ul", "ol", "li", "h1", "h2", "h3", "h4", "table", "tr", "hr"]);

/** The plain text version, for programs that show only that (and for templates, rules and search). */
export function textFromRich(source: string): string {
  const lines = (node: Node, pre: boolean): string[] => {
    const out: string[] = [""];
    /** The last line is finished: the next text starts a new one. */
    let ended = false;
    const add = (s: string) => { if (ended) { out.push(""); ended = false; } out[out.length - 1] += s; };
    let item = Number((node as Element).getAttribute?.("start") ?? 1);
    for (const c of node.childNodes) {
      if (c.nodeType === Node.TEXT_NODE) {
        const t = (c.textContent ?? "").replace(/\u00a0/g, " ");
        const parts = pre ? t.split("\n") : [t.replace(/[\t\r\n]+/g, " ")];
        parts.forEach((p, i) => { if (i) { if (ended) out.push(""); ended = true; } if (p) add(p); });
        continue;
      }
      if (c.nodeType !== Node.ELEMENT_NODE) continue;
      const el = c as Element;
      const tag = el.localName;
      if (tag === "br") { if (ended) out.push(""); ended = true; continue; }
      if (!BLOCK.has(tag)) {
        const inner = lines(el, pre);
        const href = tag === "a" ? el.getAttribute("href") ?? "" : "";
        const shown = inner.join(" ").trim();
        if (href && shown && !href.replace(/^mailto:/i, "").includes(shown) && !shown.includes(href)) inner[inner.length - 1] += ` <${href}>`;
        if (tag === "td" || tag === "th") inner[inner.length - 1] += " ";
        inner.forEach((l, i) => { if (i) { out.push(l); ended = false; } else if (l) add(l); });
        continue;
      }
      let inner = tag === "hr" ? ["-".repeat(40)] : lines(el, pre || tag === "pre");
      if (tag === "blockquote") inner = inner.map((l) => (l.startsWith(">") ? `>${l}` : `> ${l}`));
      if (tag === "li") {
        const mark = node.nodeName === "OL" ? `${item++}. ` : "- ";
        inner = inner.map((l, i) => (i ? " ".repeat(mark.length) : mark) + l);
      }
      const fresh = out.length === 1 && out[0] === "" && !ended;
      if (fresh) out.pop();
      out.push(...inner);
      ended = true;
    }
    return out;
  };
  return lines(parse(source), false).join("\n");
}

/** Whether the text has formatting that a switch to plain text would lose. */
export const isFormatted = (html: string): boolean => {
  const body = parse(html);
  return [...body.querySelectorAll("*")].some((el) => !["div", "br", "blockquote", "p"].includes(el.localName) || (el.localName !== "blockquote" && el.hasAttribute("style")));
};

/** Same as `withSignature` for formatted text. */
export function withSignatureRich(rich: string, sigText: string, sigHtml: string, sigId: string, placement: Placement) {
  const clean = cleanRich(rich);
  const { text } = withSignature(textFromRich(clean), sigText, sigHtml, sigId, placement);
  const sig = `<div data-sig-id="${escapeHtml(sigId)}">${sigHtml}</div>`;
  const at = clean.indexOf(SIGNATURE_MARKER);
  if (at >= 0) {
    const strip = (s: string) => s.split(SIGNATURE_MARKER).join("");
    return { text, html: strip(clean.slice(0, at)) + sig + strip(clean.slice(at)) };
  }
  if (placement === "above_quote") {
    const body = parse(clean);
    const quote = [...body.children].find((c) => c.matches("blockquote") || c.querySelector("blockquote"));
    if (quote) {
      // Split around the quotation, so the signature's own HTML goes in untouched.
      const before = [...body.childNodes].slice(0, [...body.childNodes].indexOf(quote)).map(outer).join("");
      return { text, html: before + sig + clean.slice(before.length) };
    }
  }
  return { text, html: `${clean}\n${sig}` };
}

/** My own message without the signature StormBox put there; the composer adds one again. */
export function withoutRichSignature(html: string): string {
  const body = parse(html);
  body.querySelectorAll("[data-sig-id]").forEach((s) => s.remove());
  return body.innerHTML;
}

const outer = (n: Node): string => (n.nodeType === Node.ELEMENT_NODE ? (n as Element).outerHTML : escapeText(n.textContent ?? ""));
/** The way innerHTML writes text. */
const escapeText = (s: string): string => s.replace(/&/g, "&amp;").replace(/\u00a0/g, "&nbsp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
