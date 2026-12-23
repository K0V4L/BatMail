//! Building outgoing MIME and submitting it to Gmail's SMTP service.

use crate::{
    attachments::{safe_filename, MAX_ATTACHMENTS, MAX_ATTACHMENT_BYTES},
    Error, Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use lettre::{
    address::Envelope,
    message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart},
    transport::smtp::{
        authentication::{Credentials, Mechanism},
        SmtpTransport,
    },
    Message, Transport,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Debug, Default, Deserialize)]
pub struct Draft {
    pub from_name: String,
    pub from_email: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    /// Hidden recipients: on the envelope only, never in the message headers. With Bcc alone
    /// (writing to a hidden group), the sender's own address goes to `To`.
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body_text: String,
    pub body_html: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<OutgoingAttachment>,
    /// Sign and/or encrypt with OpenPGP or S/MIME.
    #[serde(default)]
    pub security: Option<crate::crypto::SecurityRequest>,
    /// Reply-To (a Sorting Office redirect points replies at the original sender).
    #[serde(default)]
    pub reply_to: Option<String>,
    /// RFC 3834 `Auto-Submitted` value, e.g. `auto-replied` for Sorting Office auto-replies.
    #[serde(default)]
    pub auto_submitted: Option<String>,
    /// 1 high, 0 normal, -1 low.
    #[serde(default)]
    pub priority: i64,
    /// Asks the recipient's program for a read receipt.
    #[serde(default)]
    pub request_receipt: bool,
    /// Unix time to send it at; none or a time gone by: now.
    #[serde(default)]
    pub send_at: Option<i64>,
    /// The draft it was written as, kept until a message sent later is gone.
    #[serde(default)]
    pub draft_id: Option<i64>,
}

/// When a message goes out by itself, and the draft kept until then.
#[derive(Debug, Clone, Copy)]
pub struct Later {
    pub send_at: i64,
    pub draft_id: Option<i64>,
}

impl Draft {
    pub fn later(&self) -> Option<Later> {
        let send_at = self.send_at.filter(|t| *t > unix_now())?;
        Some(Later {
            send_at,
            draft_id: self.draft_id,
        })
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A header with one plain text value.
macro_rules! text_header {
    ($type:ident, $name:literal) => {
        #[derive(Clone)]
        struct $type(String);
        impl lettre::message::header::Header for $type {
            fn name() -> lettre::message::header::HeaderName {
                lettre::message::header::HeaderName::new_from_ascii_str($name)
            }
            fn parse(
                s: &str,
            ) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
                Ok(Self(s.to_string()))
            }
            fn display(&self) -> lettre::message::header::HeaderValue {
                lettre::message::header::HeaderValue::new(Self::name(), self.0.clone())
            }
        }
    };
}
text_header!(XPriority, "X-Priority");
text_header!(Importance, "Importance");
text_header!(ReceiptTo, "Disposition-Notification-To");

/// `Auto-Submitted` header (RFC 3834), so other robots do not answer our automatic mail.
#[derive(Clone)]
struct AutoSubmitted(String);

impl lettre::message::header::Header for AutoSubmitted {
    fn name() -> lettre::message::header::HeaderName {
        lettre::message::header::HeaderName::new_from_ascii_str("Auto-Submitted")
    }
    fn parse(s: &str) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(s.to_string()))
    }
    fn display(&self) -> lettre::message::header::HeaderValue {
        lettre::message::header::HeaderValue::new(Self::name(), self.0.clone())
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub content_base64: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Delivery {
    pub from: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub subject: String,
    pub mime_base64: String,
    /// Bcc addresses: not in the sent bytes, but kept for the sender's own copy in Sent.
    #[serde(default)]
    pub bcc: Vec<String>,
}

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::Invalid(message.to_string())
}

fn header_safe(s: &str) -> bool {
    !s.contains(['\r', '\n', '\0'])
}

pub fn prepare(draft: Draft) -> Result<Delivery> {
    prepare_with(draft, None)
}

/// Builds the message; when the draft asks for signing or encryption, `keys` provides the
/// key store and the passphrases entered for this send.
pub fn prepare_with(
    draft: Draft,
    keys: Option<(&crate::crypto::Keyring, &crate::crypto::Passphrases)>,
) -> Result<Delivery> {
    let later = draft.later();
    if ![&draft.from_name, &draft.from_email, &draft.subject]
        .iter()
        .all(|v| header_safe(v))
        || draft
            .to
            .iter()
            .chain(&draft.cc)
            .chain(&draft.bcc)
            .any(|v| !header_safe(v))
        || draft.in_reply_to.iter().any(|v| !header_safe(v))
        || draft.references.iter().any(|v| !header_safe(v))
        || draft.reply_to.iter().any(|v| !header_safe(v))
        || draft
            .auto_submitted
            .iter()
            .any(|v| !header_safe(v) || !v.is_ascii())
    {
        return Err(invalid("nagłówek zawiera niedozwolone znaki"));
    }
    if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
        return Err(invalid("podaj odbiorcę"));
    }
    let from: lettre::Address = draft.from_email.parse().map_err(invalid)?;
    let sender = Mailbox::new(Some(draft.from_name), from.clone());
    let mut builder = Message::builder()
        .from(sender.clone())
        .subject(&draft.subject)
        .message_id(None);
    // Encryption must cover everyone who gets the message: To, Cc and Bcc.
    let everyone: Vec<String> = draft
        .to
        .iter()
        .chain(&draft.cc)
        .chain(&draft.bcc)
        .cloned()
        .collect();
    // Envelope recipients: everyone, each address once.
    let mut to: Vec<String> = Vec::new();
    let mut add = |mailbox: &Mailbox| {
        let email = mailbox.email.to_string();
        if !to.iter().any(|e| e.eq_ignore_ascii_case(&email)) {
            to.push(email);
        }
    };
    for recipient in &draft.to {
        let mailbox: Mailbox = recipient.parse().map_err(invalid)?;
        add(&mailbox);
        builder = builder.to(mailbox);
    }
    for recipient in &draft.cc {
        let mailbox: Mailbox = recipient.parse().map_err(invalid)?;
        add(&mailbox);
        builder = builder.cc(mailbox);
    }
    if draft.to.is_empty() && draft.cc.is_empty() {
        builder = builder.to(sender);
    }
    let mut bcc = Vec::new();
    for recipient in &draft.bcc {
        let mailbox: Mailbox = recipient.parse().map_err(invalid)?;
        let email = mailbox.email.to_string();
        // Someone in To or Cc as well is not listed again as a hidden recipient.
        if !draft.to.iter().chain(&draft.cc).any(|r| {
            r.parse::<Mailbox>()
                .is_ok_and(|m| m.email.to_string().eq_ignore_ascii_case(&email))
        }) && !bcc.iter().any(|b: &String| b.eq_ignore_ascii_case(&email))
        {
            bcc.push(email);
        }
        add(&mailbox);
        // lettre removes the Bcc header when formatting; the address stays on the envelope.
        builder = builder.bcc(mailbox);
    }
    if let Some(reply_to) = draft.reply_to.filter(|s| !s.trim().is_empty()) {
        builder = builder.reply_to(reply_to.parse().map_err(invalid)?);
    }
    if let Some(value) = draft.auto_submitted.filter(|s| !s.is_empty()) {
        builder = builder.header(AutoSubmitted(value));
    }
    // The recipient sees when it was sent, not when it was written.
    if let Some(later) = later {
        builder =
            builder.date(std::time::UNIX_EPOCH + Duration::from_secs(later.send_at.max(0) as u64));
    }
    if draft.priority != 0 {
        let (number, word) = if draft.priority > 0 {
            ("1 (Highest)", "high")
        } else {
            ("5 (Lowest)", "low")
        };
        builder = builder
            .header(XPriority(number.into()))
            .header(Importance(word.into()));
    }
    if draft.request_receipt {
        builder = builder.header(ReceiptTo(format!("<{from}>")));
    }
    if let Some(id) = draft.in_reply_to.filter(|s| !s.is_empty()) {
        let mut refs: Vec<_> = draft.references.into_iter().filter(|r| r != &id).collect();
        refs.push(id.clone());
        builder = builder.in_reply_to(id).references(refs.join(" "));
    }
    if draft.attachments.len() > MAX_ATTACHMENTS {
        return Err(invalid("zbyt wiele załączników"));
    }
    let (body_html, pictures) = inline_pictures(&draft.body_html, from.domain())?;
    let mut total: usize = pictures.iter().map(|p| p.bytes.len()).sum();
    if total > MAX_ATTACHMENT_BYTES {
        return Err(invalid("obrazki w treści przekraczają łącznie 15 MiB"));
    }
    let alternative = MultiPart::alternative().singlepart(SinglePart::plain(draft.body_text));
    let html = SinglePart::html(body_html);
    let alternative = if pictures.is_empty() {
        alternative.singlepart(html)
    } else {
        let mut related = MultiPart::related().singlepart(html);
        for p in pictures {
            let content_type = ContentType::parse(&p.mime).map_err(invalid)?;
            related = related
                .singlepart(Attachment::new_inline(p.content_id).body(p.bytes, content_type));
        }
        alternative.multipart(related)
    };
    let security = draft.security.filter(|s| s.active());
    let body = if draft.attachments.is_empty() {
        alternative
    } else {
        let mut mixed = MultiPart::mixed().multipart(alternative);
        for attachment in draft.attachments {
            if attachment.content_base64.len() > MAX_ATTACHMENT_BYTES.div_ceil(3) * 4 {
                return Err(invalid("załączniki przekraczają łącznie 15 MiB"));
            }
            let bytes = STANDARD
                .decode(&attachment.content_base64)
                .map_err(invalid)?;
            total = total
                .checked_add(bytes.len())
                .ok_or_else(|| invalid("załączniki są zbyt duże"))?;
            if total > MAX_ATTACHMENT_BYTES {
                return Err(invalid("załączniki przekraczają łącznie 15 MiB"));
            }
            let content_type = ContentType::parse(&attachment.content_type).map_err(invalid)?;
            mixed = mixed.singlepart(
                Attachment::new(safe_filename(&attachment.filename)).body(bytes, content_type),
            );
        }
        mixed
    };
    let formatted = match security {
        None => builder.multipart(body).map_err(invalid)?.formatted(),
        Some(request) => {
            let (keyring, passphrases) =
                keys.ok_or_else(|| invalid("szyfrowanie nie jest dostępne w tym trybie"))?;
            let entity = crate::crypto::protect(
                &body.formatted(),
                &request,
                from.as_ref(),
                &everyone,
                keyring,
                passphrases,
            )?;
            let headers = builder
                .header(ContentType::TEXT_PLAIN)
                .body(String::new())
                .map_err(invalid)?
                .formatted();
            crate::crypto::mime::wrap_message(&headers, &entity)
        }
    };
    Ok(Delivery {
        from: from.to_string(),
        to,
        subject: draft.subject,
        mime_base64: STANDARD.encode(formatted),
        bcc,
    })
}

struct Picture {
    content_id: String,
    mime: String,
    bytes: Vec<u8>,
}

/// Pictures put into the text by the HTML editor are `data:` URLs, which most mail programs do
/// not show. Each goes out as a part of its own that the text points to with `cid:`.
fn inline_pictures(html: &str, domain: &str) -> Result<(String, Vec<Picture>)> {
    const START: &str = "src=\"data:image/";
    let mut out = String::with_capacity(html.len().min(1 << 20));
    let mut pictures: Vec<Picture> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(START) {
        let url_at = at + "src=\"".len();
        let Some(len) = rest[url_at..].find('"') else {
            break;
        };
        let url = &rest[url_at + "data:".len()..url_at + len];
        out.push_str(&rest[..url_at]);
        rest = &rest[url_at + len..];
        let Some((mime, data)) = url.split_once(";base64,") else {
            // Not written by the editor: left as it was.
            out.push_str("data:");
            out.push_str(url);
            continue;
        };
        let bytes = STANDARD.decode(data.trim()).map_err(invalid)?;
        let content_id = match pictures.iter().find(|p| p.mime == mime && p.bytes == bytes) {
            Some(same) => same.content_id.clone(),
            None => {
                let digest: String = Sha256::digest(&bytes)[..12]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let content_id = format!("{}.{digest}@{domain}", pictures.len() + 1);
                pictures.push(Picture {
                    content_id: content_id.clone(),
                    mime: mime.to_string(),
                    bytes,
                });
                content_id
            }
        };
        out.push_str("cid:");
        out.push_str(&content_id);
    }
    out.push_str(rest);
    Ok((out, pictures))
}

/// A read receipt the user agreed to send.
pub struct Receipt<'a> {
    pub from_name: &'a str,
    pub from_email: &'a str,
    /// Address from `Disposition-Notification-To`.
    pub to: &'a str,
    pub subject: &'a str,
    /// The sentence people read.
    pub text: &'a str,
    /// Message-ID of the message that was read.
    pub message_id: &'a str,
}

/// Builds the receipt (RFC 8098, `multipart/report`).
pub fn prepare_receipt(r: &Receipt) -> Result<Delivery> {
    if ![r.from_name, r.subject, r.message_id]
        .iter()
        .all(|v| header_safe(v))
    {
        return Err(invalid("nagłówek zawiera niedozwolone znaki"));
    }
    let from: lettre::Address = r.from_email.parse().map_err(invalid)?;
    let to: lettre::Address = r.to.parse().map_err(invalid)?;
    let mut builder = Message::builder()
        .from(Mailbox::new(Some(r.from_name.to_string()), from.clone()))
        .to(Mailbox::new(None, to.clone()))
        .subject(r.subject)
        .message_id(None)
        // Nobody's program should answer a receipt.
        .header(AutoSubmitted("auto-replied".into()));
    let mut fields = format!("Reporting-UA: StormBOX\r\nFinal-Recipient: rfc822;{from}\r\n");
    if !r.message_id.is_empty() {
        builder = builder
            .in_reply_to(r.message_id.to_string())
            .references(r.message_id.to_string());
        fields.push_str(&format!("Original-Message-ID: {}\r\n", r.message_id));
    }
    fields.push_str("Disposition: manual-action/MDN-sent-manually; displayed\r\n");
    let headers = builder
        .header(ContentType::TEXT_PLAIN)
        .body(String::new())
        .map_err(invalid)?
        .formatted();
    // Base64 lines keep the text intact on every server; the boundary cannot occur in them.
    let text = STANDARD
        .encode(r.text)
        .as_bytes()
        .chunks(76)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("\r\n");
    let entity = format!(
        "Content-Type: multipart/report; report-type=disposition-notification;\r\n boundary=\"=_batmail_receipt\"\r\n\r\n\
         --=_batmail_receipt\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{text}\r\n\
         --=_batmail_receipt\r\nContent-Type: message/disposition-notification\r\n\r\n{fields}\r\n\
         --=_batmail_receipt--\r\n"
    );
    Ok(Delivery {
        from: from.to_string(),
        to: vec![to.to_string()],
        subject: r.subject.to_string(),
        mime_base64: STANDARD.encode(crate::crypto::mime::wrap_message(
            &headers,
            entity.as_bytes(),
        )),
        bcc: Vec::new(),
    })
}

/// A lost connection can happen after acceptance; callers must not automatically retry it.
pub enum SendFailure {
    Rejected(String),
    Uncertain(String),
}

pub fn send_with(
    transport: &SmtpTransport,
    delivery: &Delivery,
) -> std::result::Result<(), SendFailure> {
    let from = delivery
        .from
        .parse()
        .map_err(|e| SendFailure::Rejected(format!("{e}")))?;
    let to = delivery
        .to
        .iter()
        .map(|s| s.parse())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| SendFailure::Rejected(format!("{e}")))?;
    let envelope =
        Envelope::new(Some(from), to).map_err(|e| SendFailure::Rejected(e.to_string()))?;
    let raw = STANDARD
        .decode(&delivery.mime_base64)
        .map_err(|e| SendFailure::Rejected(e.to_string()))?;
    transport
        .send_raw(&envelope, &raw)
        .map(|_| ())
        .map_err(|e| {
            if e.is_transient() || e.is_permanent() {
                SendFailure::Rejected(e.to_string())
            } else {
                SendFailure::Uncertain(e.to_string())
            }
        })
}

/// Opens a session and authenticates, without sending anything ("Test connection").
pub fn test_transport(transport: &SmtpTransport) -> Result<()> {
    match transport.test_connection() {
        Ok(true) => Ok(()),
        Ok(false) => Err(invalid("serwer SMTP nie odpowiada")),
        Err(e) => Err(invalid(e)),
    }
}

/// The raw message of a prepared delivery, as it was sent.
pub fn raw_message(delivery: &Delivery) -> Result<Vec<u8>> {
    STANDARD.decode(&delivery.mime_base64).map_err(invalid)
}

/// The sender's own copy for the Sent folder: the sent message plus a `Bcc` header, so the
/// sender still sees who got a hidden copy (recipients never see it).
pub fn sent_copy(delivery: &Delivery) -> Result<Vec<u8>> {
    let raw = raw_message(delivery)?;
    if delivery.bcc.is_empty() {
        return Ok(raw);
    }
    let mut out = format!("Bcc: {}\r\n", delivery.bcc.join(",\r\n ")).into_bytes();
    out.extend_from_slice(&raw);
    Ok(out)
}

pub fn gmail_transport(email: &str, access_token: &str) -> Result<SmtpTransport> {
    Ok(SmtpTransport::relay("smtp.gmail.com")
        .map_err(invalid)?
        .credentials(Credentials::new(email.into(), access_token.into()))
        .authentication(vec![Mechanism::Xoauth2])
        .timeout(Some(Duration::from_secs(30)))
        .build())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpSecurity {
    ImplicitTls,
    StartTls,
}

impl From<crate::imap::Security> for SmtpSecurity {
    fn from(s: crate::imap::Security) -> Self {
        match s {
            crate::imap::Security::Tls => SmtpSecurity::ImplicitTls,
            crate::imap::Security::Starttls => SmtpSecurity::StartTls,
        }
    }
}

/// Password authentication is only configured on transports requiring verified TLS.
pub fn password_transport(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    security: SmtpSecurity,
) -> Result<SmtpTransport> {
    if host.is_empty() || port == 0 || user.is_empty() || password.is_empty() {
        return Err(invalid("niepełna konfiguracja SMTP"));
    }
    let builder = match security {
        SmtpSecurity::ImplicitTls => SmtpTransport::relay(host),
        SmtpSecurity::StartTls => SmtpTransport::starttls_relay(host),
    }
    .map_err(invalid)?;
    Ok(builder
        .port(port)
        .credentials(Credentials::new(user.into(), password.into()))
        .authentication(vec![Mechanism::Plain, Mechanism::Login])
        .timeout(Some(Duration::from_secs(30)))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    fn draft() -> Draft {
        Draft {
            from_name: "Żaneta".into(),
            from_email: "sender@example.com".into(),
            to: vec!["Recipient <recipient@example.org>".into()],
            subject: "Zażółć".into(),
            body_text: "Cześć\nŚwiecie".into(),
            body_html: "<p>Cześć</p>".into(),
            in_reply_to: Some("<parent@example.org>".into()),
            references: vec!["<old@example.org>".into(), "<parent@example.org>".into()],
            attachments: vec![],
            security: None,
            ..Default::default()
        }
    }

    #[test]
    fn pictures_in_the_text_become_related_parts() {
        let mut d = draft();
        d.body_html = "<p>A <img src=\"data:image/png;base64,iVBORw0K\"> B \
            <img src=\"data:image/png;base64,iVBORw0K\"> <img src=\"data:image/gif;base64,R0lGODlh\"></p>"
            .into();
        let raw = raw_message(&prepare(d).unwrap()).unwrap();
        let m = crate::parse::parse_message(&raw).unwrap();
        let html = m.body_html.unwrap();
        assert!(!html.contains("data:"), "{html}");
        assert_eq!(html.matches("cid:1.").count(), 2);
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("multipart/related"));
        assert_eq!(text.matches("Content-ID: <").count(), 2);
        let mut broken = draft();
        broken.body_html = "<img src=\"data:image/png;base64,***\">".into();
        assert!(prepare(broken).is_err());
    }

    #[test]
    fn a_message_sent_later_has_the_later_date() {
        let mut d = draft();
        d.send_at = Some(4_000_000_000);
        let raw = raw_message(&prepare(d).unwrap()).unwrap();
        assert_eq!(
            crate::parse::parse_message(&raw).unwrap().date_ts,
            4_000_000_000
        );
        let mut past = draft();
        past.send_at = Some(5);
        assert!(past.later().is_none());
    }

    #[test]
    fn priority_and_receipts_survive_the_trip() {
        let read = |d: &Delivery| crate::parse::parse_message(&raw_message(d).unwrap()).unwrap();
        let plain = read(&prepare(draft()).unwrap());
        assert_eq!((plain.priority, plain.receipt_to.as_str()), (0, ""));
        let mut d = draft();
        d.priority = 1;
        d.request_receipt = true;
        let from = d.from_email.clone();
        let sent = read(&prepare(d).unwrap());
        assert_eq!((sent.priority, sent.receipt_to), (1, from));

        let mut r = Receipt {
            from_name: "Jan Żak",
            from_email: "jan@firma.pl",
            to: "zaz@klient.pl",
            subject: "Przeczytano: Zażółć",
            text: "Wiadomość została wyświetlona.",
            message_id: "<abc@klient.pl>",
        };
        let delivery = prepare_receipt(&r).unwrap();
        assert_eq!(delivery.to, ["zaz@klient.pl"]);
        let raw = String::from_utf8(raw_message(&delivery).unwrap()).unwrap();
        assert!(raw.contains("multipart/report; report-type=disposition-notification"));
        assert!(raw.contains("Original-Message-ID: <abc@klient.pl>\r\n"));
        assert_eq!(raw.matches("Content-Type: multipart").count(), 1);
        let back = read(&delivery);
        assert!(back.automated, "a receipt is never answered automatically");
        assert_eq!(back.body_text.trim(), r.text);
        assert_eq!(back.in_reply_to, "<abc@klient.pl>");
        assert_eq!(back.subject, r.subject);
        r.message_id = "<x>\r\nBcc: evil@example.org";
        assert!(prepare_receipt(&r).is_err());
    }

    #[test]
    fn bcc_recipients_are_on_the_envelope_only() {
        let mut d = draft();
        d.cc = vec!["Cc Person <cc@example.org>".into()];
        d.bcc = vec![
            "hidden1@example.org".into(),
            "RECIPIENT@example.org".into(),
            "hidden2@example.org".into(),
        ];
        let delivery = prepare(d).unwrap();
        assert_eq!(
            delivery.to,
            [
                "recipient@example.org",
                "cc@example.org",
                "hidden1@example.org",
                "hidden2@example.org"
            ]
        );
        let raw = String::from_utf8(STANDARD.decode(&delivery.mime_base64).unwrap()).unwrap();
        assert!(
            raw.contains("Cc: \"Cc Person\" <cc@example.org>")
                || raw.contains("Cc: Cc Person <cc@example.org>")
        );
        assert!(!raw.contains("hidden1"), "Bcc never in the headers");
        assert!(!raw.to_ascii_lowercase().contains("\r\nbcc:"));
        let copy = String::from_utf8(sent_copy(&delivery).unwrap()).unwrap();
        assert!(
            copy.starts_with("Bcc: hidden1@example.org,\r\n hidden2@example.org\r\n"),
            "{copy}"
        );
        assert!(mail_parser::MessageParser::default()
            .parse(copy.as_bytes())
            .unwrap()
            .bcc()
            .is_some());

        // Writing to a hidden group: only Bcc, so To is the sender.
        let mut group = draft();
        group.to.clear();
        group.bcc = vec!["a@example.org".into(), "b@example.org".into()];
        let delivery = prepare(group).unwrap();
        assert_eq!(delivery.to, ["a@example.org", "b@example.org"]);
        let raw = String::from_utf8(STANDARD.decode(&delivery.mime_base64).unwrap()).unwrap();
        assert!(
            raw.contains("To: =?utf-8?b?xbthbmV0YQ==?= <sender@example.com>")
                || raw.contains("<sender@example.com>\r\n"),
            "{raw}"
        );
        assert!(!raw.contains("a@example.org"));
        let mut bad = draft();
        bad.bcc = vec!["x@y.pl\r\nSubject: evil".into()];
        assert!(prepare(bad).is_err());
    }

    #[test]
    fn prepares_complete_unicode_message_and_rejects_header_injection() {
        let delivery = prepare(draft()).unwrap();
        let bytes = STANDARD.decode(&delivery.mime_base64).unwrap();
        let message = mail_parser::MessageParser::default().parse(&bytes).unwrap();
        assert_eq!(message.subject(), Some("Zażółć"));
        assert_eq!(message.body_text(0).unwrap().trim(), "Cześć\r\nŚwiecie");
        assert!(message.body_html(0).unwrap().contains("Cześć"));
        assert!(String::from_utf8_lossy(&bytes)
            .contains("References: <old@example.org> <parent@example.org>"));
        assert_eq!(delivery.to, ["recipient@example.org"]);
        let mut bad = draft();
        bad.subject = "x\r\nBcc: evil@example.com".into();
        assert!(prepare(bad).is_err());
        let mut empty = draft();
        empty.to.clear();
        assert!(prepare(empty).is_err());
    }

    #[test]
    fn sends_attachments_as_mime_and_enforces_the_total_limit() {
        let mut input = draft();
        input.attachments.push(OutgoingAttachment {
            filename: "../../danger.bin".into(),
            content_type: "application/octet-stream".into(),
            content_base64: STANDARD.encode([0, 1, 2, 255]),
        });
        let delivery = prepare(input).unwrap();
        let bytes = STANDARD.decode(delivery.mime_base64).unwrap();
        let parsed = mail_parser::MessageParser::default().parse(&bytes).unwrap();
        let part = parsed.attachments().next().unwrap();
        assert_eq!(part.attachment_name(), Some("danger.bin"));
        assert_eq!(part.decoded().as_ref(), &[0, 1, 2, 255]);
        let mut too_big = draft();
        too_big.attachments.push(OutgoingAttachment {
            filename: "large".into(),
            content_type: "application/octet-stream".into(),
            content_base64: STANDARD.encode(vec![0; MAX_ATTACHMENT_BYTES + 1]),
        });
        assert!(prepare(too_big).is_err());
        let half = MAX_ATTACHMENT_BYTES / 2;
        let mut exact = draft();
        exact.attachments = vec![
            OutgoingAttachment {
                filename: "a".into(),
                content_type: "application/octet-stream".into(),
                content_base64: STANDARD.encode(vec![0; half]),
            },
            OutgoingAttachment {
                filename: "b".into(),
                content_type: "application/octet-stream".into(),
                content_base64: STANDARD.encode(vec![0; half]),
            },
        ];
        assert!(prepare(exact).is_ok());
        let mut over_total = draft();
        over_total.attachments = vec![
            OutgoingAttachment {
                filename: "a".into(),
                content_type: "application/octet-stream".into(),
                content_base64: STANDARD.encode(vec![0; half]),
            },
            OutgoingAttachment {
                filename: "b".into(),
                content_type: "application/octet-stream".into(),
                content_base64: STANDARD.encode(vec![0; half + 1]),
            },
        ];
        assert!(prepare(over_total).is_err());
    }

    fn server(
        mode: &'static str,
        password_auth: bool,
    ) -> (SmtpTransport, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            stream.write_all(b"220 localhost SMTP\r\n").unwrap();
            let mut received = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                received.push_str(&line);
                let response = if line.starts_with("EHLO ") {
                    if password_auth {
                        "250-localhost\r\n250-AUTH PLAIN\r\n250 8BITMIME\r\n"
                    } else {
                        "250-localhost\r\n250-AUTH XOAUTH2\r\n250 8BITMIME\r\n"
                    }
                } else if line.starts_with("AUTH XOAUTH2 ") {
                    let encoded = line.trim().strip_prefix("AUTH XOAUTH2 ").unwrap();
                    let decoded = STANDARD.decode(encoded).unwrap();
                    assert_eq!(
                        decoded,
                        b"user=sender@example.com\x01auth=Bearer fake-access-token\x01\x01"
                    );
                    "235 authenticated\r\n"
                } else if line.starts_with("AUTH PLAIN ") {
                    let encoded = line.trim().strip_prefix("AUTH PLAIN ").unwrap();
                    assert_eq!(
                        STANDARD.decode(encoded).unwrap(),
                        b"\0sender@example.com\0fake-access-token"
                    );
                    "235 authenticated\r\n"
                } else if line.starts_with("MAIL FROM:") {
                    "250 OK\r\n"
                } else if line.starts_with("RCPT TO:") {
                    if mode == "reject" {
                        "550 rejected\r\n"
                    } else {
                        "250 OK\r\n"
                    }
                } else if line == "DATA\r\n" {
                    stream.write_all(b"354 go ahead\r\n").unwrap();
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == ".\r\n" {
                            break;
                        }
                        received.push_str(&line);
                    }
                    if mode == "lost" {
                        break;
                    }
                    "250 queued\r\n"
                } else {
                    break;
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
            received
        });
        (
            SmtpTransport::builder_dangerous("127.0.0.1")
                .port(port)
                .credentials(Credentials::new(
                    "sender@example.com".into(),
                    "fake-access-token".into(),
                ))
                .authentication(vec![if password_auth {
                    Mechanism::Plain
                } else {
                    Mechanism::Xoauth2
                }])
                .timeout(Some(Duration::from_secs(5)))
                .build(),
            handle,
        )
    }

    #[test]
    fn sends_over_smtp_and_distinguishes_rejection_from_lost_confirmation() {
        let delivery = prepare(draft()).unwrap();
        for mode in ["success", "reject", "lost"] {
            let (transport, handle) = server(mode, false);
            let result = send_with(&transport, &delivery);
            let transcript = handle.join().unwrap();
            assert!(transcript.contains("MAIL FROM:<sender@example.com>"));
            match mode {
                "success" => {
                    assert!(result.is_ok());
                    assert!(transcript.contains("RCPT TO:<recipient@example.org>"));
                    assert!(transcript.contains("Content-Type: multipart/alternative"));
                }
                "reject" => assert!(matches!(result, Err(SendFailure::Rejected(_)))),
                _ => assert!(matches!(result, Err(SendFailure::Uncertain(_)))),
            }
        }
    }

    #[test]
    fn password_smtp_emulator_submits_a_message() {
        let delivery = prepare(draft()).unwrap();
        let (transport, handle) = server("success", true);
        assert!(send_with(&transport, &delivery).is_ok());
        assert!(handle
            .join()
            .unwrap()
            .contains("MAIL FROM:<sender@example.com>"));
        assert!(
            password_transport("", 465, "user", "password", SmtpSecurity::ImplicitTls).is_err()
        );
        assert!(
            password_transport("example.org", 0, "user", "password", SmtpSecurity::StartTls)
                .is_err()
        );
    }
}
