//! RFC 5322 / MIME parsing of fetched messages (wraps `mail-parser`).

use crate::{Error, Result};
use mail_parser::MessageParser;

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
    let body_text = msg.body_text(0).map(|b| b.to_string()).unwrap_or_default();
    let body_html = msg.body_html(0).map(|b| b.to_string());
    let has_attachments = msg.attachments().next().is_some();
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = "Message-ID: <abc@klient.pl>\r\nIn-Reply-To: <prev@firma.pl>\r\nReferences: <root@firma.pl> <prev@firma.pl>\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\nFrom: =?UTF-8?B?WmHFvMOzxYLEhyBHxJnFm2zEhQ==?= <zaz@klient.pl>\r\nTo: Jan <jan@firma.pl>, ola@firma.pl\r\nCc: Marek <marek@klient.pl>\r\nSubject: =?UTF-8?B?WmHFvMOzxYLEhw==?=\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nDzień dobry,\r\n\r\nWycena w załączeniu.\r\n";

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
    fn garbage_is_an_error_not_a_panic() {
        assert!(parse_message(b"").is_err());
    }
}
