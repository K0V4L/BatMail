//! Sorting Office: rules that label, flag and colour messages, modelled on The Bat!'s filters.
//!
//! A filter fires when all (or any) of its conditions hold. Filters run in order; a matching filter
//! with `stop` ends processing for that message. Like The Bat!, every filter belongs to one
//! category: incoming, outgoing, read or replied mail (see `Category`). Local actions (labels,
//! flags, colour) are idempotent. Actions with effects outside the message (forward, redirect,
//! auto-reply, export, saving attachments, an external program) are returned as `effects`; the
//! caller runs them at most once per message and event (see `crate::sorting`).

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
    /// The header named in the condition.
    Header,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Contains,
    Equals,
    StartsWith,
    EndsWith,
    /// Regular expression, upper and lower case alike.
    Regex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    /// Larger or older.
    Over,
    /// Smaller or newer.
    Under,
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
        /// Name of the header for `Field::Header`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        header: String,
    },
    HasAttachment {
        #[serde(default = "yes")]
        value: bool,
    },
    /// Size of the message in kilobytes.
    Size { cmp: Compare, kb: u64 },
    /// Days since the date in the message.
    Age { cmp: Compare, days: u32 },
    /// Conditions of their own, so that "A and (B or C)" can be written.
    Group {
        #[serde(default)]
        mode: MatchMode,
        conditions: Vec<Condition>,
    },
}

fn yes() -> bool {
    true
}

/// When a filter runs, like the filter groups of The Bat!'s Sorting Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// New mail from someone else (after "Get new mail" or an import).
    #[default]
    Incoming,
    /// Mail sent from one of the user's own addresses.
    Outgoing,
    /// A message the user opened (it became read).
    Read,
    /// A message the user answered.
    Replied,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Incoming => "incoming",
            Category::Outgoing => "outgoing",
            Category::Read => "read",
            Category::Replied => "replied",
        }
    }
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
    /// Moves the message to a folder (Gmail: adds the label and takes it out of the inbox).
    MoveTo {
        label: String,
    },
    MarkRead,
    Star,
    /// Colour group: green, blue, red, yellow, purple or gray.
    SetColor {
        color: String,
    },
    MarkUnread,
    /// "Park" the message (P in The Bat!).
    Park,
    /// Forwards the message (with its attachments) to `to`; `note` is a template with %Macros
    /// placed above the forwarded text.
    Forward {
        to: String,
        #[serde(default)]
        note: String,
    },
    /// Sends the message unchanged to `to`, with the original sender in Reply-To.
    Redirect {
        to: String,
    },
    /// Answers the sender with a template (%Macros); at most once per sender every few days and
    /// never to automated mail.
    AutoReply {
        #[serde(default)]
        subject: String,
        text: String,
    },
    /// Adds the sender (incoming) or the recipients (outgoing) to the address book.
    CaptureAddress,
    /// Writes the message as an .eml file into a folder the user approved.
    Export {
        folder: String,
    },
    /// Saves the attachments into a folder the user approved.
    SaveAttachments {
        folder: String,
    },
    /// Leaves the message where it is and puts a copy in another folder (Gmail: adds the label).
    CopyTo {
        label: String,
    },
    /// Moves the message to the Trash of StormBox; the server keeps it.
    Delete,
    /// Deletes the message on the server: to its Trash folder, on POP3 for good.
    DeleteFromServer,
    /// Prints the message on the default printer.
    Print,
    /// Runs a program the user approved, with the path of the message as an .eml file.
    RunProgram {
        path: String,
    },
}

impl Action {
    /// Actions that reach outside the local mailbox and must run at most once.
    pub fn is_effect(&self) -> bool {
        matches!(
            self,
            Action::Forward { .. }
                | Action::Redirect { .. }
                | Action::AutoReply { .. }
                | Action::CaptureAddress
                | Action::Export { .. }
                | Action::SaveAttachments { .. }
                | Action::RunProgram { .. }
                | Action::DeleteFromServer
                | Action::Print
        )
    }

    /// Effects that send mail, print or start a program: never run on old or imported mail.
    pub fn is_outbound(&self) -> bool {
        matches!(
            self,
            Action::Forward { .. }
                | Action::Redirect { .. }
                | Action::AutoReply { .. }
                | Action::RunProgram { .. }
                | Action::Print
        )
    }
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
    #[serde(default)]
    pub category: Category,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
    /// Do not run later filters on a message this one matched.
    #[serde(default)]
    pub stop: bool,
    /// Runs only when the user starts the filters by hand.
    #[serde(default)]
    pub manual: bool,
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
    /// Header lines `Name: value`; empty for mail stored before they were kept.
    pub headers: String,
    pub size: u64,
    pub age_secs: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub add_labels: Vec<String>,
    pub remove_labels: Vec<String>,
    /// Folder of the last matching "move" action.
    pub move_to: Option<String>,
    pub copy_to: Vec<String>,
    /// To the local Trash.
    pub delete: bool,
    pub mark_read: bool,
    pub mark_unread: bool,
    pub star: bool,
    pub park: bool,
    pub color: Option<String>,
    /// Ids of the filters that matched, in order.
    pub matched: Vec<String>,
    /// Effects to run, in order, with the id of the filter that asked for each.
    pub effects: Vec<(String, Action)>,
}

/// Lower-case, accent-free text, so "Wycenę" matches "wycene".
pub(crate) fn norm(s: &str) -> String {
    fold(s).nfd().filter(|c| !is_combining_mark(*c)).collect()
}

/// A pattern as the filters use it; an error describes what is wrong with it.
pub fn pattern(value: &str) -> crate::Result<regex::Regex> {
    regex::RegexBuilder::new(value)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| crate::Error::Invalid(e.to_string()))
}

fn text_matches(hay: &str, op: Op, needle: &str) -> bool {
    if op == Op::Regex {
        return pattern(needle).is_ok_and(|p| p.is_match(hay));
    }
    let (h, n) = (norm(hay), norm(needle));
    match op {
        Op::Contains => h.contains(&n),
        Op::Equals => h.trim() == n.trim(),
        Op::StartsWith => h.starts_with(&n),
        Op::EndsWith => h.ends_with(&n),
        Op::Regex => false,
    }
}

/// A condition without a value. "Contains nothing" is true for all mail, which is fine for a
/// colour but not for deleting: see `run`.
fn unfinished(c: &Condition) -> bool {
    match c {
        Condition::Text { op, value, .. } => *op != Op::Equals && value.trim().is_empty(),
        Condition::Group { conditions, .. } => conditions.iter().any(unfinished),
        _ => false,
    }
}

fn holds(mode: MatchMode, conditions: &[Condition], m: &MessageFacts) -> bool {
    !conditions.is_empty()
        && match mode {
            MatchMode::All => conditions.iter().all(|c| condition_holds(c, m)),
            MatchMode::Any => conditions.iter().any(|c| condition_holds(c, m)),
        }
}

fn condition_holds(c: &Condition, m: &MessageFacts) -> bool {
    match c {
        Condition::Size { cmp, kb } => match cmp {
            Compare::Over => m.size > kb.saturating_mul(1024),
            Compare::Under => m.size < kb.saturating_mul(1024),
        },
        Condition::Age { cmp, days } => match cmp {
            Compare::Over => m.age_secs > i64::from(*days) * 86_400,
            Compare::Under => m.age_secs < i64::from(*days) * 86_400,
        },
        Condition::Group { mode, conditions } => holds(*mode, conditions, m),
        // A pattern with a mistake in it says nothing about the message, negated or not.
        Condition::Text {
            op: Op::Regex,
            value,
            ..
        } if value.is_empty() || pattern(value).is_err() => false,
        // Not known what the headers said: neither "is" nor "is not".
        Condition::Text {
            field: Field::Header,
            header,
            ..
        } if m.headers.is_empty() || header.trim().is_empty() => false,
        Condition::HasAttachment { value } => m.has_attachments == *value,
        Condition::Text {
            field,
            op,
            value,
            negate,
            header,
        } => {
            let hit = match field {
                Field::From => {
                    text_matches(&format!("{} <{}>", m.from_name, m.from_email), *op, value)
                        || text_matches(&m.from_email, *op, value)
                }
                Field::Recipients => m.recipients.iter().any(|r| text_matches(r, *op, value)),
                Field::Subject => text_matches(&m.subject, *op, value),
                Field::Body => text_matches(&m.body, *op, value),
                Field::Header => m.headers.lines().any(|l| {
                    l.split_once(':').is_some_and(|(name, v)| {
                        name.trim().eq_ignore_ascii_case(header.trim())
                            && text_matches(v.trim(), *op, value)
                    })
                }),
            };
            hit != *negate
        }
    }
}

/// Runs every enabled filter, whatever its category (the categories are chosen by the caller,
/// see `evaluate_for`).
pub fn evaluate(filters: &[Filter], m: &MessageFacts) -> Outcome {
    run(filters.iter(), m)
}

/// Runs the filters of one category that run by themselves.
pub fn evaluate_for(filters: &[Filter], category: Category, m: &MessageFacts) -> Outcome {
    run(
        filters
            .iter()
            .filter(|f| f.category == category && !f.manual),
        m,
    )
}

/// Runs the filters of one category, those kept for running by hand included.
pub fn evaluate_by_hand(filters: &[Filter], category: Category, m: &MessageFacts) -> Outcome {
    run(filters.iter().filter(|f| f.category == category), m)
}

fn run<'a>(filters: impl Iterator<Item = &'a Filter>, m: &MessageFacts) -> Outcome {
    let mut out = Outcome::default();
    for f in filters.filter(|f| f.enabled && !f.conditions.is_empty()) {
        let deletes = f
            .actions
            .iter()
            .any(|a| matches!(a, Action::Delete | Action::DeleteFromServer));
        if deletes && f.conditions.iter().any(unfinished) {
            continue;
        }
        if !holds(f.mode, &f.conditions, m) {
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
                Action::MoveTo { label } if !label.trim().is_empty() => {
                    out.move_to = Some(label.trim().to_string())
                }
                Action::MoveTo { .. } => {}
                Action::CopyTo { label } => {
                    let label = label.trim().to_string();
                    if !label.is_empty() && !out.copy_to.contains(&label) {
                        out.copy_to.push(label);
                    }
                }
                Action::Delete => out.delete = true,
                Action::MarkRead => (out.mark_read, out.mark_unread) = (true, false),
                Action::MarkUnread => (out.mark_read, out.mark_unread) = (false, true),
                Action::Star => out.star = true,
                Action::Park => out.park = true,
                Action::SetColor { color } => out.color = Some(color.clone()),
                effect => out.effects.push((f.id.clone(), effect.clone())),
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
            headers: "List-Id: <news.klient.pl>\nX-Spam-Flag: YES".into(),
            size: 5000,
            age_secs: 10 * 86_400,
        }
    }

    fn text(field: Field, op: Op, value: &str) -> Condition {
        Condition::Text {
            field,
            op,
            value: value.into(),
            negate: false,
            header: String::new(),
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
            manual: false,
            category: Category::Incoming,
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

    fn header(name: &str, op: Op, value: &str, negate: bool) -> Condition {
        Condition::Text {
            field: Field::Header,
            op,
            value: value.into(),
            negate,
            header: name.into(),
        }
    }

    #[test]
    fn headers_size_age_patterns_and_groups() {
        let on = |c: Condition| condition_holds(&c, &facts());
        assert!(on(header("list-id", Op::Contains, "NEWS.", false)));
        assert!(!on(header("List-Id", Op::Contains, "YES", false)));
        assert!(on(header("X-Missing", Op::Contains, "a", true)));
        let mut old = facts();
        old.headers.clear();
        assert!(!condition_holds(
            &header("X-Missing", Op::Contains, "a", true),
            &old
        ));

        let (over, under) = (Compare::Over, Compare::Under);
        assert!(on(Condition::Size { cmp: over, kb: 4 }));
        assert!(!on(Condition::Size { cmp: under, kb: 4 }));
        assert!(on(Condition::Age { cmp: over, days: 9 }));
        assert!(on(Condition::Age {
            cmp: under,
            days: 11
        }));

        assert!(on(text(Field::Subject, Op::Regex, r"^zapytanie\s+\w+")));
        assert!(!on(text(Field::Subject, Op::Regex, r"^\d")));

        let group = Condition::Group {
            mode: MatchMode::Any,
            conditions: vec![
                text(Field::Subject, Op::Contains, "faktura"),
                text(Field::Subject, Op::Contains, "ofert"),
            ],
        };
        let mut f = filter(
            "a",
            vec![text(Field::From, Op::Contains, "anna"), group],
            vec![Action::Star],
        );
        assert!(evaluate(std::slice::from_ref(&f), &facts()).star);
        f.conditions[0] = text(Field::From, Op::Contains, "piotr");
        assert!(!evaluate(&[f], &facts()).star);
    }

    #[test]
    fn a_broken_pattern_matches_nothing_and_unfinished_filters_do_not_delete() {
        for negate in [false, true] {
            for value in ["(", ""] {
                let c = Condition::Text {
                    field: Field::Subject,
                    op: Op::Regex,
                    value: value.into(),
                    negate,
                    header: String::new(),
                };
                assert!(!condition_holds(&c, &facts()));
            }
        }
        let all_mail = vec![text(Field::Subject, Op::Contains, "")];
        let mark = filter("a", all_mail.clone(), vec![Action::Star]);
        assert!(evaluate(&[mark], &facts()).star);
        let delete = filter("b", all_mail, vec![Action::Delete, Action::Star]);
        assert!(evaluate(&[delete], &facts()).matched.is_empty());
    }

    #[test]
    fn filters_kept_for_hand_do_not_run_by_themselves() {
        let mut f = filter(
            "a",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![
                Action::Delete,
                Action::CopyTo {
                    label: "Kopie".into(),
                },
            ],
        );
        f.manual = true;
        let f = [f];
        assert!(evaluate_for(&f, Category::Incoming, &facts())
            .matched
            .is_empty());
        let out = evaluate_by_hand(&f, Category::Incoming, &facts());
        assert!(out.delete);
        assert_eq!(out.copy_to, ["Kopie"]);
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
            header: String::new(),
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
    fn categories_select_filters_and_effects_are_collected() {
        let mut out_f = filter(
            "out",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![Action::CaptureAddress],
        );
        out_f.category = Category::Outgoing;
        let inc = filter(
            "in",
            vec![text(Field::Subject, Op::Contains, "ofert")],
            vec![
                Action::Forward {
                    to: "szef@firma.pl".into(),
                    note: String::new(),
                },
                Action::MarkRead,
                Action::MarkUnread,
            ],
        );
        let filters = [out_f, inc];
        let o = evaluate_for(&filters, Category::Incoming, &facts());
        assert_eq!(o.matched, vec!["in"]);
        assert!(o.mark_unread && !o.mark_read, "the later action wins");
        assert_eq!(o.effects.len(), 1);
        assert_eq!(o.effects[0].0, "in");
        let o = evaluate_for(&filters, Category::Outgoing, &facts());
        assert_eq!(o.effects, vec![("out".to_string(), Action::CaptureAddress)]);
        assert!(evaluate_for(&filters, Category::Read, &facts())
            .matched
            .is_empty());
    }

    #[test]
    fn filters_deserialize_from_the_json_the_ui_edits() {
        let f: Vec<Filter> = serde_json::from_str(
            r#"[{"id":"f1","conditions":[{"type":"text","field":"subject","op":"contains","value":"faktura"},{"type":"has_attachment"}],
                 "actions":[{"type":"add_label","label":"Faktury"},{"type":"mark_read"}]}]"#,
        )
        .unwrap();
        assert!(f[0].enabled && f[0].mode == MatchMode::All);
        assert_eq!(
            f[0].category,
            Category::Incoming,
            "older filters are incoming filters"
        );
        assert_eq!(f[0].conditions[1], Condition::HasAttachment { value: true });
    }
}
