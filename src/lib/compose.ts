// Puts the signature chosen by the rules engine into a composed message.
import { escapeHtml } from "./html";
import { isQuoteLine, SIGNATURE_MARKER } from "./templates";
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
    const q = lines.findIndex(isQuoteLine);
    if (q >= 0) return [lines.slice(0, q).join("\n"), lines.slice(q).join("\n")];
  }
  return [body, ""];
}

const paragraphs = (s: string) => escapeHtml(s).replace(/\n/g, "<br>");

/** The text above the signature without its line end, and how many empty lines follow it. */
function aboveSignature(before: string, body: string): { text: string; empty: number } {
  const text = before.trimEnd();
  const ends = before.slice(text.length).split("\n").length - 1;
  // The last line end before a marker only starts the marker's own line.
  return { text, empty: body.includes(SIGNATURE_MARKER) ? Math.max(0, ends - 1) : ends };
}

export function withSignature(body: string, sigText: string, sigHtml: string, sigId: string, placement: Placement) {
  const [before, after] = splitForSignature(body, placement);
  const { text: above, empty } = aboveSignature(before, body);
  const textParts = [`-- \n${sigText}`, after.trim()].filter((p) => p !== "");
  // At least one empty line in the plain version; more when the user left more.
  if (above) textParts[0] = above + "\n".repeat(Math.max(1, empty) + 1) + textParts[0];
  const htmlParts = [
    // Each empty line is an element with a break: a break at the end of a block shows nothing.
    above ? `<div>${paragraphs(above)}</div>${"<div><br></div>".repeat(empty)}` : "",
    `<div data-sig-id="${escapeHtml(sigId)}">${sigHtml}</div>`,
    after.trim() ? `<div>${paragraphs(after.trim())}</div>` : "",
  ].filter((p) => p !== "");
  return { text: textParts.join("\n\n"), html: htmlParts.join("\n") };
}
