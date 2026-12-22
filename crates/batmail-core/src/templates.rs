//! Message templates with `%Macro` expansion, modelled on The Bat! templates.
//!
//! Supported macros (case-insensitive):
//!
//! | Macro | Expands to |
//! | --- | --- |
//! | `%Quotes` | the original message, every line prefixed with `> ` |
//! | `%Text` | the original message body, unquoted |
//! | `%OFromName`, `%OFromAddr` | sender of the original message |
//! | `%OFromFName`, `%OFromLName` | first and last name of the original sender |
//! | `%OSubj`, `%ODate`, `%OTime`, `%OMsgID` | subject, date, time and Message-ID of the original |
//! | `%OTo`, `%OCC` | recipients of the original |
//! | `%FromName`, `%FromAddr` | the account the new message is sent from |
//! | `%ToName`, `%ToAddr` | first recipient of the new message |
//! | `%ToFName`, `%ToLName` | first and last name of that recipient |
//! | `%Subject`, `%Date`, `%Time` | new subject, current date and time |
//! | `%Cursor` | marker only: where the caret should land (removed from the text) |
//! | `%Signature` | `SIGNATURE_MARKER`, replaced by the signature chosen by the rules engine |
//! | `%QInclude="Name"` | the Quick Template `Name`, expanded in place (nesting up to 5 levels) |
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
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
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
    /// Quick Templates by name, for `%QInclude`.
    #[serde(default)]
    pub quick_templates: std::collections::BTreeMap<String, String>,
}

/// How deep `%QInclude` may nest (a template including itself stops here).
const MAX_INCLUDE_DEPTH: usize = 5;

/// First word of a name, and the rest.
fn split_name(name: &str) -> (String, String) {
    let name = name.trim();
    match name.split_once(char::is_whitespace) {
        Some((first, last)) => (first.to_string(), last.trim().to_string()),
        None => (name.to_string(), String::new()),
    }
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
    if body.trim().is_empty() {
        return String::new();
    }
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
        "ofromfname" => split_name(&orig(|o| &o.from_name)).0,
        "ofromlname" => split_name(&orig(|o| &o.from_name)).1,
        "oto" => orig(|o| &o.to),
        "occ" => orig(|o| &o.cc),
        "osubj" => orig(|o| &o.subject),
        "odate" => orig(|o| &o.date),
        "otime" => orig(|o| &o.time),
        "omsgid" => orig(|o| &o.message_id),
        "fromname" => ctx.from_name.clone(),
        "fromaddr" => ctx.from_addr.clone(),
        "toname" => ctx.to_name.clone(),
        "toaddr" => ctx.to_addr.clone(),
        "tofname" => split_name(&ctx.to_name).0,
        "tolname" => split_name(&ctx.to_name).1,
        "subject" => ctx.subject.clone(),
        "date" => ctx.date.clone(),
        "time" => ctx.time.clone(),
        "signature" => SIGNATURE_MARKER.to_string(),
        _ => return None,
    })
}

pub fn expand(template: &str, ctx: &MacroContext) -> Expanded {
    expand_at(template, ctx, 0)
}

/// `="Name"` or `("Name")` after `%QInclude`: the name and the bytes it took.
fn include_argument(rest: &str) -> Option<(&str, usize)> {
    let (open, close) = if rest.starts_with("=\"") {
        (2, "\"")
    } else if rest.starts_with("(\"") {
        (2, "\")")
    } else {
        return None;
    };
    let end = rest[open..].find(close)?;
    Some((&rest[open..open + end], open + end + close.len()))
}

fn expand_at(template: &str, ctx: &MacroContext, depth: usize) -> Expanded {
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
        if name.eq_ignore_ascii_case("qinclude") {
            if let Some((included, used)) = include_argument(&template[end..]) {
                while chars.peek().is_some_and(|&(j, _)| j < end + used) {
                    chars.next();
                }
                let body = ctx
                    .quick_templates
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(included))
                    .map(|(_, v)| v);
                if let (Some(body), true) = (body, depth < MAX_INCLUDE_DEPTH) {
                    let inner = expand_at(body, ctx, depth + 1);
                    if let Some(c) = inner.cursor {
                        cursor.get_or_insert(out.chars().count() + c);
                    }
                    out.push_str(&inner.text);
                }
                continue;
            }
        }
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
        assert_eq!(quote("\n"), "");
        assert_eq!(quote("> już cytat\nnowa"), ">> już cytat\n> nowa");
    }
}
