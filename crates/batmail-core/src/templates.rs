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
//! | `%ODateEn`, `%OTimeLongEn`, `%DateEn`, `%TimeLongEn` | the same dates written in English |
//! | `%OInitials` | initials of the original sender (StormBox's own macro) |
//! | `%QuoteStyle="%OInitials>"` | the prefix of the `%Quotes` that come after it |
//! | `%If:"a"="b":"then":"else"` | one of two texts; also `<>`, and `%If:"a":...` (not empty) |
//! | `%Cookie="Name"` | a random line of a Quick Template or an approved text file |
//! | `%Put="/path"` | the text of an approved file |
//! | `%AttachFile="/path"` | nothing in the text; the file goes to `Expanded::attach` |
//! | `%%` | a literal `%` |
//!
//! Arguments may be quoted with `"`, `'` or a backtick, so that an `%If` can hold another one.
//! Files are read by the caller, who decides which ones a template may use (`MacroContext::files`).
//! An unknown `%Name` is left as written. Dates are formatted by the caller, so expansion is pure.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    #[serde(default)]
    pub date_en: String,
    #[serde(default)]
    pub time_en: String,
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
    pub quick_templates: BTreeMap<String, String>,
    #[serde(default)]
    pub date_en: String,
    #[serde(default)]
    pub time_en: String,
    /// Text files for `%Put` and `%Cookie`, by path. A file that is not here is left out.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Random number for `%Cookie`.
    #[serde(default)]
    pub random: u32,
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
    /// Files asked for with `%AttachFile`.
    #[serde(default)]
    pub attach: Vec<String>,
}

/// What a macro changes for the rest of the template.
#[derive(Default)]
struct State {
    prefix: Option<String>,
    attach: Vec<String>,
}

/// Prefixes every line with `> ` (nested quotes become `>>` without a space). Blank lines
/// become a bare `>`, and trailing blank lines are dropped.
pub fn quote(body: &str) -> String {
    quote_with(body, "> ")
}

/// A line that is already a quote: `> text`, or `AN> text` with initials.
fn is_quoted(line: &str) -> bool {
    line.find('>').is_some_and(|i| {
        line[..i].chars().count() <= 3 && line[..i].chars().all(char::is_uppercase)
    })
}

fn quote_with(body: &str, prefix: &str) -> String {
    if body.trim().is_empty() {
        return String::new();
    }
    let bare = prefix.trim_end();
    let body = body.replace("\r\n", "\n");
    let body = body.trim_end_matches('\n');
    body.split('\n')
        .map(|l| {
            let l = l.trim_end();
            if l.is_empty() {
                bare.to_string()
            } else if bare.ends_with('>') && is_quoted(l) {
                l.replacen('>', ">>", 1)
            } else {
                format!("{bare} {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn initials(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c == '-')
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(3)
        .flat_map(char::to_uppercase)
        .collect()
}

fn lookup(name: &str, ctx: &MacroContext) -> Option<String> {
    let o = ctx.original.as_ref();
    let orig = |f: fn(&Original) -> &String| o.map(|o| f(o).clone()).unwrap_or_default();
    Some(match name.to_ascii_lowercase().as_str() {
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
        "odateen" => orig(|o| &o.date_en),
        "otimelongen" => orig(|o| &o.time_en),
        "oinitials" => initials(&orig(|o| &o.from_name)),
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
        "dateen" => ctx.date_en.clone(),
        "timelongen" => ctx.time_en.clone(),
        "signature" => SIGNATURE_MARKER.to_string(),
        _ => return None,
    })
}

pub fn expand(template: &str, ctx: &MacroContext) -> Expanded {
    let mut state = State::default();
    let mut expanded = expand_at(template, ctx, &mut state, 0);
    expanded.attach = state.attach;
    expanded
}

/// Text in quotes at the start of `rest`, and the bytes it took.
fn quoted(rest: &str) -> Option<(&str, usize)> {
    let mark = rest.chars().next().filter(|c| "\"'`".contains(*c))?;
    let end = rest[1..].find(mark)?;
    Some((&rest[1..1 + end], end + 2))
}

/// `="Name"` or `("Name")` after a macro: the name and the bytes it took.
fn argument(rest: &str) -> Option<(&str, usize)> {
    if let Some(rest) = rest.strip_prefix('=') {
        return quoted(rest).map(|(a, used)| (a, used + 1));
    }
    let (a, used) = quoted(rest.strip_prefix('(')?)?;
    rest[1 + used..].starts_with(')').then_some((a, used + 2))
}

/// The parts of `:"a"="b":"then":"else"`.
struct Choice<'a> {
    left: &'a str,
    /// Should the two be equal, and the other one. None: is `left` anything at all.
    compare: Option<(bool, &'a str)>,
    then: &'a str,
    otherwise: &'a str,
}

fn choice(rest: &str) -> Option<(Choice<'_>, usize)> {
    let mut at = 0;
    let mut part = |before: &str| {
        let tail = rest[at..].strip_prefix(before)?;
        let (text, used) = quoted(tail)?;
        at += before.len() + used;
        Some(text)
    };
    let left = part(":")?;
    let compare = part("=")
        .map(|b| (true, b))
        .or_else(|| part("<>").map(|b| (false, b)));
    let then = part(":")?;
    let otherwise = part(":").unwrap_or_default();
    Some((
        Choice {
            left,
            compare,
            then,
            otherwise,
        },
        at,
    ))
}

fn quick<'a>(ctx: &'a MacroContext, name: &str) -> Option<&'a String> {
    ctx.quick_templates
        .iter()
        .find(|(k, _)| k.to_lowercase() == name.to_lowercase())
        .map(|(_, v)| v)
}

fn expand_at(template: &str, ctx: &MacroContext, state: &mut State, depth: usize) -> Expanded {
    let mut out = String::with_capacity(template.len());
    let mut cursor = None;
    let mut rest = template;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            out.push('%');
            rest = after;
            continue;
        }
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let name = &rest[..end];
        rest = &rest[end..];
        let lower = name.to_ascii_lowercase();
        // Text with macros of its own, put in at this place.
        let mut nested = None;
        match lower.as_str() {
            "cursor" => {
                cursor.get_or_insert(out.chars().count());
                continue;
            }
            "quotes" => {
                let body = ctx.original.as_ref().map_or("", |o| &o.body);
                out.push_str(&quote_with(body, state.prefix.as_deref().unwrap_or("> ")));
                continue;
            }
            "qinclude" | "put" | "cookie" | "attachfile" | "quotestyle" => {
                if let Some((arg, used)) = argument(rest) {
                    rest = &rest[used..];
                    match lower.as_str() {
                        "qinclude" => nested = quick(ctx, arg).map(String::as_str),
                        "put" => {
                            out.push_str(ctx.files.get(arg).map_or("", |f| f.trim_end()));
                        }
                        "cookie" => {
                            let lines: Vec<&str> = quick(ctx, arg)
                                .or_else(|| ctx.files.get(arg))
                                .map(|text| text.lines().filter(|l| !l.trim().is_empty()).collect())
                                .unwrap_or_default();
                            if !lines.is_empty() {
                                out.push_str(lines[ctx.random as usize % lines.len()].trim_end());
                            }
                        }
                        "attachfile" => {
                            if !state.attach.iter().any(|a| a == arg) {
                                state.attach.push(arg.to_string());
                            }
                        }
                        _ => {
                            let prefix = expand_at(arg, ctx, &mut State::default(), depth + 1);
                            state.prefix = Some(prefix.text).filter(|p| !p.trim().is_empty());
                        }
                    }
                    if nested.is_none() {
                        continue;
                    }
                }
            }
            "if" => {
                if let Some((c, used)) = choice(rest) {
                    rest = &rest[used..];
                    let value = |text| expand_at(text, ctx, &mut State::default(), depth + 1).text;
                    let left = value(c.left);
                    let yes = match c.compare {
                        Some((equal, right)) => {
                            (left.trim().to_lowercase() == value(right).trim().to_lowercase())
                                == equal
                        }
                        None => !left.trim().is_empty(),
                    };
                    nested = Some(if yes { c.then } else { c.otherwise });
                }
            }
            _ => {}
        }
        if let Some(text) = nested {
            if depth < MAX_INCLUDE_DEPTH {
                let inner = expand_at(text, ctx, state, depth + 1);
                if let Some(c) = inner.cursor {
                    cursor.get_or_insert(out.chars().count() + c);
                }
                out.push_str(&inner.text);
            }
        } else if let Some(v) = lookup(name, ctx) {
            out.push_str(&v);
        } else {
            out.push('%');
            out.push_str(name);
        }
    }
    out.push_str(rest);
    Expanded {
        text: out,
        cursor,
        attach: Vec::new(),
    }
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
        #[serde(default)]
        expected_attach: Vec<String>,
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
            assert_eq!(e.attach, c.expected_attach, "{}", c.name);
        }
    }

    #[test]
    fn quoting_rules() {
        assert_eq!(quote("a\r\n\r\nb\n\n"), "> a\n>\n> b");
        assert_eq!(quote("\n"), "");
        assert_eq!(quote("> już cytat\nnowa"), ">> już cytat\n> nowa");
    }
}
