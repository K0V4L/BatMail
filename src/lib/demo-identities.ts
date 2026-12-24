// The sample setup ships three sender identities of the demo company (jan.kowalski@, oferta@,
// pomoc@firma.pl). They belong to the demo account: once it is deleted they go too, with the
// signature rules and templates tied to them. Identities the user changed are kept.
import defaultConfig from "./default-config.json";
import { aliasId } from "./accounts";
import type { SignatureConfig } from "./types";

export const DEMO_EMAIL = "jan.kowalski@firma.pl";

const demoAliases = (defaultConfig as unknown as SignatureConfig).aliases;

/** Removes the untouched demo identities; returns true when the config changed. */
export function pruneDemoIdentities(config: SignatureConfig): boolean {
  const gone = Object.keys(demoAliases).filter((id) =>
    config.aliases[id]?.email.toLowerCase() === demoAliases[id].email.toLowerCase());
  return dropIdentities(config, gone);
}

/** Identity of the connected Gmail account, whatever its address. */
export const GMAIL_IDENTITY = "__gmail_account";

/**
 * Removes the identities the app made for accounts that no longer exist (`existing`: addresses of
 * all accounts). Identities the user wrote in the JSON are kept, unless they have the address of
 * the account being deleted (`deleted`). Returns true when the config changed.
 */
export function pruneAccountIdentities(config: SignatureConfig, existing: string[], deleted = ""): boolean {
  const known = new Set(existing.map((e) => e.toLowerCase()));
  return dropIdentities(config, Object.entries(config.aliases).filter(([id, a]) => {
    const email = a.email.toLowerCase();
    if (known.has(email)) return false;
    return id === GMAIL_IDENTITY || id === aliasId(email) || (!!deleted && email === deleted.toLowerCase());
  }).map(([id]) => id));
}

/** Removes identities with the signature rules and templates tied to them; signatures stay. */
function dropIdentities(config: SignatureConfig, gone: string[]): boolean {
  if (!gone.length) return false;
  for (const id of gone) {
    delete config.aliases[id];
    delete config.alias_templates?.[id];
  }
  if (config.rules) config.rules = config.rules.filter((r) => !r.match?.alias_id || !gone.includes(r.match.alias_id));
  return true;
}

/** Label of an identity in the sidebar list and the composer's From. */
export function identityLabel(alias: { email: string; name: string; role?: string }, withName: boolean): string {
  if (!withName) return alias.role ? `${alias.email} (${alias.role})` : alias.email;
  return alias.name ? `${alias.name} <${alias.email}>` : alias.email;
}
