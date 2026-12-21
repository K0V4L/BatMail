// The sample setup ships three sender identities of the demo company (jan.kowalski@, oferta@,
// pomoc@firma.pl). They belong to the demo account: once it is deleted they go too, with the
// signature rules and templates tied to them. Identities the user changed are kept.
import defaultConfig from "./default-config.json";
import type { SignatureConfig } from "./types";

export const DEMO_EMAIL = "jan.kowalski@firma.pl";

const demoAliases = (defaultConfig as unknown as SignatureConfig).aliases;

/** Removes the untouched demo identities; returns true when the config changed. */
export function pruneDemoIdentities(config: SignatureConfig): boolean {
  const gone = Object.keys(demoAliases).filter((id) =>
    config.aliases[id]?.email.toLowerCase() === demoAliases[id].email.toLowerCase());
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
