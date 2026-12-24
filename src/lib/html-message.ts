// HTML reader: turns the text/html part of a message into an inert document for a sandboxed
// iframe. Nothing is loaded from the network by the web view: remote images are either left out
// (the default, so the sender cannot tell the message was read) or replaced by data: URLs that
// the Image Download Manager fetched through the Rust side.

/** Policy put first in the document: no scripts, no forms, images only as data: URLs. */
export const MESSAGE_CSP = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'; frame-src 'none'";

/** Look of the document where the message sets nothing (mail is written for a white page). */
const BASE_STYLE = `html{background:#fff;color:#111;color-scheme:light}
body{margin:8px;font:13px/1.45 -apple-system,"Helvetica Neue",Helvetica,Arial,sans-serif;overflow-wrap:break-word}
img{max-width:100%}
img.bm-blocked{display:inline-block;border:1px dashed #b8c0cc;background:#f5f7fa;color:#68707c;font-size:11px;min-width:16px;min-height:16px}
a{cursor:pointer}
pre{white-space:pre-wrap}
.bm-warn{color:#b42318;font-weight:600;font-size:11px}`;

/** Elements removed with their content. */
const DROP = new Set([
  "script", "noscript", "iframe", "frame", "frameset", "object", "embed", "applet", "base", "link", "meta",
  "svg", "math", "template", "portal", "audio", "video", "source", "track", "param", "dialog", "title",
]);
/** Form controls: removed (a mail must not ask for a password). */
const CONTROLS = new Set(["input", "select", "textarea", "option", "optgroup", "datalist", "output", "keygen"]);
/** Attributes that load, submit or run something. */
const DROP_ATTR = new Set([
  "srcset", "srcdoc", "action", "formaction", "ping", "poster", "dynsrc", "lowsrc", "xlink:href", "http-equiv",
  "integrity", "crossorigin", "autofocus", "contenteditable", "target", "download", "usemap", "longdesc", "codebase",
  "data", "manifest", "nonce",
]);

const REMOTE = /^\s*(?:https?:)?\/\//i;
/** True for a URL the web view would fetch from the network. */
export const isRemote = (url: string): boolean => REMOTE.test(url);
/** `//host/x` (protocol-relative) is fetched over https. */
export const normalizeRemote = (url: string): string => {
  const u = url.trim();
  return u.startsWith("//") ? `https:${u}` : u;
};

const SAFE_DATA_IMAGE = /^\s*data:image\/(?:png|jpe?g|gif|webp|bmp|x-icon|vnd\.microsoft\.icon|svg\+xml|avif)[;,]/i;
/** A data: image URL with nothing but base64 after the type (or URL-safe characters). */
export const SAFE_DATA_URL = /^data:image\/[a-z0-9.+-]+(?:;[a-z0-9=.+-]+)*(?:;base64)?,[A-Za-z0-9+/=%._~-]*$/i;
const SAFE_LINK = /^\s*(?:https?:|mailto:|#)/i;

export interface RenderOptions {
  /** data: URL of an inline image by Content-ID (lowercase, without `<>`), if it is known. */
  cid?: (contentId: string) => string | undefined;
  /** data: URL of a remote image that was downloaded; `undefined` leaves it blocked. */
  remote?: (url: string) => string | undefined;
  /** More CSS for the document, from the app. */
  style?: string;
}

export interface RenderedMessage {
  /** Complete document for `iframe.srcdoc`. */
  document: string;
  /** Every distinct remote image URL in the message (normalised), shown or not. */
  remote: string[];
  /** How many of them stayed blocked. */
  blocked: number;
}

/** Content-ID from a `cid:` URL: percent-decoded, lowercase, without `<>`. */
export function cidOf(url: string): string | null {
  const m = /^\s*cid:(.+)$/i.exec(url);
  if (!m) return null;
  let id = m[1].trim();
  try { id = decodeURIComponent(id); } catch { /* keep as written */ }
  return id.replace(/^<|>$/g, "").toLowerCase();
}

/** Rewrites url(...) in CSS and drops what can load or run code. */
function cleanCss(css: string, image: (url: string) => string | null): string {
  return css
    .replace(/@import\b[^;]*;?/gi, "")
    .replace(/expression\s*\(/gi, "invalid(")
    .replace(/-moz-binding\s*:/gi, "invalid:")
    .replace(/behavior\s*:/gi, "invalid:")
    .replace(/url\(\s*(['"]?)(.*?)\1\s*\)/gi, (_m, _q: string, url: string) => {
      const out = image(url);
      // Inside a <style> element the text is written out raw: only a well-formed data: URL
      // may go in, so nothing from outside can close the element.
      return out && SAFE_DATA_URL.test(out) ? `url("${out}")` : "none";
    });
}

/**
 * Sanitises the HTML of a message. Defence in depth: the iframe is sandboxed without scripts and
 * the document carries a content policy, and on top of that everything active is removed here.
 */
export function renderMessageHtml(source: string, options: RenderOptions = {}): RenderedMessage {
  const doc = new DOMParser().parseFromString(source, "text/html");
  const remote = new Set<string>();
  const blocked = new Set<string>();

  /** What an image reference becomes: a data: URL, or null when it stays out. */
  const image = (raw: string): string | null => {
    const url = raw.trim();
    if (!url) return null;
    const cid = cidOf(url);
    if (cid !== null) return options.cid?.(cid) ?? null;
    if (SAFE_DATA_IMAGE.test(url)) return url;
    if (isRemote(url)) {
      const abs = normalizeRemote(url);
      remote.add(abs);
      const got = options.remote?.(abs);
      if (!got) blocked.add(abs);
      return got ?? null;
    }
    return null;
  };

  for (const el of Array.from(doc.querySelectorAll("*"))) {
    if (!el.isConnected) continue;
    const tag = el.localName;
    if (DROP.has(tag) || CONTROLS.has(tag)) { el.remove(); continue; }
    if (tag === "form" || tag === "button" || tag === "label" || tag === "fieldset" || tag === "legend") {
      // Keep the text, lose the behaviour.
      const span = doc.createElement(tag === "form" || tag === "fieldset" ? "div" : "span");
      span.append(...Array.from(el.childNodes));
      el.replaceWith(span);
      continue;
    }
    if (tag === "style") {
      el.textContent = cleanCss(el.textContent ?? "", image);
      continue;
    }
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      if (name === "target") { if (el.getAttribute("target") !== "_top") el.removeAttribute(attr.name); continue; }
      if (name.startsWith("on") || DROP_ATTR.has(name) || name.includes(":")) { el.removeAttribute(attr.name); continue; }
      if (name === "style") { el.setAttribute("style", cleanCss(attr.value, image)); continue; }
      if (name === "href") {
        if (SAFE_LINK.test(attr.value) && (tag === "a" || tag === "area")) {
          el.setAttribute("rel", "noopener noreferrer");
          // The real address on hover. A click asks to navigate the whole window (the only way
          // out of a frame without scripts); the app stops that navigation and opens the
          // address in the browser, or mailto: in the composer.
          if (!attr.value.trim().startsWith("#")) {
            el.setAttribute("title", attr.value.trim());
            el.setAttribute("target", "_top");
          }
        } else {
          el.removeAttribute(attr.name);
        }
        continue;
      }
      if (name === "background") {
        const out = image(attr.value);
        if (out) el.setAttribute("background", out); else el.removeAttribute(attr.name);
        continue;
      }
      if (name === "src") {
        const out = tag === "img" ? image(attr.value) : null;
        if (out) {
          el.setAttribute("src", out);
        } else {
          el.removeAttribute("src");
          if (tag === "img") {
            const w = parseInt(el.getAttribute("width") ?? "", 10);
            const h = parseInt(el.getAttribute("height") ?? "", 10);
            // A 1×1 picture is a read receipt, not content: nothing to show.
            if ((w >= 0 && w <= 2) || (h >= 0 && h <= 2)) { el.remove(); break; }
            el.classList.add("bm-blocked");
          }
        }
      }
    }
  }

  // Link text that shows one address while the link leads elsewhere gets the real host next to it.
  for (const a of Array.from(doc.querySelectorAll("a[href]"))) {
    const href = a.getAttribute("href") ?? "";
    if (deceptiveLink(a.textContent ?? "", href)) {
      const warn = doc.createElement("span");
      warn.className = "bm-warn";
      warn.textContent = ` [⚠ ${hostOf(href) ?? href}]`;
      a.after(warn);
    }
  }

  const head = doc.head;
  const meta = (attrs: Record<string, string>) => {
    const m = doc.createElement("meta");
    for (const [k, v] of Object.entries(attrs)) m.setAttribute(k, v);
    return m;
  };
  const base = doc.createElement("style");
  base.textContent = BASE_STYLE + (options.style ?? "");
  head.prepend(
    meta({ "http-equiv": "Content-Security-Policy", content: MESSAGE_CSP }),
    meta({ name: "referrer", content: "no-referrer" }),
    base,
  );
  return {
    document: `<!DOCTYPE html>${doc.documentElement.outerHTML}`,
    remote: [...remote],
    blocked: blocked.size,
  };
}

/** Host of a web address (without `www.`), or null. */
export function hostOf(url: string): string | null {
  const m = /^\s*(?:https?:\/\/)?((?:[\w-]+\.)+[a-z]{2,})(?:[/:?#]|\s*$)/i.exec(url.trim());
  return m ? m[1].toLowerCase().replace(/^www\./, "") : null;
}

/**
 * Link text that shows one web address while the link goes to another host (phishing):
 * "https://bank.pl" pointing at "https://bank.pl.evil.example".
 */
export function deceptiveLink(text: string, href: string): boolean {
  const shown = /^\s*(?:https?:\/\/|www\.)/i.test(text) ? hostOf(text) : null;
  const target = /^\s*https?:\/\//i.test(href) ? hostOf(href) : null;
  return !!shown && !!target && shown !== target;
}
