import { describe, expect, it, vi } from "vitest";
import { beginForward, canForward, captureSendSnapshot, ComposeSender, DuplicateDeliveryError } from "../src/lib/send-composition";
import type { ComposeContext, ResolvedSignature, SendDraft, SignatureConfig } from "../src/lib/types";

const signature: ResolvedSignature = {
  rule_id: null, signature_id: "sig", text: "Signature", html: "<b>Signature</b>", placement: "below_quote",
};

function draftInput() {
  return {
    config: { aliases: { me: { email: "sender@example.org", name: "Sender" } }, signatures: {} } as SignatureConfig,
    aliasId: "me", action: "reply" as const, recipients: ["first@example.org"], subject: "Original subject",
    body: "Original body", parent: { rfc_message_id: "<parent@example.org>", references: ["<root@example.org>"] },
    files: [new File(["original"], "original.txt", { type: "text/plain" })],
  };
}

describe("sending a composed message", () => {
  it("uses the same snapshot even if fields, signature config, parent and attachments change while preparing", async () => {
    const input = draftInput();
    const snapshot = captureSendSnapshot(input);
    let finishEncoding!: (value: SendDraft["attachments"][number]) => void;
    const encoded = new Promise<SendDraft["attachments"][number]>((resolve) => { finishEncoding = resolve; });
    const resolve = vi.fn(async (_config: SignatureConfig, _context: ComposeContext) => signature);
    const encode = vi.fn(() => encoded);
    const send = vi.fn(async (_draft: SendDraft) => ({ id: 1, status: "sent", error: "" }));
    const sender = new ComposeSender({ resolve, encode, send });
    const sending = sender.send(snapshot);
    input.recipients[0] = "other@example.org";
    input.subject = "Changed subject";
    input.body = "Changed body";
    input.config.aliases.me.email = "other-sender@example.org";
    input.parent.references.push("<changed@example.org>");
    input.files.splice(0, 1, new File(["other"], "other.txt"));
    await Promise.resolve();
    expect(encode).toHaveBeenCalledWith(snapshot.files[0]);
    input.recipients[0] = "changed-during-encoding@example.org";
    input.subject = "Changed during encoding";
    input.body = "Changed during encoding";
    finishEncoding({ filename: "original.txt", content_type: "text/plain", content_base64: "b3JpZ2luYWw=" });
    await sending;
    expect(resolve.mock.calls[0][1].recipients).toEqual(["first@example.org"]);
    expect(send.mock.calls[0][0]).toMatchObject({
      from_email: "sender@example.org", to: ["first@example.org"], subject: "Original subject",
      body_text: "Original body\n\n-- \nSignature", body_html: '<div>Original body</div>\n<div data-sig-id="sig"><b>Signature</b></div>',
      in_reply_to: "<parent@example.org>",
      references: ["<root@example.org>"], attachments: [{ filename: "original.txt" }],
    });
  });

  it("passes the chosen signing/encryption to the backend and keeps it in the snapshot", async () => {
    const input = { ...draftInput(), files: [], security: { scheme: "pgp" as const, sign: true, encrypt: true } };
    const snapshot = captureSendSnapshot(input);
    input.security.encrypt = false;
    const send = vi.fn(async (_draft: SendDraft) => ({ id: 1, status: "sent", error: "" }));
    await new ComposeSender({ resolve: async () => signature, encode: vi.fn(), send }).send(snapshot);
    expect(send.mock.calls[0][0].security).toEqual({ scheme: "pgp", sign: true, encrypt: true });
    const plain = vi.fn(async (_draft: SendDraft) => ({ id: 2, status: "sent", error: "" }));
    await new ComposeSender({ resolve: async () => signature, encode: vi.fn(), send: plain }).send(captureSendSnapshot({ ...draftInput(), files: [] }));
    expect(plain.mock.calls[0][0].security).toBeNull();
  });

  it("allows retry after a backend error but prevents a duplicate after a backend result", async () => {
    const send = vi.fn()
      .mockRejectedValueOnce(new Error("not queued"))
      .mockResolvedValueOnce({ id: 1, status: "sent", error: "" });
    const sender = new ComposeSender({
      resolve: async () => signature,
      encode: async () => ({ filename: "file", content_type: "text/plain", content_base64: "" }),
      send,
    });

    const snapshot = captureSendSnapshot(draftInput());
    await expect(sender.send(snapshot)).rejects.toThrow("not queued");
    await expect(sender.send(snapshot)).resolves.toMatchObject({ status: "sent" });
    await expect(sender.send(snapshot)).rejects.toBeInstanceOf(DuplicateDeliveryError);
    expect(send).toHaveBeenCalledTimes(2);
  });

  it("allows retry after a confirmed SMTP rejection", async () => {
    const send = vi.fn()
      .mockResolvedValueOnce({ id: 1, status: "failed", error: "rejected" })
      .mockResolvedValueOnce({ id: 2, status: "sent", error: "" });
    const sender = new ComposeSender({
      resolve: async () => signature,
      encode: async () => ({ filename: "file", content_type: "text/plain", content_base64: "" }),
      send,
    });
    const snapshot = captureSendSnapshot(draftInput());
    await expect(sender.send(snapshot)).resolves.toMatchObject({ status: "failed" });
    await expect(sender.send(snapshot)).resolves.toMatchObject({ status: "sent" });
    expect(send).toHaveBeenCalledTimes(2);
  });

  it.each(["pending", "uncertain"])("prevents a duplicate while delivery is %s", async (status) => {
    const send = vi.fn().mockResolvedValue({ id: 1, status, error: "check outbox" });
    const sender = new ComposeSender({
      resolve: async () => signature,
      encode: async () => ({ filename: "file", content_type: "text/plain", content_base64: "" }),
      send,
    });
    const snapshot = captureSendSnapshot(draftInput());
    await expect(sender.send(snapshot)).resolves.toMatchObject({ status });
    await expect(sender.send(snapshot)).rejects.toBeInstanceOf(DuplicateDeliveryError);
    expect(send).toHaveBeenCalledTimes(1);
  });
});

describe("forwarding attachments", () => {
  it("requires explicit confirmation before omitting attachments", () => {
    const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
    const open = vi.fn();
    beginForward(true, confirm, open);
    expect(open).not.toHaveBeenCalled();
    beginForward(true, confirm, open);
    expect(open).toHaveBeenCalledTimes(1);
    expect(canForward(false, confirm)).toBe(true);
    expect(confirm).toHaveBeenCalledTimes(2);
  });
});

describe("Cc and Bcc", () => {
  it("are sent as separate lists and count for signature rules", async () => {
    const resolve = vi.fn(async (_c: SignatureConfig, _ctx: ComposeContext) => signature);
    const send = vi.fn(async (_draft: SendDraft) => ({ id: 1, status: "sent", error: "" }));
    const sender = new ComposeSender({ resolve, encode: async () => ({ filename: "", content_type: "", content_base64: "" }), send });
    const input = { ...draftInput(), files: [], recipients: [], cc: ["c@example.org"], bcc: ["h1@example.org", "h2@example.org"] };
    const snapshot = captureSendSnapshot(input);
    input.bcc.push("late@example.org");
    await sender.send(snapshot);
    expect(send.mock.calls[0][0]).toMatchObject({ to: [], cc: ["c@example.org"], bcc: ["h1@example.org", "h2@example.org"] });
    expect(resolve.mock.calls[0][1].recipients).toEqual(["c@example.org", "h1@example.org", "h2@example.org"]);
  });
});
