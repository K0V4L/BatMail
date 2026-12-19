//! Sorting Office: rules that label, flag and colour messages, modelled on The Bat!'s filters.
//!
//! A filter fires when all (or any) of its conditions hold. Filters run in order; a matching filter
//! with `stop` ends processing for that message. Running filters is idempotent.

use crate::store::fold;
use serde::{Deserialize, Serialize};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// Sender name and address.
    From,
    /// To and Cc recipients.
    Recipients,
    Subject,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Contains,
    Equals,
    StartsWith,
    EndsWith,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    Text {
        field: Field,
        op: Op,
        value: String,
        #[serde(default)]
        negate: bool,
    },
    HasAttachment {
        #[serde(default = "yes")]
        value: bool,
    },
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    AddLabel {
        label: String,
    },
    RemoveLabel {
        label: String,
    },
    MarkRead,
    Star,
    /// Colour group: green, blue, red, yellow, purple or gray.
    SetColor {
        color: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Filter {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: MatchMode,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
    /// Do not run later filters on a message this one matched.
    #[serde(default)]
    pub stop: bool,
}

/// What the filters look at.
#[derive(Debug, Clone, Default)]
pub struct MessageFacts {
    pub from_name: String,
    pub from_email: String,
    pub recipients: Vec<String>,
    pub subject: String,
    pub body: String,
    pub has_attachments: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub add_labels: Vec<String>,
    pub remove_labels: Vec<String>,
    pub mark_read: bool,
    pub star: bool,
    pub color: Option<String>,
    /// Ids of the filters that matched, in order.
    pub matched: Vec<String>,
}

/// Lower-case, accent-free text, so "Wycenę" matches "wycene".
pub(crate) fn norm(s: &str) -> String {
    fold(s).nfd().filter(|c| !is_combining_mark(*c)).collect()
}

fn text_matches(hay: &str, op: Op, needle: &str) -> bool {
    let (h, n) = (norm(hay), norm(needle));
    match op {
        Op::Contains => h.contains(&n),
        Op::Equals => h.trim() == n.trim(),
        Op::StartsWith => h.starts_with(&n),
        Op::EndsWith => h.ends_with(&n),
    }
}

fn condition_holds(c: &Condition, m: &MessageFacts) -> bool {
    match c {
        Condition::HasAttachment { value } => m.has_attachments == *value,
        Condition::Text {
            field,
            op,
            value,
            negate,
        } => {
            let hit = match field {
                Field::From => {
                    text_matches(&format!("{} <{}>", m.from_name, m.from_email), *op, value)
                        || text_matches(&m.from_email, *op, value)
                }
                Field::Recipients => m.recipients.iter().any(|r| text_matches(r, *op, value)),
                Field::Subject => text_matches(&m.subject, *op, value),
                Field::Body => text_matches(&m.body, *op, value),
            };
            hit != *negate
        }
    }
}

pub fn evaluate(filters: &[Filter], m: &MessageFacts) -> Outcome {
    let mut out = Outcome::default();
    for f in filters
        .iter()
        .filter(|f| f.enabled && !f.conditions.is_empty())
    {
        let holds = match f.mode {
            MatchMode::All => f.conditions.iter().all(|c| condition_holds(c, m)),
            MatchMode::Any => f.conditions.iter().any(|c| condition_holds(c, m)),
        };
        if !holds {
            continue;
        }
        out.matched.push(f.id.clone());
        for a in &f.actions {
            match a {
                Action::AddLabel { label } => {
                    out.remove_labels.retain(|l| l != label);
                    if !out.add_labels.contains(label) {
                        out.add_labels.push(label.clone());
                    }
                }
                Action::RemoveLabel { label } => {
                    out.add_labels.retain(|l| l != label);
                    if !out.remove_labels.contains(label) {
                        out.remove_labels.push(label.clone());
                    }
                }
                Action::MarkRead => out.mark_read = true,
                Action::Star => out.star = true,
                Action::SetColor { color } => out.color = Some(color.clone()),
            }
        }
        if f.stop {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> MessageFacts {
        MessageFacts {
            from_name: "Anna Nowak".into(),
            from_email: "anna@klient.pl".into(),
            recipients: vec!["oferta@firma.pl".into()],
            subject: "Zapytanie ofertowe — wdrożenie".into(),
            body: "Prosimy o wycenę. Płatność w 14 dni.".into(),
            has_attachments: false,
        }
    }

    fn text(field: Field, op: Op, value: &str) -> Condition {
        Condition::Text {
            field,
            op,
            value: value.into(),
            negate: false,
        }
    }

    fn filter(id: &str, conditions: Vec<Condition>, actions: Vec<Action>) -> Filter {
        Filter {
            id: id.into(),
            name: id.into(),
            enabled: true,
            mode: MatchMode::All,
            conditions,
            actions,
            stop: false,
        }
    }

    #[test]
    fn matching_ignores_case_and_polish_diacritics() {
        let f = filter(
            "a",
            vec![
                text(Field::Body, Op::Contains, "WYCENE"),
                text(Field::Body, Op::Contains, "platnosc"),
            ],
            vec![Action::Star],
        );
        assert!(evaluate(&[f], &facts()).star);
    }

    #[test]
    fn all_versus_any() {
        let conds = vec![
            text(Field::From, Op::EndsWith, "@klient.pl"),
            text(Field::Subject, Op::Contains, "faktura"),
        ];
        let mut f = filter("a", conds, vec![Action::MarkRead]);
        assert!(!evaluate(std::slice::from_ref(&f), &facts()).mark_read);
        f.mode = MatchMode::Any;
        assert!(evaluate(&[f], &facts()).mark_read);
    }

    #[test]
    fn negation_and_attachment_conditions() {
        let not_firma = Condition::Text {
            field: Field::From,
            op: Op::EndsWith,
            value: "@firma.pl".into(),
            negate: true,
        };
        let f = filter(
            "a",
            vec![not_firma, Condition::HasAttachment { value: false }],
            vec![Action::SetColor {
                color: "green".into(),
            }],
        );
        assert_eq!(evaluate(&[f], &facts()).color.as_deref(), Some("green"));
    }

    #[test]
    fn recipients_field_checks_any_recipient() {
        let f = filter(
            "a",
            vec![text(Field::Recipients, Op::Equals, "OFERTA@firma.pl")],
            vec![Action::AddLabel {
                label: "Oferty".into(),
            }],
        );
        assert_eq!(evaluate(&[f], &facts()).add_labels, vec!["Oferty"]);
    }

    #[test]
    fn stop_and_disabled_filters() {
        let mut first = filter(
            "first",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::AddLabel { label: "A".into() }],
        );
        first.stop = true;
        let second = filter(
            "second",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::AddLabel { label: "B".into() }],
        );
        let mut off = filter(
            "off",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::Star],
        );
        off.enabled = false;
        let out = evaluate(&[off, first, second], &facts());
        assert_eq!(out.matched, vec!["first"]);
        assert_eq!(out.add_labels, vec!["A"]);
        assert!(!out.star);
    }

    #[test]
    fn later_action_overrides_earlier_label_change() {
        let a = filter(
            "a",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::AddLabel { label: "X".into() }],
        );
        let b = filter(
            "b",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::RemoveLabel { label: "X".into() }],
        );
        let out = evaluate(&[a, b], &facts());
        assert!(out.add_labels.is_empty());
        assert_eq!(out.remove_labels, vec!["X"]);
    }

    #[test]
    fn filters_deserialize_from_the_json_the_ui_edits() {
        let f: Vec<Filter> = serde_json::from_str(
            r#"[{"id":"f1","conditions":[{"type":"text","field":"subject","op":"contains","value":"faktura"},{"type":"has_attachment"}],
                 "actions":[{"type":"add_label","label":"Faktury"},{"type":"mark_read"}]}]"#,
        )
        .unwrap();
        assert!(f[0].enabled && f[0].mode == MatchMode::All);
        assert_eq!(f[0].conditions[1], Condition::HasAttachment { value: true });
    }
}
