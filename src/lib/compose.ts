// Puts the signature chosen by the rules engine into a composed message.
import { escapeHtml } from "./html";
import { SIGNATURE_MARKER } from "./templates";
import type { Placement } from "./types";

/** Where the signature goes: `[before, after]`. A `%Signature` marker wins over the rule's placement. */
export function splitForSignature(body: string, placement: Placement): [string, string] {
  const at = body.indexOf(SIGNATURE_MARKER);
  if (at >= 0) {
    const strip = (s: string) => s.split(SIGNATURE_MARKER).join("");
    return [strip(body.slice(0, at)), strip(body.slice(at + SIGNATURE_MARKER.length))];
  }
  if (placement === "above_quote") {
    const lines = body.split("\n");
    const q = lines.findIndex((l) => l.startsWith(">"));
    if (q >= 0) return [lines.slice(0, q).join("\n"), lines.slice(q).join("\n")];
  }
  return [body, ""];
}

const paragraphs = (s: string) => escapeHtml(s).replace(/\n/g, "<br>");

export function withSignature(body: string, sigText: string, sigHtml: string, sigId: string, placement: Placement) {
  const [before, after] = splitForSignature(body, placement);
  const textParts = [before.trimEnd(), `-- \n${sigText}`, after.trim()].filter((p) => p !== "");
  const htmlParts = [
    before.trim() ? `<div>${paragraphs(before.trimEnd())}</div>` : "",
    `<div data-sig-id="${escapeHtml(sigId)}">${sigHtml}</div>`,
    after.trim() ? `<div>${paragraphs(after.trim())}</div>` : "",
  ].filter((p) => p !== "");
  return { text: textParts.join("\n\n"), html: htmlParts.join("\n") };
}
