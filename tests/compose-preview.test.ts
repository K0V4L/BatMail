// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { previewDocument, showPreview } from "../src/compose-preview";
import { captureSendSnapshot, composedBody, ComposeSender } from "../src/lib/send-composition";
import { SIGNATURE_MARKER } from "../src/lib/templates";
import type { ResolvedSignature, SendDraft, SignatureConfig } from "../src/lib/types";

const LOGO = "https://example.org/logo.png";
const PNG = "data:image/png;base64,iVBORw0K";
const signature: ResolvedSignature = {
  rule_id: null, signature_id: "sig", text: "Jan", html: `<b>Jan</b><img src="${LOGO}" width="120">`, placement: "below_quote",
};
const snapshot = (more: { html?: string } = {}) => captureSendSnapshot({
  config: { aliases: { me: { email: "me@example.org", name: "Me" } }, signatures: {} } as unknown as SignatureConfig,
  aliasId: "me", action: "reply", recipients: ["a@example.org"], subject: "S",
  body: `Hello\n${SIGNATURE_MARKER}\n> quote`, parent: null, files: [], ...more,
});
const dialog = () => document.querySelector<HTMLDialogElement>("dialog.send-preview")!;
const note = () => dialog().querySelector('[role="status"]')!.textContent;
const buttons = () => [...dialog().querySelectorAll("button")];

afterEach(() => { if (dialog()?.open) dialog().close(); });

describe("preview before sending", () => {
  it.each([["plain", {}], ["formatted", { html: `<div>Hello</div><div>${SIGNATURE_MARKER}</div>` }]])("has exactly the %s text that is sent", async (_kind, more) => {
    const send = vi.fn(async (_draft: SendDraft) => ({ id: 1, status: "sent", error: "" }));
    await new ComposeSender({ resolve: async () => signature, encode: vi.fn(), send }).send(snapshot(more));
    const body = await composedBody(snapshot(more), async () => signature);
    expect(send.mock.calls[0][0]).toMatchObject({ body_html: body.html, body_text: body.text });
    expect(body.html).toContain("<b>Jan</b>");
    expect(body.html).not.toContain(SIGNATURE_MARKER);
  });

  it("shows a downloaded logo and counts one that is missing", () => {
    expect(previewDocument(signature.html, new Map([[LOGO, PNG]]))).toMatchObject({ blocked: 0, document: expect.stringContaining(PNG) });
    expect(previewDocument(signature.html, new Map())).toMatchObject({ blocked: 1, remote: [LOGO] });
  });

  it("puts the logo in once it is there, and forgets the message when closed", async () => {
    const send = vi.fn();
    await showPreview({ subject: "S", headers: [["To", "a@example.org"]], html: signature.html }, { image: async () => PNG, send });
    expect(dialog().querySelector("iframe")!.srcdoc).toContain(PNG);
    expect(dialog().textContent).toContain("a@example.org");
    buttons()[0].click();
    expect(dialog().open).toBe(false);
    expect(dialog().querySelector("iframe")).toBeNull();
    expect(send).not.toHaveBeenCalled();
  });

  it("says when a picture cannot be downloaded, and sends from the preview", async () => {
    const send = vi.fn();
    await showPreview({ subject: "S", headers: [], html: signature.html }, { image: async () => null, send });
    expect(note()).toContain("1");
    buttons()[1].click();
    expect(dialog().open).toBe(false);
    expect(send).toHaveBeenCalledOnce();
  });
});
