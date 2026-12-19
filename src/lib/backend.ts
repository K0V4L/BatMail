import { invoke, isTauri } from "@tauri-apps/api/core";
import { resolveSignatureLocal } from "./signatures";
import type { ComposeContext, ResolvedSignature, SignatureConfig } from "./types";

/** Rust engine inside the app; TypeScript fallback in a plain browser (`npm run dev`). */
export async function resolveSignature(config: SignatureConfig, context: ComposeContext): Promise<ResolvedSignature> {
  if (isTauri()) return invoke<ResolvedSignature>("resolve_signature", { config, context });
  return resolveSignatureLocal(config, context);
}

export const runtimeName = (): string => (isTauri() ? "Tauri (Rust)" : "przeglądarka (TS)");
