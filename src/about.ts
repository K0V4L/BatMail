/** "About StormBox" window (Help menu): name, version, runtime and the author line. */
import { isTauri } from "@tauri-apps/api/core";
import { onLangChange, t } from "./i18n";

export const AUTHOR = "Storm32@Robert Magdziarz";
export const REPO_URL = "https://github.com/K0V4L/BatMail";
export const PRIVACY_URL = `${REPO_URL}/blob/main/PRIVACY.md`;

/** Opens in the default browser: the app stops navigation to the web and hands the address over. */
export function openPrivacyPolicy(): void {
  if (isTauri()) location.assign(PRIVACY_URL);
  else window.open(PRIVACY_URL, "_blank", "noopener");
}

let root: HTMLDialogElement | null = null;
let fill: (version: string, runtime: string) => void = () => {};

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  e.textContent = text;
  return e;
}

function build(): HTMLDialogElement {
  const d = el("dialog", "update-dialog about-dialog");
  const logo = el("img", "block w-full rounded-lg mb-3");
  logo.src = "/stormbox-logo.jpg";
  logo.alt = "";
  logo.draggable = false;
  const name = el("h2", "text-base font-semibold text-slate-800 text-center", "StormBox");
  const version = el("p", "text-xs text-slate-600 text-center mb-2");
  const tagline = el("p", "text-xs text-slate-700 text-center mb-3");
  const author = el("p", "text-xs text-slate-700 text-center");
  const copy = el("p", "text-[11px] text-slate-500 text-center mt-1");
  const repo = el("p", "text-[11px] text-slate-500 text-center mt-1 select-text", REPO_URL);
  const actions = el("div", "flex justify-center mt-3");
  const close = el("button", "px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white text-xs font-medium");
  close.type = "button";
  close.addEventListener("click", () => d.close());
  actions.append(close);
  d.append(logo, name, version, tagline, author, copy, repo, actions);

  let last = { version: "", runtime: "" };
  fill = (v, r) => {
    last = { version: v, runtime: r };
    d.setAttribute("aria-label", t("ab.title"));
    version.textContent = t("ab.version", { version: v || "?", runtime: r });
    tagline.textContent = t("ab.tagline");
    author.textContent = t("ab.author", { author: AUTHOR });
    copy.textContent = t("ab.copyright", { year: String(new Date().getFullYear()), author: AUTHOR });
    close.textContent = t("ab.close");
  };
  onLangChange(() => fill(last.version, last.runtime));
  document.body.appendChild(d);
  return d;
}

export function showAbout(version: string, runtime: string): void {
  root ??= build();
  fill(version, runtime);
  if (!root.open) root.showModal();
}
