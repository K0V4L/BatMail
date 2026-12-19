import { invoke, isTauri } from "@tauri-apps/api/core";
import { mockBackend } from "./mock-db";
import { resolveSignatureLocal } from "./signatures";
import type {
  ComposeContext, LabelCount, OutboxEntry, ResolvedSignature, SignatureConfig, StoredMessage, ThreadSummary,
} from "./types";

export interface Backend {
  listThreads(label: string, query?: string): Promise<ThreadSummary[]>;
  threadMessages(gmThrid: number): Promise<StoredMessage[]>;
  unreadCounts(): Promise<LabelCount[]>;
  setThreadSeen(gmThrid: number, seen: boolean): Promise<void>;
  setThreadStarred(gmThrid: number, starred: boolean): Promise<void>;
  queueSend(payloadJson: string): Promise<number>;
  outbox(): Promise<OutboxEntry[]>;
}

/** Rust store inside the app; in-memory TypeScript stand-in in a plain browser. */
const tauriBackend: Backend = {
  listThreads: (label, query) => invoke("list_threads", { label, query: query?.trim() || null }),
  threadMessages: (gmThrid) => invoke("thread_messages", { gmThrid }),
  unreadCounts: () => invoke("unread_counts"),
  setThreadSeen: (gmThrid, seen) => invoke("set_thread_seen", { gmThrid, seen }),
  setThreadStarred: (gmThrid, starred) => invoke("set_thread_starred", { gmThrid, starred }),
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
