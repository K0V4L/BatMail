// Image Download Manager (as in The Bat!): which senders' remote images are downloaded without
// asking. Kept in localStorage under `batmail.*`, so a backup carries it.

export const IMAGE_POLICY_KEY = "batmail.images";

export interface ImagePolicy {
  /** Download remote images in every message (off by default). */
  always: boolean;
  /** Trusted addresses, lowercase. */
  senders: string[];
  /** Trusted domains, lowercase (a sender at a subdomain counts too). */
  domains: string[];
}

export type TrustReason = "always" | "sender" | "domain" | null;

export const emptyPolicy = (): ImagePolicy => ({ always: false, senders: [], domains: [] });

const clean = (list: unknown): string[] =>
  Array.isArray(list) ? [...new Set(list.filter((x): x is string => typeof x === "string").map((x) => x.trim().toLowerCase()).filter(Boolean))].sort() : [];

export function parsePolicy(raw: string | null): ImagePolicy {
  try {
    const p = JSON.parse(raw ?? "null") as Partial<ImagePolicy> | null;
    if (!p || typeof p !== "object") return emptyPolicy();
    return { always: p.always === true, senders: clean(p.senders), domains: clean(p.domains) };
  } catch {
    return emptyPolicy();
  }
}

export const domainOf = (email: string): string => {
  const at = email.lastIndexOf("@");
  return at < 0 ? "" : email.slice(at + 1).trim().toLowerCase();
};

/** Why the images of a message from `email` may be downloaded without asking, if they may. */
export function trustFor(policy: ImagePolicy, email: string): TrustReason {
  if (policy.always) return "always";
  const addr = email.trim().toLowerCase();
  if (addr && policy.senders.includes(addr)) return "sender";
  const domain = domainOf(addr);
  if (domain && policy.domains.some((d) => domain === d || domain.endsWith(`.${d}`))) return "domain";
  return null;
}

export function withSender(policy: ImagePolicy, email: string, on: boolean): ImagePolicy {
  const addr = email.trim().toLowerCase();
  const senders = policy.senders.filter((s) => s !== addr);
  return { ...policy, senders: on && addr ? clean([...senders, addr]) : senders };
}

export function withDomain(policy: ImagePolicy, domain: string, on: boolean): ImagePolicy {
  const d = domain.trim().toLowerCase();
  const domains = policy.domains.filter((x) => x !== d);
  return { ...policy, domains: on && d ? clean([...domains, d]) : domains };
}

type KV = Pick<Storage, "getItem" | "setItem">;

export const loadPolicy = (storage: KV): ImagePolicy => {
  try { return parsePolicy(storage.getItem(IMAGE_POLICY_KEY)); } catch { return emptyPolicy(); }
};
export const savePolicy = (storage: KV, policy: ImagePolicy): void => {
  try { storage.setItem(IMAGE_POLICY_KEY, JSON.stringify(policy)); } catch { /* storage unavailable */ }
};
