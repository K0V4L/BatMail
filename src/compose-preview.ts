/** "Preview" in the composer: the whole message as the recipient gets it, signature included. */
import { onLangChange, t } from "./i18n";
import { renderMessageHtml } from "./lib/html-message";

export interface PreviewedMessage {
  subject: string;
  /** Header lines: name and value. */
  headers: [string, string][];
  /** The HTML part that would be sent. */
  html: string;
}

export interface PreviewActions {
  /** Downloads a remote picture as a data: URL; null when it cannot be had. */
  image: (url: string) => Promise<string | null>;
  send: () => void;
}

/** A click on an address would start another message behind the preview. */
const FRAME_STYLE = 'a[href^="mailto:" i]{pointer-events:none}';

/** The document for the frame, with the pictures downloaded so far. */
export const previewDocument = (html: string, pictures: ReadonlyMap<string, string>) =>
  renderMessageHtml(html, { remote: (url) => pictures.get(url), style: FRAME_STYLE });

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  e.textContent = text;
  return e;
}

function build() {
  const root = el("dialog", "update-dialog send-preview");
  const subject = el("h2", "text-sm font-semibold");
  const headers = el("dl");
  const paper = el("div", "send-preview-paper");
  const note = el("p", "text-[11px] text-slate-600");
  note.setAttribute("role", "status");
  const button = "px-3 py-1.5 rounded border border-slate-300 bg-white hover:bg-slate-100 text-xs font-medium";
  const back = el("button", button);
  const send = el("button", "send-btn px-4 py-1.5 rounded bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-medium shadow-sm");
  back.type = send.type = "button";
  back.autofocus = true;
  const actions = el("div", "flex justify-end gap-2");
  actions.append(back, send);
  root.append(subject, headers, paper, note, actions);
  const label = () => {
    root.setAttribute("aria-label", t("pv.title"));
    back.textContent = t("pv.back");
    send.textContent = t("comp.send");
  };
  label();
  onLangChange(label);
  let onSend: () => void = () => undefined;
  back.addEventListener("click", () => root.close());
  send.addEventListener("click", () => { root.close(); onSend(); });
  // The message is not kept in the page once it is closed (it may be one to encrypt).
  root.addEventListener("close", () => { paper.replaceChildren(); headers.replaceChildren(); subject.textContent = ""; });
  document.body.append(root);
  return { root, subject, headers, paper, note, onSend: (run: () => void) => { onSend = run; } };
}

let dialog: ReturnType<typeof build> | null = null;

export async function showPreview(message: PreviewedMessage, actions: PreviewActions): Promise<void> {
  const d = (dialog ??= build());
  if (d.root.open) return;
  d.onSend(actions.send);
  d.subject.textContent = message.subject;
  d.headers.replaceChildren(...message.headers.flatMap(([name, value]) => [el("dt", "", `${name}:`), el("dd", "", value)]));

  const pictures = new Map<string, string>();
  const frame = el("iframe");
  // As in the reader: no scripts, and a clicked web link opens in the browser.
  frame.setAttribute("sandbox", "allow-same-origin allow-top-navigation-by-user-activation");
  frame.setAttribute("referrerpolicy", "no-referrer");
  frame.title = message.subject;
  const first = previewDocument(message.html, pictures);
  frame.srcdoc = first.document;
  d.paper.replaceChildren(frame);
  d.note.textContent = first.remote.length ? t("pv.loading") : "";
  d.root.showModal();
  if (!first.remote.length) return;

  await Promise.all(first.remote.map(async (url) => {
    const got = await actions.image(url);
    if (got) pictures.set(url, got);
  }));
  if (!frame.isConnected) return; // closed in the meantime
  const { document, blocked } = previewDocument(message.html, pictures);
  if (pictures.size) frame.srcdoc = document;
  d.note.textContent = blocked ? t("pv.failed", { n: blocked }) : t("pv.remote");
}
