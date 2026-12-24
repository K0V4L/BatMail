/**
 * Logos of the user's own accounts: shown in the message list instead of the sender's initials.
 * Kept by address in localStorage under `batmail.*`, so a backup carries them too.
 */
export const LOGOS_KEY = "batmail.accountLogos";

/** Address (lower-case) -> picture as a `data:` URL. */
export type AccountLogos = Record<string, string>;

const isPicture = (v: unknown): v is string => typeof v === "string" && /^data:image\/(png|jpeg);base64,/.test(v);

/** Reads the saved logos; anything that is not an embedded picture (e.g. from a foreign backup) is skipped. */
export function parseLogos(raw: string | null): AccountLogos {
  let saved: unknown;
  try { saved = JSON.parse(raw || "{}"); } catch { return {}; }
  if (!saved || typeof saved !== "object" || Array.isArray(saved)) return {};
  return Object.fromEntries(Object.entries(saved).filter(([, v]) => isPicture(v)).map(([k, v]) => [k.toLowerCase(), v as string]));
}

export const logoOf = (logos: AccountLogos, email: string): string => {
  const key = email.toLowerCase();
  return Object.hasOwn(logos, key) ? logos[key] : "";
};

/** Copy of `logos` with the address's logo set, or removed when `picture` is empty. */
export function withLogo(logos: AccountLogos, email: string, picture: string): AccountLogos {
  const { [email.toLowerCase()]: _old, ...rest } = logos;
  return picture ? { ...rest, [email.toLowerCase()]: picture } : rest;
}
