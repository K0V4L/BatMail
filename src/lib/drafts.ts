// Drafts: what the composer keeps of an unfinished message.
import { isQuoteLine } from "./templates";
import type { ComposeAction, SendDraft } from "./types";

export type EncodedFile = SendDraft["attachments"][number];

export interface DraftPayload {
  aliasId: string;
  action: ComposeAction;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
  /** Formatted version; none for plain text. */
  html?: string;
  /** The message being answered; its headers are enough to keep the thread if it is gone later. */
  parent: { id: number; rfc_message_id: string; references: string[] } | null;
  security: SendDraft["security"];
  priority?: number;
  receipt?: boolean;
  /** Number of attachments, for the list. */
  files: number;
}

export interface StoredDraft { id: number; payload: DraftPayload; updated_ts: number }

/** A draft row from the database; fields missing or damaged there get empty values. */
export function parseDraft(row: { id: number; payload_json: string; updated_ts: number }): StoredDraft {
  let raw: Partial<DraftPayload> = {};
  try { raw = (JSON.parse(row.payload_json) ?? {}) as Partial<DraftPayload>; } catch { /* shown empty, so it can be deleted */ }
  const text = (v: unknown) => (typeof v === "string" ? v : "");
  return {
    id: row.id,
    updated_ts: row.updated_ts,
    payload: {
      aliasId: text(raw.aliasId), action: raw.action ?? "compose", to: text(raw.to), cc: text(raw.cc), bcc: text(raw.bcc),
      subject: text(raw.subject), body: text(raw.body), ...(typeof raw.html === "string" ? { html: raw.html } : {}), parent: raw.parent ?? null, security: raw.security ?? null, files: raw.files ?? 0,
      priority: typeof raw.priority === "number" ? raw.priority : 0, receipt: raw.receipt === true,
    },
  };
}

export function decodeFile(f: EncodedFile): File {
  const bytes = Uint8Array.from(atob(f.content_base64), (c) => c.charCodeAt(0));
  return new File([bytes], f.filename, { type: f.content_type });
}

/** Quick Search in the Drafts folder: every word must be somewhere in the draft. */
export function draftMatches(d: DraftPayload, query: string): boolean {
  const text = [d.to, d.cc, d.bcc, d.subject, d.body].join(" ").toLowerCase();
  return query.toLowerCase().split(/\s+/).every((w) => text.includes(w));
}

/** Body without the signature at its end (the composer adds one again); a quote after it stays. */
export function withoutSignature(body: string): string {
  const lines = body.split(/\r?\n/);
  const at = lines.reduce((last, l, i) => (/^-- ?$/.test(l) ? i : last), -1);
  return at < 0 || lines.slice(at).some(isQuoteLine) ? body : lines.slice(0, at).join("\n").trimEnd();
}

/** Work on one message, from opening the composer until it is sent or discarded. */
export interface DraftSession {
  id: number | null;
  dirty: boolean;
  filesDirty: boolean;
  /** Sent or discarded: later saves do nothing. */
  closed: boolean;
  /** Has decrypted text of another message, which is never written to disk. */
  confidential: boolean;
}
export const newSession = (init: Partial<DraftSession> = {}): DraftSession =>
  ({ id: null, dirty: false, filesDirty: false, closed: false, confidential: false, ...init });

interface DraftStore {
  save(id: number | null, payload: DraftPayload, files: EncodedFile[] | null): Promise<number>;
  remove(id: number): Promise<void>;
}

/** Saves and removes drafts one at a time, so a slow save can neither add a second copy nor bring a sent draft back. */
export class DraftKeeper {
  private queue: Promise<unknown> = Promise.resolve();

  constructor(private readonly store: DraftStore, private readonly encode: (f: File) => Promise<EncodedFile>) {}

  private enqueue<T>(run: () => Promise<T>): Promise<T> {
    const next = this.queue.then(run);
    this.queue = next.catch(() => undefined);
    return next;
  }

  /** Resolves to true when the draft is new. After a failure the session is dirty again. */
  save(session: DraftSession, payload: DraftPayload, files: File[]): Promise<boolean> {
    const withFiles = session.filesDirty;
    const snapshot = [...files];
    session.dirty = false;
    session.filesDirty = false;
    return this.enqueue(async () => {
      if (session.closed) return false;
      try {
        const encoded = withFiles ? await Promise.all(snapshot.map(this.encode)) : null;
        const added = session.id === null;
        session.id = await this.store.save(session.id, payload, encoded);
        return added;
      } catch (e) {
        session.dirty = true;
        session.filesDirty ||= withFiles;
        throw e;
      }
    });
  }

  /** The message was sent or discarded. */
  close(session: DraftSession): Promise<void> {
    session.closed = true;
    return this.forget(session);
  }

  /** Removes what was saved so far; the message itself stays open. */
  forget(session: DraftSession): Promise<void> {
    return this.enqueue(async () => {
      if (session.id === null) return;
      await this.store.remove(session.id);
      session.id = null;
    });
  }
}
