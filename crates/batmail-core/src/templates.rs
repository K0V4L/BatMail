//! Message templates with `%Macro` expansion, modelled on The Bat! templates.
//!
//! Supported macros (case-insensitive):
//!
//! | Macro | Expands to |
//! | --- | --- |
//! | `%Quotes` | the original message, every line prefixed with `> ` |
//! | `%Text` | the original message body, unquoted |
//! | `%OFromName`, `%OFromAddr` | sender of the original message |
//! | `%OSubj`, `%ODate`, `%OTime`, `%OMsgID` | subject, date, time and Message-ID of the original |
//! | `%FromName`, `%FromAddr` | the account the new message is sent from |
//! | `%ToName`, `%ToAddr` | first recipient of the new message |
//! | `%Subject`, `%Date`, `%Time` | new subject, current date and time |
//! | `%Cursor` | marker only: where the caret should land (removed from the text) |
//! | `%Signature` | `SIGNATURE_MARKER`, replaced by the signature chosen by the rules engine |
//! | `%%` | a literal `%` |
//!
//! An unknown `%Name` is left as written. Dates are formatted by the caller, so expansion is pure.

use serde::{Deserialize, Serialize};

/// Placeholder that the composer swaps for the resolved signature when the message is built.
pub const SIGNATURE_MARKER: &str = "[[STOPKA]]";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Original {
    #[serde(default)]
    pub from_name: String,
    #[serde(default)]
    pub from_addr: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub message_id: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MacroContext {
    #[serde(default)]
    pub original: Option<Original>,
    #[serde(default)]
    pub from_name: String,
    #[serde(default)]
    pub from_addr: String,
    #[serde(default)]
    pub to_name: String,
    #[serde(default)]
    pub to_addr: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expanded {
    pub text: String,
    /// Caret position as a character offset into `text`, from `%Cursor`.
    pub cursor: Option<usize>,
}

/// Prefixes every line with `> ` (nested quotes become `>>` without a space). Blank lines
/// become a bare `>`, and trailing blank lines are dropped.
pub fn quote(body: &str) -> String {
    let body = body.replace("\r\n", "\n");
    let body = body.trim_end_matches('\n');
    body.split('\n')
        .map(|l| {
            let l = l.trim_end();
            if l.is_empty() {
                ">".to_string()
            } else if l.starts_with('>') {
                format!(">{l}")
            } else {
                format!("> {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn lookup(name: &str, ctx: &MacroContext) -> Option<String> {
    let o = ctx.original.as_ref();
    let orig = |f: fn(&Original) -> &String| o.map(|o| f(o).clone()).unwrap_or_default();
    Some(match name.to_ascii_lowercase().as_str() {
        "quotes" => o.map(|o| quote(&o.body)).unwrap_or_default(),
        "text" => orig(|o| &o.body),
        "ofromname" => orig(|o| &o.from_name),
        "ofromaddr" => orig(|o| &o.from_addr),
        "osubj" => orig(|o| &o.subject),
        "odate" => orig(|o| &o.date),
        "otime" => orig(|o| &o.time),
        "omsgid" => orig(|o| &o.message_id),
        "fromname" => ctx.from_name.clone(),
        "fromaddr" => ctx.from_addr.clone(),
        "toname" => ctx.to_name.clone(),
        "toaddr" => ctx.to_addr.clone(),
        "subject" => ctx.subject.clone(),
        "date" => ctx.date.clone(),
        "time" => ctx.time.clone(),
        "signature" => SIGNATURE_MARKER.to_string(),
        _ => return None,
    })
}

pub fn expand(template: &str, ctx: &MacroContext) -> Expanded {
    let mut out = String::with_capacity(template.len());
    let mut cursor = None;
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        if matches!(chars.peek(), Some((_, '%'))) {
            chars.next();
            out.push('%');
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while let Some(&(j, n)) = chars.peek() {
            if n.is_ascii_alphanumeric() {
                end = j + n.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        let name = &template[start..end];
        if name.eq_ignore_ascii_case("cursor") {
            cursor.get_or_insert(out.chars().count());
        } else if let Some(v) = lookup(name, ctx) {
            out.push_str(&v);
        } else {
            out.push('%');
            out.push_str(name);
        }
    }
    Expanded { text: out, cursor }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        template: String,
        context: MacroContext,
        expected_text: String,
        expected_cursor: Option<usize>,
    }

    /// Shared with the TypeScript fallback (`tests/templates.test.ts`).
    #[test]
    fn shared_fixtures() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../../tests/fixtures/templates.json")).unwrap();
        assert!(!cases.is_empty());
        for c in cases {
            let e = expand(&c.template, &c.context);
            assert_eq!(e.text, c.expected_text, "{}", c.name);
            assert_eq!(e.cursor, c.expected_cursor, "{}", c.name);
        }
    }

    #[test]
    fn quoting_rules() {
        assert_eq!(quote("a\r\n\r\nb\n\n"), "> a\n>\n> b");
        assert_eq!(quote("> już cytat\nnowa"), ">> już cytat\n> nowa");
    }
}
