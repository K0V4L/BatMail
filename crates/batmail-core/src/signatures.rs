//! Signature rules engine, ported from the web prototype (`prototype/index.html`).
//!
//! The highest-priority enabled rule whose conditions all hold wins. When no rule matches,
//! the default signature (`SignatureConfig::default_signature_id`, else the first one) is used.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposeAction {
    Compose,
    Reply,
    ReplyAll,
    Forward,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Alias {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub phone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signature {
    pub name: String,
    pub text: String,
    pub html: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RuleMatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<ComposeAction>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipient_domains_exclude: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all_recipients_match_domain: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    #[default]
    AboveQuote,
    BelowQuote,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleApply {
    pub signature_id: String,
    #[serde(default)]
    pub placement: Placement,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub priority: i64,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, rename = "match")]
    pub matcher: RuleMatch,
    pub apply: RuleApply,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignatureConfig {
    #[serde(default)]
    pub globals: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, Alias>,
    pub signatures: BTreeMap<String, Signature>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_signature_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeContext {
    pub alias_id: String,
    pub action: ComposeAction,
    /// Raw recipient addresses (To + Cc), e.g. `"Anna <anna@klient.pl>"`.
    pub recipients: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResolvedSignature {
    pub rule_id: Option<String>,
    pub signature_id: String,
    pub placement: Placement,
    pub text: String,
    pub html: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolveError {
    UnknownAlias(String),
    NoSignatures,
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::UnknownAlias(a) => write!(f, "unknown alias: {a}"),
            ResolveError::NoSignatures => write!(f, "no signatures defined"),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Lower-cased domain of an address such as `"Anna <anna@Klient.pl>"`.
pub fn domain_of(address: &str) -> Option<String> {
    let at = address.rfind('@')?;
    let domain: String = address[at + 1..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '>')
        .collect();
    (!domain.is_empty()).then(|| domain.to_lowercase())
}

/// Splits a free-form recipient field on `,` and `;`.
pub fn split_recipients(field: &str) -> Vec<String> {
    field
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn lower_set(v: &[String]) -> HashSet<String> {
    v.iter().map(|d| d.to_lowercase()).collect()
}

fn rule_matches(m: &RuleMatch, ctx: &ComposeContext, domains: &[String]) -> bool {
    if m.alias_id.as_deref().is_some_and(|a| a != ctx.alias_id) {
        return false;
    }
    if m.actions.as_ref().is_some_and(|a| !a.contains(&ctx.action)) {
        return false;
    }
    if !m.recipient_domains_exclude.is_empty() {
        let ex = lower_set(&m.recipient_domains_exclude);
        if domains.iter().any(|d| ex.contains(d)) {
            return false;
        }
    }
    if !m.all_recipients_match_domain.is_empty() {
        let allowed = lower_set(&m.all_recipients_match_domain);
        if domains.is_empty() || !domains.iter().all(|d| allowed.contains(d)) {
            return false;
        }
    }
    true
}

/// Replaces `{{ sender.name }}` / `{{ globals.website }}` placeholders. Unknown keys become empty.
/// With `escape_html`, substituted values are HTML-escaped (the template itself is trusted).
pub fn render_template(
    tpl: &str,
    sender: &Alias,
    globals: &BTreeMap<String, String>,
    escape_html: bool,
) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = after[..end].trim();
        let value = match key.split_once('.') {
            Some(("sender", field)) => match field {
                "name" => sender.name.as_str(),
                "email" => sender.email.as_str(),
                "role" => sender.role.as_str(),
                "phone" => sender.phone.as_str(),
                _ => "",
            },
            Some(("globals", g)) => globals.get(g).map(String::as_str).unwrap_or(""),
            _ => "",
        };
        if escape_html {
            out.push_str(&escape(value));
        } else {
            out.push_str(value);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn resolve(
    cfg: &SignatureConfig,
    ctx: &ComposeContext,
) -> Result<ResolvedSignature, ResolveError> {
    let sender = cfg
        .aliases
        .get(&ctx.alias_id)
        .ok_or_else(|| ResolveError::UnknownAlias(ctx.alias_id.clone()))?;
    let domains: Vec<String> = ctx.recipients.iter().filter_map(|r| domain_of(r)).collect();

    let mut rules: Vec<&Rule> = cfg.rules.iter().filter(|r| r.enabled).collect();
    // Stable sort: equal priorities keep their order in the config.
    rules.sort_by_key(|r| std::cmp::Reverse(r.priority));
    let matched = rules
        .into_iter()
        .find(|r| rule_matches(&r.matcher, ctx, &domains));

    let (rule_id, sig_id, placement) = match matched {
        Some(r) if cfg.signatures.contains_key(&r.apply.signature_id) => (
            Some(r.id.clone()),
            r.apply.signature_id.clone(),
            r.apply.placement,
        ),
        _ => {
            let id = cfg
                .default_signature_id
                .clone()
                .filter(|id| cfg.signatures.contains_key(id))
                .or_else(|| cfg.signatures.keys().next().cloned())
                .ok_or(ResolveError::NoSignatures)?;
            (None, id, Placement::default())
        }
    };
    let sig = &cfg.signatures[&sig_id];
    Ok(ResolvedSignature {
        rule_id,
        placement,
        text: render_template(&sig.text, sender, &cfg.globals, false),
        html: render_template(&sig.html, sender, &cfg.globals, true),
        signature_id: sig_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same config as the prototype's default.
    fn cfg() -> SignatureConfig {
        serde_json::from_str(include_str!("../../../src/lib/default-config.json")).unwrap()
    }

    fn ctx(alias: &str, action: ComposeAction, to: &str) -> ComposeContext {
        ComposeContext {
            alias_id: alias.into(),
            action,
            recipients: split_recipients(to),
        }
    }

    #[test]
    fn internal_recipients_get_minimal_signature() {
        let r = resolve(
            &cfg(),
            &ctx(
                "alias_main",
                ComposeAction::Compose,
                "piotr@firma.pl; ola@FIRMA.pl",
            ),
        )
        .unwrap();
        assert_eq!(r.rule_id.as_deref(), Some("rule_internal_only"));
        assert_eq!(r.signature_id, "sig_internal");
        assert_eq!(r.text, "Dzięki,\nJan Kowalski");
    }

    #[test]
    fn mixed_recipients_are_not_internal() {
        let r = resolve(
            &cfg(),
            &ctx(
                "alias_main",
                ComposeAction::Compose,
                "piotr@firma.pl, anna@klient.pl",
            ),
        )
        .unwrap();
        assert_eq!(r.rule_id.as_deref(), Some("rule_default_full"));
    }

    #[test]
    fn sales_alias_compose_external() {
        let r = resolve(
            &cfg(),
            &ctx(
                "alias_sales",
                ComposeAction::Compose,
                "Anna Nowak <anna.nowak@klient.pl>",
            ),
        )
        .unwrap();
        assert_eq!(r.rule_id.as_deref(), Some("rule_sales_compose"));
        assert!(r.text.contains("Dział Handlowy"));
    }

    #[test]
    fn external_reply_gets_short_signature() {
        let r = resolve(
            &cfg(),
            &ctx("alias_main", ComposeAction::ReplyAll, "anna@klient.pl"),
        )
        .unwrap();
        assert_eq!(r.signature_id, "sig_short_re");
    }

    #[test]
    fn no_match_uses_default_signature_not_short_one() {
        let mut c = cfg();
        c.rules.clear();
        let r = resolve(
            &c,
            &ctx("alias_main", ComposeAction::Reply, "anna@klient.pl"),
        )
        .unwrap();
        assert_eq!(r.rule_id, None);
        assert_eq!(r.signature_id, "sig_full_pl");
    }

    #[test]
    fn empty_recipients_never_count_as_internal() {
        let r = resolve(&cfg(), &ctx("alias_main", ComposeAction::Compose, "")).unwrap();
        assert_ne!(r.rule_id.as_deref(), Some("rule_internal_only"));
    }

    #[test]
    fn html_values_are_escaped_but_text_is_not() {
        let mut c = cfg();
        c.aliases.get_mut("alias_main").unwrap().name = "<script>x</script> & Co".into();
        let r = resolve(
            &c,
            &ctx("alias_main", ComposeAction::Compose, "piotr@firma.pl"),
        )
        .unwrap();
        assert!(r.html.contains("&lt;script&gt;x&lt;/script&gt; &amp; Co"));
        assert!(r.text.contains("<script>x</script> & Co"));
    }

    #[test]
    fn unknown_alias_is_an_error() {
        let e = resolve(&cfg(), &ctx("nope", ComposeAction::Compose, "a@b.pl")).unwrap_err();
        assert_eq!(e, ResolveError::UnknownAlias("nope".into()));
    }

    #[test]
    fn domain_parsing() {
        assert_eq!(
            domain_of("Anna <anna@Klient.PL>").as_deref(),
            Some("klient.pl")
        );
        assert_eq!(domain_of("no-at-sign"), None);
    }
}
