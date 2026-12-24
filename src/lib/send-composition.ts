import { withSignature } from "./compose";
import { withSignatureRich } from "./rich-text";
import type { ComposeAction, ComposeContext, DeliveryResult, ResolvedSignature, SendDraft, SignatureConfig } from "./types";

type Parent = { rfc_message_id: string; references: string[] };
type SnapshotInput = {
  config: SignatureConfig;
  aliasId: string;
  action: ComposeAction;
  recipients: string[];
  cc?: string[];
  /** Hidden recipients (Bcc). */
  bcc?: string[];
  subject: string;
  body: string;
  /** Formatted version from the HTML editor. */
  html?: string;
  parent: Parent | null;
  files: File[];
  security?: SendDraft["security"];
  priority?: number;
  receipt?: boolean;
  /** Send later: the time and the draft to keep until then. */
  later?: { sendAt: number; draftId: number | null };
};
type Snapshot = SnapshotInput & { alias: { name: string; email: string } };

export function captureSendSnapshot(input: SnapshotInput): Snapshot {
  const config = structuredClone(input.config);
  const alias = config.aliases[input.aliasId];
  if (!alias) throw new Error("missing sender");
  return {
    ...input,
    config,
    alias: { name: alias.name, email: alias.email },
    recipients: [...input.recipients],
    cc: [...(input.cc ?? [])],
    bcc: [...(input.bcc ?? [])],
    parent: input.parent ? { rfc_message_id: input.parent.rfc_message_id, references: [...input.parent.references] } : null,
    files: [...input.files],
    security: input.security ? { ...input.security } : null,
  };
}

/** Both versions of the text as they are sent, with the signature in its place; the preview shows the same. */
export async function composedBody(snapshot: Snapshot, resolve: Dependencies["resolve"]): Promise<{ text: string; html: string }> {
  const signature = await resolve(snapshot.config, {
    // Every recipient counts for signature rules (an internal-only signature must not reach Bcc outsiders).
    alias_id: snapshot.aliasId, action: snapshot.action, recipients: [...snapshot.recipients, ...(snapshot.cc ?? []), ...(snapshot.bcc ?? [])],
  });
  return (snapshot.html === undefined ? withSignature : withSignatureRich)(snapshot.html ?? snapshot.body, signature.text, signature.html, signature.signature_id, signature.placement);
}

export class DuplicateDeliveryError extends Error {}

type Dependencies = {
  resolve: (config: SignatureConfig, context: ComposeContext) => Promise<ResolvedSignature>;
  encode: (file: File) => Promise<SendDraft["attachments"][number]>;
  send: (draft: SendDraft) => Promise<DeliveryResult>;
};

export class ComposeSender {
  private lastSendFingerprint = "";

  constructor(private readonly dependencies: Dependencies) {}

  async send(snapshot: Snapshot): Promise<DeliveryResult> {
    const body = await composedBody(snapshot, this.dependencies.resolve);
    const attachments = await Promise.all(snapshot.files.map((file) => this.dependencies.encode(file)));
    const draft: SendDraft = {
      from_name: snapshot.alias.name,
      from_email: snapshot.alias.email,
      to: snapshot.recipients,
      cc: snapshot.cc ?? [],
      bcc: snapshot.bcc ?? [],
      subject: snapshot.subject,
      body_text: body.text,
      body_html: body.html,
      in_reply_to: snapshot.parent?.rfc_message_id || null,
      references: snapshot.parent?.references ?? [],
      attachments,
      priority: snapshot.priority ?? 0,
      request_receipt: snapshot.receipt ?? false,
      security: snapshot.security ?? null,
      send_at: snapshot.later?.sendAt ?? null,
      draft_id: snapshot.later?.draftId ?? null,
    };
    const fingerprint = JSON.stringify(draft);
    if (fingerprint === this.lastSendFingerprint) throw new DuplicateDeliveryError();
    const result = await this.dependencies.send(draft);
    if (result.status !== "failed") this.lastSendFingerprint = fingerprint;
    return result;
  }
}

/** Attachments may be left out of a forwarded message only after the user agreed. */
export async function canForward(missing: readonly string[], confirmOmission: () => boolean | Promise<boolean>): Promise<boolean> {
  return missing.length === 0 || await confirmOmission();
}
