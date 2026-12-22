// Printing: the messages are laid out in #print-area, the only part of the window shown on paper.
// The system print dialog also saves them as PDF.

export interface PrintedMessage {
  subject: string;
  /** Header lines: name and value. */
  headers: [string, string][];
  /** Sanitised document from `renderMessageHtml`; null prints `text`. */
  html: string | null;
  text: string;
}

const HOST_STYLE = `:host{display:block}
.bm-body{overflow-wrap:break-word}
img,table{max-width:100%}
img,tr{break-inside:avoid}`;

/** A page style of the message aims at `body`, which here is an element of its own. */
export const bodyRules = (css: string): string => css.replace(/(^|[\s,{}>])(?:html|body)(?=[\s,{.#:>[]|$)/gi, "$1.bm-body");

/**
 * The message in a shadow root, so its styles stay out of the app and the app's out of it. It must
 * already be sanitised: unlike in the reader there is no sandboxed frame here (frames are cut off
 * at the end of a page).
 */
function htmlBody(source: string): HTMLElement {
  const doc = new DOMParser().parseFromString(source, "text/html");
  const host = document.createElement("div");
  const root = host.attachShadow({ mode: "open" });
  const own = document.createElement("style");
  own.textContent = HOST_STYLE;
  const body = document.createElement("div");
  body.className = `bm-body ${doc.body.className}`;
  body.setAttribute("style", doc.body.getAttribute("style") ?? "");
  const background = doc.body.getAttribute("bgcolor");
  if (background) body.style.backgroundColor = background;
  const styles = Array.from(doc.querySelectorAll("style"));
  for (const s of styles) { s.textContent = bodyRules(s.textContent ?? ""); s.remove(); }
  body.append(...Array.from(doc.body.childNodes));
  root.append(...styles, own, body);
  return host;
}

/** Fills the print area; every message starts on a new page. */
export function layOut(area: HTMLElement, messages: readonly PrintedMessage[]): void {
  area.replaceChildren(...messages.map((m) => {
    const page = document.createElement("article");
    const title = document.createElement("h1");
    title.textContent = m.subject;
    const headers = document.createElement("dl");
    for (const [name, value] of m.headers) {
      const dt = document.createElement("dt");
      dt.textContent = `${name}:`;
      const dd = document.createElement("dd");
      dd.textContent = value;
      headers.append(dt, dd);
    }
    let body: HTMLElement;
    if (m.html !== null) body = htmlBody(m.html);
    else {
      body = document.createElement("pre");
      body.textContent = m.text;
    }
    page.append(title, headers, body);
    return page;
  }));
}

/** Pictures are data: URLs, but still have to be decoded before the page is drawn. */
export async function imagesReady(area: HTMLElement): Promise<void> {
  const images = Array.from(area.querySelectorAll("*")).flatMap((el) => Array.from(el.shadowRoot?.querySelectorAll("img[src]") ?? [])) as HTMLImageElement[];
  await Promise.all(images.map((i) => i.decode().catch(() => undefined)));
}
