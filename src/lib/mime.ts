// Illustrative MIME preview. Actual outgoing MIME is built by the Rust SMTP backend.

/** RFC 2047 encoded-word for non-ASCII header text. */
export function encodeHeaderWord(value: string): string {
  if (/^[\x20-\x7e]*$/.test(value)) return value;
  const bytes = new TextEncoder().encode(value);
  let bin = "";
  bytes.forEach((b) => (bin += String.fromCharCode(b)));
  return `=?UTF-8?B?${btoa(bin)}?=`;
}

export function formatAddress(name: string, email: string): string {
  if (!name) return `<${email}>`;
  const display = /^[\x20-\x7e]*$/.test(name) ? `"${name.replace(/(["\\])/g, "\\$1")}"` : encodeHeaderWord(name);
  return `${display} <${email}>`;
}

export function toBase64Url(str: string): string {
  const bytes = new TextEncoder().encode(str);
  let bin = "";
  bytes.forEach((b) => (bin += String.fromCharCode(b)));
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function randomToken(len = 16): string {
  const a = new Uint8Array(len);
  crypto.getRandomValues(a);
  return Array.from(a, (b) => b.toString(16).padStart(2, "0")).join("");
}

export interface MimeInput {
  fromName: string;
  fromEmail: string;
  to: string;
  /** Cc header; Bcc never appears in the message. */
  cc?: string;
  subject: string;
  bodyText: string;
  bodyHtml: string;
  inReplyTo?: string;
  /** Full References chain of the parent message, oldest first. */
  references?: string[];
  date?: Date;
  messageId?: string;
  boundarySeed?: string;
}

export function buildMime(m: MimeInput): string {
  const seed = m.boundarySeed ?? randomToken(8);
  const rel = `bm_rel_${seed}`;
  const alt = `bm_alt_${seed}`;
  const domain = m.fromEmail.split("@")[1] || "localhost";
  const headers = [
    `Date: ${(m.date ?? new Date()).toUTCString().replace("GMT", "+0000")}`,
    `Message-ID: ${m.messageId ?? `<${randomToken()}@${domain}>`}`,
    `From: ${formatAddress(m.fromName, m.fromEmail)}`,
    `To: ${m.to}`,
    ...(m.cc ? [`Cc: ${m.cc}`] : []),
    `Subject: ${encodeHeaderWord(m.subject)}`,
  ];
  if (m.inReplyTo) {
    const refs = [...(m.references ?? []).filter((r) => r !== m.inReplyTo), m.inReplyTo];
    headers.push(`In-Reply-To: ${m.inReplyTo}`, `References: ${refs.join(" ")}`);
  }
  headers.push("MIME-Version: 1.0", `Content-Type: multipart/related; boundary="${rel}"`);
  return [
    ...headers, "",
    `--${rel}`, `Content-Type: multipart/alternative; boundary="${alt}"`, "",
    `--${alt}`, 'Content-Type: text/plain; charset="UTF-8"', "Content-Transfer-Encoding: 8bit", "", m.bodyText, "",
    `--${alt}`, 'Content-Type: text/html; charset="UTF-8"', "Content-Transfer-Encoding: 8bit", "", m.bodyHtml, "",
    `--${alt}--`,
    `--${rel}`, 'Content-Type: image/png; name="logo.png"', "Content-ID: <company_logo>",
    'Content-Disposition: inline; filename="logo.png"', "Content-Transfer-Encoding: base64", "",
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    `--${rel}--`,
  ].join("\r\n");
}
