//! Exporting messages to `.eml` (one file per message), `.mbox` (mboxrd) and `.csv`.
//!
//! The local cache does not keep the original bytes of a message, so each one is written anew
//! (RFC 5322 + MIME) from what is stored: headers, plain and HTML text, labels, flags and the
//! attachments kept on this Mac. Importing the result into StormBox, Thunderbird, Apple Mail or
//! The Bat! gives the same message; it is not byte-identical to the copy on the server.

use crate::{addressbook::csv_cell, attachments::safe_filename, store::Store, Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::io::Write;

/// Which messages to export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Scope {
    /// The given messages.
    Messages { ids: Vec<i64> },
    /// A label/folder, including the virtual ones (`STARRED`, `UNREAD`, `PARKED`, `ATTACHMENTS`).
    Label { label: String },
    /// Every message of the account.
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageFormat {
    Eml,
    Mbox,
    Csv,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, Default)]
pub struct ExportedAttachment {
    pub filename: String,
    pub content_type: String,
    /// None when only the entry is known (not downloaded or deleted locally).
    pub content: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub struct ExportedMessage {
    pub rfc_message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub date_ts: i64,
    pub body_text: String,
    pub body_html: Option<String>,
    pub labels: Vec<String>,
    pub seen: bool,
    pub starred: bool,
    pub attachments: Vec<ExportedAttachment>,
    /// The original bytes, kept for signed or encrypted messages: written out unchanged, so the
    /// signature can still be checked and the content decrypted elsewhere.
    pub raw: Option<Vec<u8>>,
}

impl Store {
    /// Ids of the messages in `scope`, oldest first (the order mail programs expect in an mbox).
    pub fn export_ids(&self, account_id: i64, scope: &Scope) -> Result<Vec<i64>> {
        let ids = match scope {
            Scope::Messages { ids } => {
                let mut stmt = self
                    .conn
                    .prepare("SELECT date_ts FROM messages WHERE account_id = ?1 AND id = ?2")?;
                let mut found = Vec::new();
                for id in ids {
                    if let Ok(ts) = stmt.query_row(params![account_id, id], |r| r.get::<_, i64>(0))
                    {
                        found.push((ts, *id));
                    }
                }
                found.sort();
                found.dedup();
                found.into_iter().map(|(_, id)| id).collect()
            }
            Scope::Label { label } => {
                let mut stmt = self.conn.prepare(
                    "SELECT m.id FROM messages m WHERE m.account_id = ?1
                       AND (CASE WHEN ?2 = 'TRASH' THEN m.trashed = 1
                                 OR EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = 'TRASH')
                            ELSE m.trashed = 0 END)
                       AND (CASE ?2 WHEN 'TRASH' THEN 1 WHEN 'STARRED' THEN m.starred = 1
                            WHEN 'UNREAD' THEN m.seen = 0
                            WHEN 'PARKED' THEN m.parked = 1
                            WHEN 'ATTACHMENTS' THEN m.has_attachments = 1
                            ELSE EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = ?2) END)
                     ORDER BY m.date_ts, m.id",
                )?;
                let v = stmt
                    .query_map(params![account_id, label], |r| r.get(0))?
                    .collect::<std::result::Result<Vec<i64>, _>>()?;
                v
            }
            Scope::All => {
                let mut stmt = self.conn.prepare(
                    "SELECT id FROM messages WHERE account_id = ?1 ORDER BY date_ts, id",
                )?;
                let v = stmt
                    .query_map([account_id], |r| r.get(0))?
                    .collect::<std::result::Result<Vec<i64>, _>>()?;
                v
            }
        };
        Ok(ids)
    }

    /// Everything stored about one message, for writing it out.
    pub fn export_message(&self, account_id: i64, id: i64) -> Result<Option<ExportedMessage>> {
        let row = self.conn.query_row(
            "SELECT rfc_message_id, in_reply_to, references_json, subject, from_name, from_email, date_ts,
                    body_text, body_html, seen, starred
             FROM messages WHERE account_id = ?1 AND id = ?2",
            params![account_id, id],
            |r| {
                let refs: String = r.get(2)?;
                Ok(ExportedMessage {
                    rfc_message_id: r.get(0)?,
                    in_reply_to: r.get(1)?,
                    references: serde_json::from_str(&refs).unwrap_or_default(),
                    subject: r.get(3)?,
                    from: Person { name: r.get(4)?, email: r.get(5)? },
                    date_ts: r.get(6)?,
                    body_text: r.get(7)?,
                    body_html: r.get(8)?,
                    seen: r.get(9)?,
                    starred: r.get(10)?,
                    ..Default::default()
                })
            },
        );
        let mut m = match row {
            Ok(m) => m,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut stmt = self.conn.prepare(
            "SELECT kind, name, email FROM message_recipients WHERE message_id = ?1 ORDER BY rowid",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Person {
                    name: r.get(1)?,
                    email: r.get(2)?,
                },
            ))
        })?;
        for row in rows {
            let (kind, p) = row?;
            match kind.as_str() {
                "to" => m.to.push(p),
                "cc" => m.cc.push(p),
                _ => m.bcc.push(p),
            }
        }
        let mut stmt = self
            .conn
            .prepare("SELECT label FROM message_labels WHERE message_id = ?1 ORDER BY label")?;
        m.raw = self
            .conn
            .query_row(
                "SELECT raw FROM message_security WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        m.labels = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        let mut stmt = self
            .conn
            .prepare("SELECT filename, content_type, content FROM message_attachments WHERE message_id = ?1 ORDER BY id")?;
        m.attachments = stmt
            .query_map([id], |r| {
                Ok(ExportedAttachment {
                    filename: r.get(0)?,
                    content_type: r.get(1)?,
                    content: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Some(m))
    }
}

// ---------------------------------------------------------------------------------------------
// Dates

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

struct DateParts {
    y: i64,
    mo: u32,
    d: u32,
    h: i64,
    mi: i64,
    s: i64,
    wd: usize,
}

fn parts(ts: i64) -> DateParts {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    DateParts {
        y,
        mo,
        d,
        h: secs / 3600,
        mi: secs % 3600 / 60,
        s: secs % 60,
        wd: (days + 4).rem_euclid(7) as usize,
    }
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `Mon, 21 Dec 2026 09:49:39 +0000`
pub fn rfc2822(ts: i64) -> String {
    let p = parts(ts);
    format!(
        "{}, {} {} {} {:02}:{:02}:{:02} +0000",
        DAYS[p.wd],
        p.d,
        MONTHS[p.mo as usize - 1],
        p.y,
        p.h,
        p.mi,
        p.s
    )
}

/// `Mon Dec 21 09:49:39 2026`, for the mbox `From ` line.
fn asctime(ts: i64) -> String {
    let p = parts(ts);
    format!(
        "{} {} {:>2} {:02}:{:02}:{:02} {}",
        DAYS[p.wd],
        MONTHS[p.mo as usize - 1],
        p.d,
        p.h,
        p.mi,
        p.s,
        p.y
    )
}

/// `2026-12-21 09:49` (UTC), for CSV and file names.
pub fn iso_minutes(ts: i64) -> String {
    let p = parts(ts);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", p.y, p.mo, p.d, p.h, p.mi)
}

// ---------------------------------------------------------------------------------------------
// MIME writing

fn clean_header(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// RFC 2047 encoded words (UTF-8, base64), each under 76 characters, never splitting a character.
fn encode_words(s: &str) -> String {
    let mut words = Vec::new();
    let mut chunk = String::new();
    for c in s.chars() {
        if chunk.len() + c.len_utf8() > 45 {
            words.push(format!("=?UTF-8?B?{}?=", STANDARD.encode(chunk.as_bytes())));
            chunk.clear();
        }
        chunk.push(c);
    }
    if !chunk.is_empty() {
        words.push(format!("=?UTF-8?B?{}?=", STANDARD.encode(chunk.as_bytes())));
    }
    words.join("\r\n ")
}

/// Unstructured header text (Subject).
fn header_text(s: &str) -> String {
    let s = clean_header(s);
    if s.is_ascii() && !s.contains("=?") && s.len() <= 900 {
        s
    } else {
        encode_words(&s)
    }
}

fn mailbox(p: &Person) -> String {
    let email = clean_header(&p.email).replace([' ', '<', '>', ','], "");
    let name = clean_header(&p.name);
    if name.is_empty() || name == email {
        return format!("<{email}>");
    }
    let display = if name.is_ascii() && !name.contains("=?") {
        if name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " !#$%&'*+-/=?^_`{|}~".contains(c))
        {
            name
        } else {
            format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
        }
    } else {
        encode_words(&name)
    };
    format!("{display} <{email}>")
}

fn address_list(people: &[Person]) -> String {
    people
        .iter()
        .map(mailbox)
        .collect::<Vec<_>>()
        .join(",\r\n ")
}

/// Quoted-printable for UTF-8 text with CRLF line ends.
fn quoted_printable(text: &str) -> String {
    let mut out = String::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.split('\n') {
        let mut width = 0;
        let bytes = line.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            let last = i + 1 == bytes.len();
            let literal =
                (b == b' ' || b == b'\t') && !last || (33..=126).contains(&b) && b != b'=';
            let piece = if literal {
                (b as char).to_string()
            } else {
                format!("={b:02X}")
            };
            if width + piece.len() > 75 {
                out.push_str("=\r\n");
                width = 0;
            }
            width += piece.len();
            out.push_str(&piece);
        }
        out.push_str("\r\n");
    }
    // `split` yields one more line than there are line ends.
    out.truncate(out.len() - 2);
    out
}

fn base64_lines(data: &[u8]) -> String {
    let enc = STANDARD.encode(data);
    let mut out = String::with_capacity(enc.len() + enc.len() / 76 * 2 + 2);
    for chunk in enc.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

fn param_filename(name: &str) -> String {
    let name = safe_filename(name);
    if name.is_ascii() {
        format!("filename=\"{}\"", name.replace(['\\', '"'], "_"))
    } else {
        // RFC 2231, understood by every current mail program.
        let mut enc = String::new();
        for b in name.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                enc.push(b as char);
            } else {
                enc.push_str(&format!("%{b:02X}"));
            }
        }
        format!("filename*=UTF-8''{enc}")
    }
}

fn safe_content_type(ct: &str) -> String {
    let ct = ct.trim().to_ascii_lowercase();
    let ok = ct.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && ct
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/.+-".contains(c))
    });
    if ok {
        ct
    } else {
        "application/octet-stream".into()
    }
}

fn boundary(m: &ExportedMessage, part: &str) -> String {
    // "=_" can never occur in base64 or quoted-printable bodies, so the boundary is unique.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in m
        .rfc_message_id
        .bytes()
        .chain(m.date_ts.to_le_bytes())
        .chain(part.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("=_StormBox_{part}_{h:016x}")
}

/// One message as RFC 5322 bytes with CRLF line ends.
pub fn to_eml(m: &ExportedMessage) -> Vec<u8> {
    if let Some(raw) = &m.raw {
        // Signed/encrypted: the original, with labels and flags as extra top-level headers
        // (they are outside what a PGP/MIME or S/MIME signature covers).
        let mut out = Vec::with_capacity(raw.len() + 128);
        let labels = header_text(&m.labels.join(","));
        if !labels.is_empty() {
            out.extend_from_slice(format!("X-Gmail-Labels: {labels}\r\n").as_bytes());
        }
        out.extend_from_slice(if m.seen {
            b"Status: RO\r\n"
        } else {
            b"Status: O\r\n"
        });
        if m.starred {
            out.extend_from_slice(b"X-Status: F\r\n");
        }
        out.extend_from_slice(raw);
        return out;
    }
    let mut h = String::new();
    let mut header = |name: &str, value: String| {
        if !value.is_empty() {
            h.push_str(&format!("{name}: {value}\r\n"));
        }
    };
    header("Date", rfc2822(m.date_ts));
    header(
        "From",
        if m.from.email.is_empty() {
            String::new()
        } else {
            mailbox(&m.from)
        },
    );
    header("To", address_list(&m.to));
    header("Cc", address_list(&m.cc));
    header("Bcc", address_list(&m.bcc));
    header("Subject", header_text(&m.subject));
    let id = |s: &str| clean_header(s).replace(' ', "");
    header("Message-ID", id(&m.rfc_message_id));
    header("In-Reply-To", id(&m.in_reply_to));
    header(
        "References",
        m.references
            .iter()
            .map(|r| id(r))
            .filter(|r| !r.is_empty())
            .collect::<Vec<_>>()
            .join("\r\n "),
    );
    // Gmail Takeout's header for labels; Thunderbird keeps it as is.
    header("X-Gmail-Labels", header_text(&m.labels.join(",")));
    header("Status", if m.seen { "RO".into() } else { "O".into() });
    if m.starred {
        header("X-Status", "F".into());
    }
    for a in m.attachments.iter().filter(|a| a.content.is_none()) {
        header("X-StormBox-Missing-Attachment", header_text(&a.filename));
    }
    header("MIME-Version", "1.0".into());

    let text_part = format!(
        "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}\r\n",
        quoted_printable(&m.body_text)
    );
    let body = match m.body_html.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(html) => {
            let b = boundary(m, "alt");
            format!(
                "Content-Type: multipart/alternative; boundary=\"{b}\"\r\n\r\n--{b}\r\n{text_part}--{b}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}\r\n--{b}--\r\n",
                quoted_printable(html)
            )
        }
        None => text_part,
    };
    let stored: Vec<&ExportedAttachment> = m
        .attachments
        .iter()
        .filter(|a| a.content.is_some())
        .collect();
    let body = if stored.is_empty() {
        body
    } else {
        let b = boundary(m, "mixed");
        let mut out =
            format!("Content-Type: multipart/mixed; boundary=\"{b}\"\r\n\r\n--{b}\r\n{body}");
        for a in stored {
            let fname = param_filename(&a.filename);
            out.push_str(&format!(
                "--{b}\r\nContent-Type: {}; {}\r\nContent-Disposition: attachment; {fname}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
                safe_content_type(&a.content_type),
                fname.replacen("filename", "name", 1),
                base64_lines(a.content.as_deref().unwrap_or_default())
            ));
        }
        out.push_str(&format!("--{b}--\r\n"));
        out
    };
    h.push_str(&body);
    h.into_bytes()
}

/// Appends one message to an mboxrd stream (LF line ends, `>From ` quoting).
pub fn write_mbox_entry(out: &mut impl Write, m: &ExportedMessage) -> std::io::Result<()> {
    let sender = clean_header(&m.from.email).replace(' ', "");
    let sender = if sender.is_empty() {
        "MAILER-DAEMON".to_string()
    } else {
        sender
    };
    writeln!(out, "From {sender} {}", asctime(m.date_ts))?;
    let eml = to_eml(m);
    // Bytes, not text: an original (signed/encrypted) message may hold 8-bit data in any
    // charset, and may end its lines with LF only.
    let body = eml
        .strip_suffix(b"\r\n")
        .or_else(|| eml.strip_suffix(b"\n"))
        .unwrap_or(&eml);
    for line in body.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let gt = line.iter().take_while(|b| **b == b'>').count();
        if line[gt..].starts_with(b"From ") {
            out.write_all(b">")?;
        }
        out.write_all(line)?;
        out.write_all(b"\n")?;
    }
    // A blank line ends the entry, so the next `From ` line is recognised.
    out.write_all(b"\n")?;
    Ok(())
}

/// Column names of the message CSV, in the interface language.
fn csv_header(lang: &str) -> [&'static str; 12] {
    if lang == "en" {
        [
            "Date (UTC)",
            "From name",
            "From",
            "To",
            "Cc",
            "Subject",
            "Folders",
            "Read",
            "Starred",
            "Attachments",
            "Message-ID",
            "Text",
        ]
    } else {
        [
            "Data (UTC)",
            "Nadawca",
            "Adres nadawcy",
            "Do",
            "DW",
            "Temat",
            "Foldery",
            "Przeczytana",
            "Gwiazdka",
            "Załączniki",
            "Message-ID",
            "Treść",
        ]
    }
}

pub fn csv_header_line(lang: &str) -> String {
    let mut s = csv_header(lang)
        .iter()
        .map(|h| csv_cell(h))
        .collect::<Vec<_>>()
        .join(",");
    s.push_str("\r\n");
    s
}

pub fn csv_line(m: &ExportedMessage, lang: &str) -> String {
    let people = |v: &[Person]| {
        v.iter()
            .map(|p| {
                if p.name.is_empty() {
                    p.email.clone()
                } else {
                    format!("{} <{}>", p.name, p.email)
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let yes = |b: bool| {
        if lang == "en" {
            if b {
                "yes"
            } else {
                "no"
            }
        } else if b {
            "tak"
        } else {
            "nie"
        }
    };
    let cells = [
        iso_minutes(m.date_ts),
        m.from.name.clone(),
        m.from.email.clone(),
        people(&m.to),
        people(&m.cc),
        m.subject.clone(),
        m.labels.join("; "),
        yes(m.seen).into(),
        yes(m.starred).into(),
        m.attachments
            .iter()
            .map(|a| a.filename.clone())
            .collect::<Vec<_>>()
            .join("; "),
        m.rfc_message_id.clone(),
        m.body_text.clone(),
    ];
    let mut s = cells
        .iter()
        .map(|c| csv_cell(c))
        .collect::<Vec<_>>()
        .join(",");
    s.push_str("\r\n");
    s
}

/// `2026-12-21 Temat wiadomości.eml`, safe as a file name.
pub fn eml_file_name(m: &ExportedMessage) -> String {
    let subject: String = m
        .subject
        .chars()
        .filter(|c| !matches!(c, '/' | '\\'))
        .take(80)
        .collect();
    let subject = if subject.trim().is_empty() {
        "wiadomosc".to_string()
    } else {
        subject.trim().to_string()
    };
    let date = iso_minutes(m.date_ts);
    safe_filename(&format!("{} {}.eml", &date[..10], subject))
}

/// Writes every message of `ids` to one `.mbox` or `.csv` stream. Returns how many were written.
pub fn write_stream(
    store: &dyn Fn(i64) -> Result<Option<ExportedMessage>>,
    ids: &[i64],
    format: MessageFormat,
    lang: &str,
    out: &mut impl Write,
) -> Result<usize> {
    let io = |e: std::io::Error| Error::Invalid(e.to_string());
    if format == MessageFormat::Csv {
        out.write_all("\u{feff}".as_bytes()).map_err(io)?;
        out.write_all(csv_header_line(lang).as_bytes())
            .map_err(io)?;
    }
    let mut n = 0;
    for id in ids {
        let Some(m) = store(*id)? else { continue };
        match format {
            MessageFormat::Mbox => write_mbox_entry(out, &m).map_err(io)?,
            MessageFormat::Csv => out.write_all(csv_line(&m, lang).as_bytes()).map_err(io)?,
            MessageFormat::Eml => out.write_all(&to_eml(&m)).map_err(io)?,
        }
        n += 1;
    }
    out.flush().map_err(io)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{import::import_into, parse::parse_message};

    fn sample() -> ExportedMessage {
        ExportedMessage {
            rfc_message_id: "<abc@example.com>".into(),
            in_reply_to: "<root@example.com>".into(),
            references: vec!["<root@example.com>".into()],
            subject: "Zażółć gęślą jaźń — bardzo długi temat, który na pewno trzeba będzie podzielić na kilka słów".into(),
            from: Person { name: "Łukasz \"Łuki\" Śliwa".into(), email: "lukasz@example.pl".into() },
            to: vec![Person { name: "Anna, Nowak".into(), email: "anna@klient.pl".into() }, Person { name: String::new(), email: "b@x.pl".into() }],
            cc: vec![Person { name: "Cezary".into(), email: "c@x.pl".into() }],
            bcc: vec![],
            date_ts: 1_797_846_579,
            body_text: "Cześć,\nFrom the start = ważne.\n\n>From Gmail\nlinia z odstępem na końcu \n".into(),
            body_html: Some("<p>Cześć</p>".into()),
            labels: vec!["INBOX".into(), "Faktury ł".into()],
            seen: true,
            starred: true,
            attachments: vec![
                ExportedAttachment { filename: "faktura ł.pdf".into(), content_type: "application/pdf".into(), content: Some(b"%PDF-1.4 dane".to_vec()) },
                ExportedAttachment { filename: "usunięty.zip".into(), content_type: "application/zip".into(), content: None },
            ],
            raw: None,
        }
    }

    #[test]
    fn dates_are_rfc_2822_and_asctime() {
        assert_eq!(rfc2822(0), "Thu, 1 Jan 1970 00:00:00 +0000");
        assert_eq!(rfc2822(1_797_846_579), "Mon, 21 Dec 2026 09:49:39 +0000");
        assert_eq!(asctime(1_797_846_579), "Mon Dec 21 09:49:39 2026");
        assert_eq!(rfc2822(951_782_400), "Tue, 29 Feb 2000 00:00:00 +0000");
    }

    #[test]
    fn eml_parses_back_to_the_same_message() {
        let raw = to_eml(&sample());
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.lines().all(|l| l.len() <= 998));
        assert!(text.contains("X-StormBox-Missing-Attachment"));
        let p = parse_message(&raw).unwrap();
        let s = sample();
        assert_eq!(p.subject, s.subject);
        assert_eq!(p.from_name, s.from.name);
        assert_eq!(p.from_email, "lukasz@example.pl");
        assert_eq!(
            p.to.iter()
                .map(|a| (a.name.as_str(), a.email.as_str()))
                .collect::<Vec<_>>(),
            [("Anna, Nowak", "anna@klient.pl"), ("", "b@x.pl")]
        );
        assert_eq!(p.cc[0].email, "c@x.pl");
        assert_eq!(p.message_id, "<abc@example.com>");
        assert_eq!(p.in_reply_to, "<root@example.com>");
        assert_eq!(p.date_ts, s.date_ts);
        assert_eq!(
            p.body_text.replace("\r\n", "\n").trim_end(),
            s.body_text.trim_end()
        );
        assert!(p.body_html.unwrap().contains("Cześć"));
        assert_eq!(p.attachments.len(), 1);
        assert_eq!(p.attachments[0].filename, "faktura ł.pdf");
        assert_eq!(
            p.attachments[0].content.as_deref(),
            Some(&b"%PDF-1.4 dane"[..])
        );
    }

    #[test]
    fn plain_message_without_html_or_attachments_is_single_part() {
        let m = ExportedMessage {
            subject: "Hi".into(),
            from: Person {
                name: "A".into(),
                email: "a@x.pl".into(),
            },
            body_text: "x".repeat(200),
            ..Default::default()
        };
        let raw = String::from_utf8(to_eml(&m)).unwrap();
        assert!(raw.contains("Content-Type: text/plain; charset=utf-8"));
        assert!(!raw.contains("multipart"));
        assert!(raw.lines().all(|l| l.len() <= 76), "QP lines are wrapped");
        assert_eq!(
            parse_message(raw.as_bytes()).unwrap().body_text.trim_end(),
            m.body_text
        );
    }

    #[test]
    fn header_injection_is_neutralised() {
        let m = ExportedMessage {
            subject: "Hej\r\nBcc: ofiara@example.com".into(),
            from: Person {
                name: "X\r\nTo: y@z".into(),
                email: "a@x.pl".into(),
            },
            ..Default::default()
        };
        let raw = String::from_utf8(to_eml(&m)).unwrap();
        assert!(!raw.contains("\r\nBcc:"));
        assert!(!raw.contains("\r\nTo: y@z"));
    }

    #[test]
    fn mbox_round_trips_through_the_importer() {
        let store_src = |id: i64| -> Result<Option<ExportedMessage>> {
            let mut m = sample();
            m.rfc_message_id = format!("<m{id}@example.com>");
            m.date_ts += id;
            Ok(Some(m))
        };
        let mut out = Vec::new();
        let n = write_stream(&store_src, &[1, 2, 3], MessageFormat::Mbox, "pl", &mut out).unwrap();
        assert_eq!(n, 3);
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(
            text.contains("\n>>From Gmail\n") || text.contains("\n>From the start"),
            "From lines quoted"
        );
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let r = import_into(&mut store, acc, &out, "Przywrócone").unwrap();
        assert_eq!((r.found, r.added), (3, 3));
        let ids = store
            .export_ids(
                acc,
                &Scope::Label {
                    label: "Przywrócone".into(),
                },
            )
            .unwrap();
        let back = store.export_message(acc, ids[0]).unwrap().unwrap();
        assert_eq!(
            back.body_text.trim_end(),
            sample().body_text.trim_end(),
            "quoting undone on import"
        );
        assert_eq!(back.attachments.len(), 1);
    }

    #[test]
    fn signed_or_encrypted_messages_are_exported_byte_for_byte() {
        let raw = b"From: a@x.pl\nSubject: tajne\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=b\n\n--b\nFrom here on: \xff binary\n--b--\n".to_vec();
        let m = ExportedMessage {
            raw: Some(raw.clone()),
            labels: vec!["INBOX".into()],
            seen: true,
            body_text: "🔒 Wiadomość zaszyfrowana".into(),
            ..Default::default()
        };
        let eml = to_eml(&m);
        assert!(eml.starts_with(b"X-Gmail-Labels: INBOX\r\nStatus: RO\r\n"));
        assert!(
            eml.ends_with(&raw),
            "original kept, not the placeholder text"
        );
        let mut mbox = Vec::new();
        write_mbox_entry(&mut mbox, &m).unwrap();
        assert!(
            mbox.windows(18).any(|w| w == b"\n>From here on: \xff "),
            "LF-only lines quoted, 8-bit kept"
        );
        let back = crate::import::split_messages(&mbox);
        assert_eq!(back.len(), 1);
        assert!(back[0].windows(13).any(|w| w == b"From here on:"));
    }

    #[test]
    fn csv_has_header_and_guards_formulas() {
        let mut m = sample();
        m.subject = "=HYPERLINK(\"http://zly\")".into();
        let line = csv_line(&m, "pl");
        assert!(line.starts_with("2026-12-21 09:49,"));
        assert!(line.contains("\"'=HYPERLINK("));
        assert!(line.contains("tak,tak"));
        assert!(csv_header_line("en").starts_with("Date (UTC),From name"));
    }

    #[test]
    fn scopes_select_messages_of_the_account_only() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let other = store.ensure_account("o@example.com", "O").unwrap();
        let mut mbox = Vec::new();
        for (i, label) in [(1, "A"), (2, "A"), (3, "B")] {
            let mut m = sample();
            m.rfc_message_id = format!("<s{i}@x>");
            m.date_ts = 1000 * i;
            write_mbox_entry(&mut mbox, &m).unwrap();
            let one = mbox.clone();
            mbox.clear();
            import_into(&mut store, acc, &one, label).unwrap();
        }
        let a = store
            .export_ids(acc, &Scope::Label { label: "A".into() })
            .unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(store.export_ids(acc, &Scope::All).unwrap().len(), 3);
        assert_eq!(
            store
                .export_ids(
                    acc,
                    &Scope::Label {
                        label: "ATTACHMENTS".into()
                    }
                )
                .unwrap()
                .len(),
            3
        );
        assert!(store.export_ids(other, &Scope::All).unwrap().is_empty());
        assert!(store
            .export_ids(other, &Scope::Messages { ids: a.clone() })
            .unwrap()
            .is_empty());
        assert!(store.export_message(other, a[0]).unwrap().is_none());
        let m = store.export_message(acc, a[0]).unwrap().unwrap();
        assert_eq!(eml_file_name(&m), "1970-01-01 Zażółć gęślą jaźń — bardzo długi temat, który na pewno trzeba będzie podzielić n.eml");
    }
}
