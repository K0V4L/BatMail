import { invoke, isTauri } from "@tauri-apps/api/core";
import { mockBackend } from "./mock-db";
import { resolveSignatureLocal } from "./signatures";
import type {
  ComposeContext, LabelInfo, MessageRow, OutboxEntry, ResolvedSignature, SignatureConfig, StoredMessage,
} from "./types";

export interface Backend {
  listMessages(label: string, query?: string): Promise<MessageRow[]>;
  listLabels(): Promise<LabelInfo[]>;
  getMessage(id: number): Promise<StoredMessage | null>;
  setMessageSeen(id: number, seen: boolean): Promise<void>;
  setMessageStarred(id: number, starred: boolean): Promise<void>;
  queueSend(payloadJson: string): Promise<number>;
  outbox(): Promise<OutboxEntry[]>;
}

/** Rust store inside the app; in-memory TypeScript stand-in in a plain browser. */
const tauriBackend: Backend = {
  listMessages: (label, query) => invoke("list_messages", { label, query: query?.trim() || null }),
  listLabels: () => invoke("list_labels"),
  getMessage: (id) => invoke("get_message", { id }),
  setMessageSeen: (id, seen) => invoke("set_message_seen", { id, seen }),
  setMessageStarred: (id, starred) => invoke("set_message_starred", { id, starred }),
  queueSend: (payloadJson) => invoke("queue_send", { payloadJson }),
  outbox: () => invoke("outbox"),
};

export const backend: Backend = isTauri() ? tauriBackend : mockBackend;

/** Rust engine inside the app; TypeScript fallback in a plain browser. */
export async function resolveSignature(config: SignatureConfig, context: ComposeContext): Promise<ResolvedSignature> {
  if (isTauri()) return invoke<ResolvedSignature>("resolve_signature", { config, context });
  return resolveSignatureLocal(config, context);
}

export const runtimeName = (): string => (isTauri() ? "Tauri (Rust)" : "przeglądarka (TS)");
