import { html } from "./lib/html";
import { t } from "./i18n";
import { confirmed } from "./lib/confirm";

/** Covers the window until `unlock` accepts the password or the user starts with an empty mailbox. */
export function askAppPassword(unlock: (password: string) => Promise<void>, startOver: () => Promise<string>): Promise<void> {
  return new Promise((resolve) => {
    const cover = document.createElement("div");
    cover.id = "lock-screen";
    cover.className = "fixed inset-0 z-[100] flex items-center justify-center bg-slate-100 text-slate-800";
    cover.innerHTML = html`<form class="w-80 bg-white border border-slate-200 rounded-lg shadow-xl p-5 space-y-3 text-xs">
      <h1 class="text-sm font-semibold text-slate-900">${t("al.locked")}</h1>
      <label class="block text-slate-600">${t("al.password")}
        <input id="lock-password" type="password" autocomplete="off" class="block w-full mt-1 bg-white border border-slate-300 rounded px-2 py-1.5" /></label>
      <p id="lock-status" class="text-red-600 min-h-[1rem]" role="alert"></p>
      <button class="w-full px-3 py-1.5 rounded bg-blue-600 hover:bg-blue-700 text-white font-medium">${t("al.unlock")}</button>
      <button type="button" id="lock-forgot" class="w-full underline text-slate-500">${t("al.forgot")}</button>
    </form>`.value;
    document.body.append(cover);
    const field = cover.querySelector<HTMLInputElement>("#lock-password")!;
    const button = cover.querySelector("button")!;
    const status = cover.querySelector<HTMLElement>("#lock-status")!;
    const failed = (err: unknown): void => { status.textContent = String(err instanceof Error ? err.message : err); };
    field.focus();
    cover.querySelector("#lock-forgot")!.addEventListener("click", async () => {
      if (!await confirmed(t("al.forgotConfirm"))) return;
      startOver().then((path) => {
        alert(t("al.startedOver", { path }));
        cover.remove();
        resolve();
      }, failed);
    });
    cover.querySelector("form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      if (button.disabled) return;
      button.disabled = true;
      status.textContent = "";
      unlock(field.value).then(() => { cover.remove(); resolve(); }, (err) => {
        failed(err);
        button.disabled = false;
        field.select();
      });
    });
  });
}
