//! RFC 5322 / MIME parsing of fetched messages (wraps `mail-parser`).

use crate::{
    attachments::{safe_filename, MAX_ATTACHMENTS, MAX_ATTACHMENT_BYTES},
    tnef, Error, Result,
};
use mail_parser::{MessageParser, PartKind};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Address {
    pub name: String,
    pub email: String,
}

impl Address {
    pub fn domain(&self) -> String {
        self.email
            .rsplit_once('@')
            .map(|(_, d)| d.to_lowercase())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedMessage {
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from_name: String,
    pub from_email: String,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub date_ts: i64,
    pub body_text: String,
    pub body_html: Option<String>,
    pub has_attachments: bool,
    pub attachments_state: String,
    pub attachments: Vec<ParsedAttachment>,
    /// Signed or encrypted messages keep their raw form: (`pgp`/`smime`/`pgp-inline`, raw).
    pub security: Option<(String, Vec<u8>)>,
    /// Sent by a machine (auto-reply, mailing list, bulk mail): Sorting Office never answers it.
    pub automated: bool,
    /// Where the sender wants replies, when not at the From address.
    pub reply_to: Vec<Address>,
    /// 1 high, 0 normal, -1 low.
    pub priority: i64,
    /// Address that asked for a read receipt (`Disposition-Notification-To`), or empty.
    pub receipt_to: String,
    /// Header lines for filters.
    pub headers: String,
}

#[derive(Debug, Clone)]
pub struct ParsedAttachment {
    pub filename: String,
    /// Content-ID without angle brackets, for `cid:` images in the HTML body.
    pub content_id: Option<String>,
    pub content_type: String,
    pub size: usize,
    pub content: Option<Vec<u8>>,
}

impl ParsedMessage {
    /// First ~120 characters of the body on one line, for the thread list.
    pub fn snippet(&self) -> String {
        let one_line: String = self
            .body_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        one_line.chars().take(120).collect()
    }
}

fn addresses(list: Option<mail_parser::AddressList<'_>>) -> Vec<Address> {
    list.map(|l| {
        l.mailboxes()
            .filter_map(|x| {
                Some(Address {
                    name: x.name().unwrap_or_default().to_string(),
                    email: x.address()?.to_string(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

fn id_list(v: Option<mail_parser::TextList<'_>>) -> Vec<String> {
    v.map(|l| {
        l.iter()
            .map(|id| format!("<{}>", id.trim_matches(|c| c == '<' || c == '>')))
            .collect()
    })
    .unwrap_or_default()
}

pub fn parse_message(raw: &[u8]) -> Result<ParsedMessage> {
    let msg = MessageParser::default()
        .parse(raw)
        .ok_or_else(|| Error::Parse("empty or malformed message".into()))?;
    let from = addresses(msg.from()).into_iter().next().unwrap_or_default();
    let mut body_text = msg.body_text(0).map(|b| b.to_string()).unwrap_or_default();
    // Only a real text/html part: mail-parser also offers plain text converted to HTML.
    let mut body_html = msg
        .html_body()
        .find(|p| matches!(p.kind(), PartKind::Html))
        .and_then(|p| p.text())
        .map(|b| b.to_string());
    let security = crate::crypto::detect(raw, &body_text).map(|k| (k.to_string(), raw.to_vec()));
    let encrypted = security.is_some() && crate::crypto::is_encrypted(raw, &body_text);
    if encrypted && security.as_ref().is_some_and(|(k, _)| k != "pgp-inline") {
        // The parts are ciphertext; the reader decrypts the kept raw form on request.
        body_text = "🔒 Wiadomość zaszyfrowana".into();
        body_html = None;
    }
    let parts: Vec<_> = msg
        .attachments()
        .filter(|p| {
            let opaque = encrypted && security.as_ref().is_some_and(|(k, _)| k != "pgp-inline");
            let sig = security.is_some()
                && p.content_type()
                    .and_then(|ct| ct.subtype().map(|s| format!("{}/{}", ct.ctype(), s)))
                    .is_some_and(|t| crate::crypto::is_signature_type(&t));
            !opaque && !sig
        })
        .take(MAX_ATTACHMENTS + 1)
        .collect();
    let total = parts
        .iter()
        .try_fold(0usize, |n, part| n.checked_add(part.decoded_len()));
    let mut attachments_state = if parts.len() > MAX_ATTACHMENTS {
        "too_many"
    } else if total.is_none_or(|n| n > MAX_ATTACHMENT_BYTES) {
        "too_large"
    } else {
        "ready"
    }
    .to_string();
    let mut attachments: Vec<ParsedAttachment> = parts
        .into_iter()
        .take(MAX_ATTACHMENTS)
        .map(|part| {
            let content_type = part
                .content_type()
                .and_then(|ct| ct.subtype().map(|sub| format!("{}/{}", ct.ctype(), sub)))
                .unwrap_or_else(|| "application/octet-stream".into());
            let content = if attachments_state == "ready" {
                let (bytes, problems) = part.decoded_checked();
                if problems != Default::default() {
                    attachments_state = "invalid".into();
                    None
                } else {
                    Some(bytes.into_owned())
                }
            } else {
                None
            };
            ParsedAttachment {
                filename: safe_filename(part.attachment_name().unwrap_or("zalacznik")),
                content_id: part
                    .content_id()
                    .map(|c| c.trim().trim_matches(|c| c == '<' || c == '>').to_string())
                    .filter(|c| !c.is_empty()),
                content_type,
                size: part.decoded_len(),
                content,
            }
        })
        .collect();
    let packed = attachments
        .iter()
        .find(|a| tnef::is_tnef(&a.content_type, &a.filename))
        .cloned();
    if let Some(inside) = unpack_tnef(&mut attachments) {
        if body_text.trim().is_empty() {
            if inside.text.trim().is_empty() && inside.rtf {
                // Its text cannot be read here, so another program should get the chance.
                attachments.extend(packed);
            } else {
                body_text = inside.text;
                body_html = body_html.or(inside.html);
            }
        }
    }
    let has_attachments = !attachments.is_empty();
    Ok(ParsedMessage {
        message_id: msg
            .message_id()
            .map(|m| format!("<{m}>"))
            .unwrap_or_default(),
        in_reply_to: id_list(msg.in_reply_to())
            .into_iter()
            .next()
            .unwrap_or_default(),
        references: id_list(msg.references()),
        subject: msg.subject().unwrap_or_default().to_string(),
        from_name: from.name,
        from_email: from.email,
        to: addresses(msg.to()),
        cc: addresses(msg.cc()),
        date_ts: msg.date().map(|d| d.to_timestamp()).unwrap_or(0),
        body_text,
        body_html,
        has_attachments,
        attachments_state,
        attachments,
        security,
        automated: is_automated(&msg),
        reply_to: addresses(msg.reply_to()),
        priority: priority(&msg),
        receipt_to: receipt_to(&msg),
        headers: header_lines(raw),
    })
}

/// Puts the files from `winmail.dat` in its place and returns the rest of what was in it.
/// A `winmail.dat` in which there is nothing to show stays as it is.
pub(crate) fn unpack_tnef(attachments: &mut Vec<ParsedAttachment>) -> Option<tnef::Tnef> {
    let i = attachments
        .iter()
        .position(|a| tnef::is_tnef(&a.content_type, &a.filename))?;
    let mut inside = tnef::parse(attachments[i].content.as_deref()?)?;
    if inside.files.is_empty() && inside.text.trim().is_empty() {
        return None;
    }
    let files = std::mem::take(&mut inside.files)
        .into_iter()
        .map(|f| ParsedAttachment {
            filename: f.name,
            content_id: f.content_id,
            content_type: f.content_type,
            size: f.data.len(),
            content: Some(f.data),
        });
    attachments.splice(i..=i, files);
    Some(inside)
}

/// Longest text of headers kept for filters.
const MAX_HEADERS: usize = 16 * 1024;

/// Headers as `Name: value` lines for filters. Signatures and traces of the way through Google's
/// servers are left out: they are most of the bytes and nobody filters by them.
fn header_lines(raw: &[u8]) -> String {
    const LEFT_OUT: [&str; 7] = [
        "dkim-signature",
        "domainkey-signature",
        "x-google-dkim-signature",
        "x-google-smtp-source",
        "x-gm-message-state",
        "x-gm-gg",
        "x-received",
    ];
    let mut lines: Vec<String> = Vec::new();
    let mut kept = 0;
    let mut skipping = false;
    for line in raw.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let line = line.trim_end();
        if line.is_empty() || kept > MAX_HEADERS {
            break;
        }
        // A folded header goes on in lines that start with a space.
        if line.starts_with([' ', '\t']) {
            if let Some(last) = lines.last_mut().filter(|_| !skipping) {
                last.push(' ');
                last.push_str(line.trim_start());
                kept += line.len();
            }
            continue;
        }
        let name = line.split(':').next().unwrap_or("").to_ascii_lowercase();
        skipping = LEFT_OUT.contains(&name.as_str()) || name.starts_with("arc-");
        if !skipping {
            lines.push(line.to_string());
            kept += line.len();
        }
    }
    lines.join("\n")
}

/// `X-Priority: 1…5` (The Bat!, Outlook), else `Importance` or `Priority`.
fn priority(msg: &mail_parser::Message<'_>) -> i64 {
    let text = |name: &str| {
        let v = msg.headers().value(name)?;
        Some(v.as_text()?.trim().to_ascii_lowercase())
    };
    if let Some(n) = text("X-Priority").and_then(|v| v.chars().next()?.to_digit(10)) {
        return match n {
            1 | 2 => 1,
            4 | 5 => -1,
            _ => 0,
        };
    }
    match text("Importance").or_else(|| text("Priority")).as_deref() {
        Some("high" | "urgent") => 1,
        Some("low" | "non-urgent") => -1,
        _ => 0,
    }
}

fn receipt_to(msg: &mail_parser::Message<'_>) -> String {
    let Some(value) = msg.headers().value("Disposition-Notification-To") else {
        return String::new();
    };
    let found = value
        .as_address()
        .and_then(|a| a.mailboxes().next()?.address().map(str::to_string))
        .or_else(|| {
            let text = value.as_text()?;
            let inner = text.rsplit_once('<').map_or(text, |(_, a)| a);
            Some(inner.trim_end_matches('>').trim().to_string())
        })
        .unwrap_or_default();
    // A receipt goes to one plain address or nowhere.
    match found.parse::<lettre::Address>() {
        Ok(a) => a.to_string(),
        Err(_) => String::new(),
    }
}

/// RFC 3834 `Auto-Submitted`, `Precedence: bulk/list/junk`, mailing-list and auto-reply headers.
fn is_automated(msg: &mail_parser::Message<'_>) -> bool {
    let headers = msg.headers();
    let raw = |name: &str| {
        headers
            .value(name)
            .and_then(|v| v.as_text().map(|t| t.trim().to_ascii_lowercase()))
    };
    if raw("Auto-Submitted").is_some_and(|v| !v.starts_with("no")) {
        return true;
    }
    if raw("Precedence").is_some_and(|v| ["bulk", "list", "junk"].iter().any(|p| v.starts_with(p)))
    {
        return true;
    }
    [
        "List-Id",
        "List-Unsubscribe",
        "X-Autoreply",
        "X-Autorespond",
        "X-Auto-Response-Suppress",
    ]
    .iter()
    .any(|h| headers.contains(*h))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = "Message-ID: <abc@klient.pl>\r\nIn-Reply-To: <prev@firma.pl>\r\nReferences: <root@firma.pl> <prev@firma.pl>\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\nFrom: =?UTF-8?B?WmHFvMOzxYLEhyBHxJnFm2zEhQ==?= <zaz@klient.pl>\r\nTo: Jan <jan@firma.pl>, ola@firma.pl\r\nCc: Marek <marek@klient.pl>\r\nSubject: =?UTF-8?B?WmHFvMOzxYLEhw==?=\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nDzień dobry,\r\n\r\nWycena w załączeniu.\r\n";

    #[test]
    fn headers_for_filters_are_unfolded_without_signatures() {
        let raw = b"List-Id: Nowosci\r\n <news.example>\r\nDKIM-Signature: v=1;\r\n b=abc\r\nARC-Seal: x\r\nX-Spam: YES\r\n\r\nX-Body: no\r\n";
        assert_eq!(
            parse_message(raw).unwrap().headers,
            "List-Id: Nowosci <news.example>\nX-Spam: YES"
        );
    }

    #[test]
    fn parses_headers_and_encoded_words() {
        let m = parse_message(RAW.as_bytes()).unwrap();
        assert_eq!(m.message_id, "<abc@klient.pl>");
        assert_eq!(m.in_reply_to, "<prev@firma.pl>");
        assert_eq!(m.references, vec!["<root@firma.pl>", "<prev@firma.pl>"]);
        assert_eq!(m.subject, "Zażółć");
        assert_eq!(m.from_name, "Zażółć Gęślą");
        assert_eq!(m.from_email, "zaz@klient.pl");
        assert_eq!(m.to.len(), 2);
        assert_eq!(m.cc[0].domain(), "klient.pl");
        assert_eq!(m.date_ts, 1_797_681_600);
        assert!(m.body_text.contains("Wycena w załączeniu."));
        assert_eq!(m.snippet(), "Dzień dobry, Wycena w załączeniu.");
    }

    #[test]
    fn keeps_real_html_and_content_ids_of_inline_images() {
        let raw = b"From: a@example.org\r\nSubject: html\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n--a\r\nContent-Type: text/plain\r\n\r\nhello\r\n--a\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: text/html\r\n\r\n<p>hello <img src=\"cid:logo@x\"></p>\r\n--r\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Disposition: inline; filename=\"logo.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n--r--\r\n--a--\r\n";
        let m = parse_message(raw).unwrap();
        assert!(m.body_html.as_deref().unwrap().contains("cid:logo@x"));
        assert_eq!(m.body_text.trim(), "hello");
        let logo = m
            .attachments
            .iter()
            .find(|a| a.filename == "logo.png")
            .unwrap();
        assert_eq!(logo.content_id.as_deref(), Some("logo@x"));
        // Plain text only: no HTML body is made up from it.
        assert!(parse_message(RAW.as_bytes()).unwrap().body_html.is_none());
    }

    #[test]
    fn reads_reply_to_priority_and_receipt_requests() {
        let plain = parse_message(RAW.as_bytes()).unwrap();
        assert!(plain.reply_to.is_empty() && plain.receipt_to.is_empty());
        assert_eq!(plain.priority, 0);
        let with = |h: &str| parse_message(format!("{h}\r\n{RAW}").as_bytes()).unwrap();
        let m = with("Reply-To: Biuro <biuro@klient.pl>\r\nX-Priority: 1 (Highest)\r\nDisposition-Notification-To: Zaz <zaz@klient.pl>");
        assert_eq!(m.reply_to[0].email, "biuro@klient.pl");
        assert_eq!((m.priority, m.receipt_to.as_str()), (1, "zaz@klient.pl"));
        assert_eq!(with("Importance: Low").priority, -1);
        assert_eq!(with("X-Priority: 3\r\nImportance: high").priority, 0);
        assert_eq!(
            with("Disposition-Notification-To: zaz@klient.pl").receipt_to,
            "zaz@klient.pl"
        );
        assert_eq!(
            with("Disposition-Notification-To: to nie adres").receipt_to,
            ""
        );
    }

    #[test]
    fn recognises_automated_mail() {
        assert!(!parse_message(RAW.as_bytes()).unwrap().automated);
        for h in [
            "Auto-Submitted: auto-replied",
            "Precedence: bulk",
            "List-Id: <l.example.org>",
        ] {
            let raw = format!("{h}\r\n{RAW}");
            assert!(parse_message(raw.as_bytes()).unwrap().automated, "{h}");
        }
        let raw = format!("Auto-Submitted: no\r\n{RAW}");
        assert!(!parse_message(raw.as_bytes()).unwrap().automated);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(parse_message(b"").is_err());
    }

    #[test]
    fn winmail_dat_gives_way_to_what_is_in_it() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let mail = |text: &str, dat: &[u8]| {
            let raw = format!("From: a@example.org\r\nSubject: test\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\n{text}\r\n--x\r\nContent-Type: application/ms-tnef; name=winmail.dat\r\nContent-Disposition: attachment; filename=winmail.dat\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--x--\r\n", STANDARD.encode(dat));
            parse_message(raw.as_bytes()).unwrap()
        };
        let m = mail("", &crate::tnef::tests::sample());
        assert_eq!(m.body_text, "Zażółć");
        let names: Vec<_> = m.attachments.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, ["Umowa żółta.pdf"]);
        assert_eq!(
            mail("hej", &crate::tnef::tests::sample()).body_text.trim(),
            "hej"
        );
        assert_eq!(
            mail("hej", b"smieci").attachments[0].filename,
            "winmail.dat"
        );
    }

    #[test]
    fn decodes_attachments_but_keeps_message_when_limit_is_exceeded() {
        let raw = b"From: a@example.org\r\nSubject: test\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"../../evil.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAEC/w==\r\n--x--\r\n";
        let msg = parse_message(raw).unwrap();
        assert_eq!(msg.attachments_state, "ready");
        assert_eq!(msg.attachments[0].filename, "evil.txt");
        assert_eq!(
            msg.attachments[0].content.as_deref(),
            Some(&[0, 1, 2, 255][..])
        );
        let mut large = b"From: a@example.org\r\nSubject: oversized\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"large.bin\"\r\n\r\n".to_vec();
        large.extend(vec![b'x'; MAX_ATTACHMENT_BYTES + 1]);
        large.extend_from_slice(b"\r\n--x--\r\n");
        let msg = parse_message(&large).unwrap();
        assert_eq!(msg.subject, "oversized");
        assert_eq!(msg.attachments_state, "too_large");
        assert!(msg.attachments[0].content.is_none());
        let last_byte = large.len() - b"\r\n--x--\r\n".len() - 1;
        large.remove(last_byte);
        let exact = parse_message(&large).unwrap();
        assert_eq!(exact.attachments_state, "ready");
        assert_eq!(
            exact.attachments[0].content.as_ref().unwrap().len(),
            MAX_ATTACHMENT_BYTES
        );
    }
}
