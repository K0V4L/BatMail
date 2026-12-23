// What StormBox can show inside the app for a received attachment, and how to show HTML safely.

export type PreviewKind = "html" | "image" | "pdf" | "text" | "none";

/** Largest text/HTML attachment rendered in the preview (bigger ones open in another app). */
export const MAX_TEXT_PREVIEW_BYTES = 2 * 1024 * 1024;

const IMAGE_EXT = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "heic", "heif", "tif", "tiff"]);
const TEXT_EXT = new Set(["txt", "log", "csv", "tsv", "md", "json", "xml", "ics", "vcf", "eml", "ini", "cfg", "conf", "yaml", "yml", "diff", "patch"]);
const IMAGE_TYPES: Record<string, string> = {
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", bmp: "image/bmp",
  ico: "image/x-icon", heic: "image/heic", heif: "image/heif", tif: "image/tiff", tiff: "image/tiff",
};

const ext = (filename: string) => filename.includes(".") ? filename.slice(filename.lastIndexOf(".") + 1).toLowerCase() : "";
const mime = (contentType: string) => contentType.split(";")[0].trim().toLowerCase();

/** Picks the preview by MIME type, falling back to the extension (mail often says application/octet-stream). */
export function previewKind(filename: string, contentType: string): PreviewKind {
  const m = mime(contentType);
  const e = ext(filename);
  if (m === "text/html" || m === "application/xhtml+xml" || e === "html" || e === "htm" || e === "xhtml") return "html";
  if (m === "application/pdf" || e === "pdf") return "pdf";
  // SVG can carry scripts and remote references; it is opened in another app instead.
  if ((m.startsWith("image/") && m !== "image/svg+xml") || IMAGE_EXT.has(e)) return "image";
  if (m.startsWith("text/") || m === "application/json" || m === "application/xml" || m === "message/rfc822" || TEXT_EXT.has(e)) return "text";
  return "none";
}

/** MIME type to give the Blob, so the web view renders it (octet-stream would not). */
export function blobType(kind: PreviewKind, filename: string, contentType: string): string {
  if (kind === "pdf") return "application/pdf";
  if (kind === "image") return mime(contentType).startsWith("image/") ? mime(contentType) : IMAGE_TYPES[ext(filename)] ?? "image/png";
  return "text/plain";
}

/** Emoji icon for the attachment bar, by kind of file. */
export function attachmentIcon(filename: string, contentType: string, risky: boolean): string {
  if (risky) return "⚠️";
  const e = ext(filename);
  const kind = previewKind(filename, contentType);
  if (kind === "html") return "🌐";
  if (kind === "pdf") return "📕";
  if (kind === "image") return "🖼️";
  if (["zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "tar"].includes(e)) return "🗜️";
  if (["doc", "docx", "odt", "rtf", "pages"].includes(e)) return "📝";
  if (["xls", "xlsx", "ods", "numbers"].includes(e) || e === "csv") return "📊";
  if (["ppt", "pptx", "odp", "key"].includes(e)) return "📽️";
  if (["mp3", "wav", "m4a", "aac", "flac", "ogg"].includes(e) || mime(contentType).startsWith("audio/")) return "🎵";
  if (["mp4", "mov", "m4v", "avi", "mkv", "webm"].includes(e) || mime(contentType).startsWith("video/")) return "🎬";
  if (e === "ics") return "📅";
  if (e === "vcf") return "👤";
  if (kind === "text") return "📄";
  return "📎";
}

function charsetOf(contentType: string, bytes: Uint8Array, sniffHtml: boolean): string {
  const fromHeader = /charset\s*=\s*"?([\w.:-]+)/i.exec(contentType)?.[1];
  if (fromHeader) return fromHeader;
  if (sniffHtml) {
    const head = new TextDecoder("latin1").decode(bytes.subarray(0, 2048));
    const fromMeta = /<meta[^>]+charset\s*=\s*["']?([\w.:-]+)/i.exec(head)?.[1];
    if (fromMeta) return fromMeta;
  }
  return "utf-8";
}

/** Decodes text in the charset named by the MIME type (or an HTML <meta>), UTF-8 by default. */
export function decodeText(bytes: Uint8Array, contentType: string, sniffHtml = false): string {
  const label = charsetOf(contentType, bytes, sniffHtml);
  try {
    return new TextDecoder(label).decode(bytes);
  } catch {
    return new TextDecoder("utf-8").decode(bytes);
  }
}

/**
 * Content Security Policy for an HTML attachment: no scripts, no forms, nothing loaded from the
 * network (remote images would tell the sender that the mail was read). Inline styles and
 * embedded data: images stay, so the document looks as intended.
 */
export const HTML_PREVIEW_CSP = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'";

/** HTML document for an iframe srcdoc: the policy goes first, before anything in the attachment. */
export function htmlPreviewDocument(source: string): string {
  return `<!DOCTYPE html><meta http-equiv="Content-Security-Policy" content="${HTML_PREVIEW_CSP}"><meta name="referrer" content="no-referrer">${source}`;
}

/** Counts remote references that the policy blocks, to tell the user why something is missing. */
export function blockedRemoteCount(source: string): number {
  return (source.match(/\b(?:src|background|poster)\s*=\s*["']?\s*(?:https?:)?\/\//gi) ?? []).length
    + (source.match(/url\(\s*["']?\s*(?:https?:)?\/\//gi) ?? []).length;
}
