// Mirrors crates/batmail-core/src/signatures.rs (serde field names).

export type ComposeAction = "compose" | "reply" | "reply_all" | "forward";
export type Placement = "above_quote" | "below_quote";

export interface Alias { email: string; name: string; role?: string; phone?: string }
export interface Signature { name: string; text: string; html: string }
export interface RuleMatch {
  alias_id?: string;
  actions?: ComposeAction[];
  recipient_domains_exclude?: string[];
  all_recipients_match_domain?: string[];
}
export interface Rule {
  id: string;
  priority: number;
  enabled?: boolean;
  match?: RuleMatch;
  apply: { signature_id: string; placement?: Placement };
}
export interface SignatureConfig {
  globals?: Record<string, string>;
  aliases: Record<string, Alias>;
  signatures: Record<string, Signature>;
  rules?: Rule[];
  default_signature_id?: string;
}
export interface ComposeContext { alias_id: string; action: ComposeAction; recipients: string[] }
export interface ResolvedSignature {
  rule_id: string | null;
  signature_id: string;
  placement: Placement;
  text: string;
  html: string;
}

// Mirrors crates/batmail-core/src/store.rs.
export interface ThreadSummary {
  gm_thrid: number;
  subject: string;
  snippet: string;
  last_date_ts: number;
  message_count: number;
  unread: boolean;
  starred: boolean;
  labels: string[];
}
export interface StoredMessage {
  id: number;
  gm_thrid: number;
  rfc_message_id: string;
  references: string[];
  subject: string;
  from_name: string;
  from_email: string;
  to: string[];
  cc: string[];
  date_ts: number;
  body_text: string;
  has_attachments: boolean;
  seen: boolean;
  starred: boolean;
}
export interface LabelCount { label: string; count: number }
export interface OutboxEntry { id: number; kind: string; payload: unknown }
