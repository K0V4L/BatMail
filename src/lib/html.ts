export function escapeHtml(value: unknown): string {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/** Raw HTML that `html` must not escape. Only for markup we generated ourselves. */
export class SafeHtml {
  constructor(readonly value: string) {}
  toString(): string { return this.value; }
}

/** Tagged template: every interpolated value is escaped unless it is SafeHtml (or an array of them). */
export function html(strings: TemplateStringsArray, ...values: unknown[]): SafeHtml {
  let out = strings[0];
  values.forEach((v, i) => {
    const part = Array.isArray(v)
      ? v.map((x) => (x instanceof SafeHtml ? x.value : escapeHtml(x))).join("")
      : v instanceof SafeHtml ? v.value : escapeHtml(v);
    out += part + strings[i + 1];
  });
  return new SafeHtml(out);
}

/** For fields holding e-mail addresses, domains and servers: macOS must not capitalize or "correct" them. */
export const NO_AUTOCORRECT = new SafeHtml('autocapitalize="off" autocorrect="off" spellcheck="false"');
