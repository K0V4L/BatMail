// The composer's text field: plain (textarea) or formatted (contenteditable with a toolbar). The
// textarea always has the plain version, so everything that only reads text needs one path.
import { cleanRich, isFormatted, QUOTE_STYLE, richFromText, textFromRich } from "./lib/rich-text";
import { t } from "./i18n";
import { confirmed } from "./lib/confirm";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const plain = () => $<HTMLTextAreaElement>("comp-body");
const rich = () => $("comp-rich");
const KEY = "batmail.composeHtml";
/** Stands for the caret while text is turned into elements; private use, so not in real text. */
const CARET = "\uE0FF";

let onEdit: () => void = () => undefined;
let askLink: (current: string) => Promise<string | null> = async () => null;
let onError: (message: string) => void = () => undefined;

export const isRich = (): boolean => !rich().classList.contains("hidden");
/** What new messages start with: the last choice of the user. */
export const richByDefault = (): boolean => { try { return localStorage.getItem(KEY) === "1"; } catch { return false; } };

function show(on: boolean): void {
  rich().classList.toggle("hidden", !on);
  $("rich-tools").classList.toggle("hidden", !on);
  plain().classList.toggle("hidden", on);
  $<HTMLInputElement>("comp-html").checked = on;
}

/** `caret`: place in a plain text; a formatted one keeps the caret it has. Null: the end. */
export function focusBody(caret: number | null): void {
  if (isRich()) {
    if (caret !== null) { restore(); return; }
    rich().focus();
    const range = document.createRange();
    range.selectNodeContents(rich());
    range.collapse(false);
    select(range);
    return;
  }
  const body = plain();
  body.focus();
  // Offsets are in code points; textarea selection uses UTF-16 units.
  const unit = [...body.value].slice(0, caret ?? undefined).join("").length;
  body.setSelectionRange(unit, unit);
}

function select(range: Range): void {
  const sel = window.getSelection();
  sel?.removeAllRanges();
  sel?.addRange(range);
}

/** The caret goes where the marker is; false when there is none. */
function placeCaret(): boolean {
  const walker = document.createTreeWalker(rich(), NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
    const at = n.data.indexOf(CARET);
    if (at < 0) continue;
    n.deleteData(at, 1);
    const range = document.createRange();
    if (n.data) range.setStart(n, at);
    else {
      // An empty line needs a break to have a height.
      const line = n.parentElement!;
      n.replaceWith(document.createElement("br"));
      range.setStart(line, 0);
    }
    select(range);
    last = range.cloneRange();
    return true;
  }
  return false;
}

const withCaret = (text: string, caret: number | null): string => {
  if (caret === null) return text;
  const chars = [...text];
  return chars.slice(0, caret).join("") + CARET + chars.slice(caret).join("");
};

const sync = () => { plain().value = textFromRich(rich().innerHTML); };

/** A whole new text (template, plain draft). `asRich` picks the kind of the field. */
export function setBody(text: string, asRich: boolean, caret: number | null = null): void {
  show(asRich);
  plain().value = text;
  rich().innerHTML = asRich ? richFromText(withCaret(text, caret)) : "";
  last = null;
  if (asRich) placeCaret();
}

export function setRichBody(html: string): void {
  show(true);
  rich().innerHTML = cleanRich(html);
  sync();
}

export const bodyText = (): string => plain().value;
export const bodyHtml = (): string | undefined => (isRich() ? cleanRich(rich().innerHTML) : undefined);

/** Text before the caret, for expanding the name of a Quick Template. */
export function beforeCaret(): string {
  if (!isRich()) return plain().value.slice(0, plain().selectionStart);
  const sel = window.getSelection();
  const n = sel?.anchorNode;
  return n && rich().contains(n) && n.nodeType === Node.TEXT_NODE ? (n as Text).data.slice(0, sel.anchorOffset) : "";
}

/** Puts text at the caret in place of the selection and of `back` characters before it. */
export function insertText(text: string, back: number, caret: number | null): void {
  if (!isRich()) {
    const body = plain();
    const start = body.selectionStart - back;
    body.setRangeText(text, start, body.selectionEnd, "end");
    if (caret !== null) {
      const at = start + [...text].slice(0, caret).join("").length;
      body.setSelectionRange(at, at);
    }
    body.focus();
    return;
  }
  restore();
  const sel = window.getSelection();
  if (back && sel?.anchorNode?.nodeType === Node.TEXT_NODE) {
    const range = document.createRange();
    range.setStart(sel.anchorNode, sel.anchorOffset - back);
    range.setEnd(sel.anchorNode, sel.anchorOffset);
    select(range);
  }
  const marked = withCaret(text, caret);
  // One line stays in the line it is put into.
  document.execCommand("insertHTML", false, marked.includes("\n") ? richFromText(marked) : richFromText(marked).replace(/^<div>|<\/div>$/g, ""));
  placeCaret();
  edited();
}

/** Last place of the caret in the field: a click on a menu or a dialog takes the selection away. */
let last: Range | null = null;
function restore(): void {
  rich().focus();
  if (last && rich().contains(last.commonAncestorContainer)) select(last);
}

function edited(): void {
  sync();
  onEdit();
}

const MAX_PICTURE = 1024 * 1024;
const MAX_SIDE = 1600;
const dataUrl = (blob: Blob) => new Promise<string>((resolve, reject) => {
  const r = new FileReader();
  r.onload = () => resolve(String(r.result));
  r.onerror = () => reject(r.error);
  r.readAsDataURL(blob);
});

/** A large photo is made smaller: the draft is saved again after every pause in typing. */
async function pictureUrl(file: File): Promise<string> {
  if (file.size <= MAX_PICTURE && /^image\/(?:png|jpeg|gif|webp)$/.test(file.type)) return dataUrl(file);
  const bitmap = await createImageBitmap(file);
  const k = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(bitmap.width * k);
  canvas.height = Math.round(bitmap.height * k);
  const g = canvas.getContext("2d")!;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  return canvas.toDataURL("image/jpeg", 0.85);
}

async function insertPictures(files: File[]): Promise<void> {
  for (const file of files) {
    try {
      const url = await pictureUrl(file);
      restore();
      document.execCommand("insertHTML", false, cleanRich(`<img src="${url}">`));
    } catch {
      onError(t("rt.pictureFailed", { name: file.name }));
    }
  }
  edited();
}

async function run(command: string, value?: string): Promise<void> {
  if (command === "picture") { $("rich-picture").click(); return; }
  if (command === "createLink") {
    restore();
    const at = window.getSelection()?.anchorNode;
    const link = (at instanceof Element ? at : at?.parentElement)?.closest("a");
    const url = await askLink(link?.getAttribute("href") ?? "");
    if (url === null) { restore(); return; }
    restore();
    if (link) { const r = document.createRange(); r.selectNodeContents(link); select(r); }
    if (!url) document.execCommand("unlink");
    else if (window.getSelection()?.isCollapsed) {
      const a = document.createElement("a");
      a.href = url;
      a.textContent = url.replace(/^mailto:/i, "");
      document.execCommand("insertHTML", false, a.outerHTML);
    } else document.execCommand("createLink", false, url);
    edited();
    return;
  }
  restore();
  if (command === "removeFormat") {
    document.execCommand("removeFormat");
    document.execCommand("unlink");
    document.execCommand("formatBlock", false, "div");
  } else {
    document.execCommand("styleWithCSS", false, "true");
    document.execCommand(command, false, value);
    if (command === "formatBlock") for (const q of rich().querySelectorAll("blockquote:not([style])")) q.setAttribute("style", QUOTE_STYLE);
  }
  edited();
}

export function initBodyEditor(options: { edited: () => void; askLink: typeof askLink; error: typeof onError }): void {
  onEdit = options.edited;
  askLink = options.askLink;
  onError = options.error;
  const field = rich();
  document.execCommand("defaultParagraphSeparator", false, "div");
  field.addEventListener("input", edited);
  document.addEventListener("selectionchange", () => {
    const sel = window.getSelection();
    if (!sel?.rangeCount || !field.contains(sel.anchorNode)) return;
    last = sel.getRangeAt(0).cloneRange();
    for (const b of document.querySelectorAll<HTMLElement>("#rich-tools button[data-state]")) {
      b.setAttribute("aria-pressed", String(document.queryCommandState(b.dataset.rich!)));
    }
  });
  field.addEventListener("paste", (e) => {
    const data = e.clipboardData;
    if (!data) return;
    const pictures = [...data.files].filter((f) => f.type.startsWith("image/"));
    const html = data.getData("text/html");
    e.preventDefault();
    // A copied picture often comes with HTML that points to a server.
    if (pictures.length && !/\S/.test(textFromRich(html))) { void insertPictures(pictures); return; }
    const text = data.getData("text/plain").replace(/\r\n?/g, "\n");
    if (html) document.execCommand("insertHTML", false, cleanRich(html));
    else insertText(text, 0, null);
  });
  field.addEventListener("drop", (e) => {
    const pictures = [...(e.dataTransfer?.files ?? [])].filter((f) => f.type.startsWith("image/"));
    if (!e.dataTransfer?.files.length) return;
    e.preventDefault();
    if (pictures.length) void insertPictures(pictures);
  });
  field.addEventListener("click", (e) => { if ((e.target as HTMLElement).closest("a")) e.preventDefault(); });

  const tools = $("rich-tools");
  // The buttons must not take the caret away from the text.
  tools.addEventListener("mousedown", (e) => { if ((e.target as HTMLElement).closest("button")) e.preventDefault(); });
  tools.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("button[data-rich]");
    if (b) void run(b.dataset.rich!, b.dataset.value);
  });
  tools.addEventListener("change", (e) => {
    const c = e.target as HTMLInputElement | HTMLSelectElement;
    if (c.id === "rich-picture") {
      const files = [...((c as HTMLInputElement).files ?? [])];
      c.value = "";
      void insertPictures(files);
    } else if (c.dataset.rich) {
      void run(c.dataset.rich, c.value);
      if (c instanceof HTMLSelectElement) c.selectedIndex = 0;
    }
  });
  $("comp-html").addEventListener("change", async () => {
    const on = $<HTMLInputElement>("comp-html").checked;
    if (!on && isFormatted(rich().innerHTML) && !await confirmed(t("rt.confirmPlain"))) { show(true); return; }
    setBody(plain().value, on);
    try { localStorage.setItem(KEY, on ? "1" : "0"); } catch { /* storage unavailable */ }
    focusBody(0);
    onEdit();
  });
}

