//! Minimal IMAP client with Gmail extensions (X-GM-MSGID, X-GM-THRID, X-GM-LABELS), and a plain
//! mode for any other IMAP server (login and password, one local folder per server folder).
//!
//! Generic over any `Read + Write` stream: production wraps a TLS socket, tests use a scripted
//! in-memory stream. Implements `MailServer`, so `sync_folder` works unchanged.

use crate::{
    store::GmailMeta,
    sync::{FetchedMessage, FolderStatus, MailServer},
    Error, Result,
};
use base64::Engine;
use std::collections::HashMap;
use std::io::{Read, Write};

fn err(msg: impl Into<String>) -> Error {
    Error::Server(msg.into())
}

/// SASL XOAUTH2 initial response, base64-encoded as IMAP expects.
pub fn xoauth2_initial_response(user: &str, access_token: &str) -> String {
    let raw = format!("user={user}\x01auth=Bearer {access_token}\x01\x01");
    base64::engine::general_purpose::STANDARD.encode(raw)
}

// ---------- modified UTF-7 (RFC 3501 §5.1.3) for folder and label names ----------

pub fn utf7_encode(s: &str) -> String {
    let mut out = String::new();
    let mut pending: Vec<u16> = Vec::new();
    let flush = |out: &mut String, pending: &mut Vec<u16>| {
        if pending.is_empty() {
            return;
        }
        let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes);
        out.push('&');
        out.push_str(&b64.replace('/', ","));
        out.push('-');
        pending.clear();
    };
    for c in s.chars() {
        if ('\x20'..='\x7e').contains(&c) {
            flush(&mut out, &mut pending);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    flush(&mut out, &mut pending);
    out
}

pub fn utf7_decode(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('-') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let chunk = &after[..j];
        if chunk.is_empty() {
            out.push('&');
        } else {
            let b64 = chunk.replace(',', "/");
            let decoded =
                base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.trim_end_matches('='));
            match decoded {
                Ok(bytes) => {
                    let units: Vec<u16> = bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|p| u16::from_be_bytes(*p))
                        .collect();
                    out.push_str(&String::from_utf16_lossy(&units));
                }
                Err(_) => out.push_str(&rest[i..i + 2 + j]),
            }
        }
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out
}

fn quote(s: &str) -> String {
    format!(
        "\"{}\"",
        utf7_encode(s).replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// A quoted string for LOGIN: user names and passwords are sent as they are (no UTF-7).
fn quote_raw(s: &str) -> Result<String> {
    if s.contains(['\r', '\n', '\0']) {
        return Err(err("login or password contains a line break"));
    }
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

// ---------- response values ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Atom(String),
    Str(Vec<u8>),
    List(Vec<Value>),
}

impl Value {
    fn text(&self) -> Option<String> {
        match self {
            Value::Atom(a) => Some(a.clone()),
            Value::Str(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i] == b' ' {
            self.i += 1;
        }
    }

    fn value(&mut self) -> Result<Value> {
        self.ws();
        match self.b.get(self.i).copied() {
            None => Err(err("unexpected end of response")),
            Some(b'(') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b')') => {
                            self.i += 1;
                            return Ok(Value::List(items));
                        }
                        None => return Err(err("unterminated list")),
                        _ => items.push(self.value()?),
                    }
                }
            }
            Some(b'"') => {
                self.i += 1;
                let mut s = Vec::new();
                while let Some(&c) = self.b.get(self.i) {
                    self.i += 1;
                    match c {
                        b'\\' => {
                            if let Some(&n) = self.b.get(self.i) {
                                s.push(n);
                                self.i += 1;
                            }
                        }
                        b'"' => return Ok(Value::Str(s)),
                        _ => s.push(c),
                    }
                }
                Err(err("unterminated string"))
            }
            Some(b'{') => {
                let end = self.b[self.i..]
                    .iter()
                    .position(|&c| c == b'}')
                    .ok_or_else(|| err("bad literal"))?
                    + self.i;
                let n: usize = std::str::from_utf8(&self.b[self.i + 1..end])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| err("bad literal size"))?;
                let start = end + 3; // skip "}\r\n"
                let data = self
                    .b
                    .get(start..start + n)
                    .ok_or_else(|| err("short literal"))?;
                self.i = start + n;
                Ok(Value::Str(data.to_vec()))
            }
            Some(_) => {
                let start = self.i;
                while self.i < self.b.len()
                    && !matches!(self.b[self.i], b' ' | b'(' | b')' | b'\r' | b'\n')
                {
                    self.i += 1;
                }
                let atom = String::from_utf8_lossy(&self.b[start..self.i]).into_owned();
                Ok(if atom.eq_ignore_ascii_case("NIL") {
                    Value::Nil
                } else {
                    Value::Atom(atom)
                })
            }
        }
    }
}

/// One parsed `* n FETCH (...)` response.
#[derive(Debug, Default)]
struct FetchItem {
    uid: u32,
    flags: Vec<String>,
    msgid: u64,
    thrid: u64,
    labels: Vec<String>,
    body: Option<Vec<u8>>,
}

fn parse_fetch(resp: &[u8]) -> Result<Option<FetchItem>> {
    // "* 12 FETCH (" prefix
    let head_end = match resp.iter().position(|&c| c == b'(') {
        Some(p) => p,
        None => return Ok(None),
    };
    let head = String::from_utf8_lossy(&resp[..head_end]).to_ascii_uppercase();
    if !head.contains("FETCH") {
        return Ok(None);
    }
    let mut p = Parser {
        b: resp,
        i: head_end,
    };
    let Value::List(items) = p.value()? else {
        return Ok(None);
    };
    let mut out = FetchItem::default();
    let mut it = items.into_iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        let Some(key) = k.text() else { continue };
        match key.to_ascii_uppercase().as_str() {
            "UID" => out.uid = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "X-GM-MSGID" => out.msgid = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "X-GM-THRID" => out.thrid = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "FLAGS" => {
                if let Value::List(l) = v {
                    out.flags = l.iter().filter_map(Value::text).collect();
                }
            }
            "X-GM-LABELS" => {
                if let Value::List(l) = v {
                    out.labels = l
                        .iter()
                        .filter_map(Value::text)
                        .map(|s| utf7_decode(&s))
                        .collect();
                }
            }
            "BODY[]" | "BODY[]<0>" => {
                if let Value::Str(b) = v {
                    out.body = Some(b);
                }
            }
            _ => {}
        }
    }
    Ok(Some(out))
}

/// Gmail system labels (`\Inbox`, `\Sent`…) to the names used in the local store.
fn map_label(l: &str) -> Option<String> {
    match l {
        "\\Inbox" => Some("INBOX".into()),
        "\\Sent" => Some("SENT".into()),
        "\\Draft" => Some("DRAFT".into()),
        "\\Spam" => Some("SPAM".into()),
        "\\Trash" => Some("TRASH".into()),
        "\\Starred" | "\\Important" => None, // starred is a flag; Important is not a folder
        other => Some(other.trim_start_matches('\\').to_string()),
    }
}

/// Stable id of a message in a plain IMAP account: the folder name's hash in the high bits and
/// the UID in the low ones, so each (folder, UID) is one local message. Always positive as i64.
pub fn synthetic_msgid(folder: &str, uid: u32) -> u64 {
    let mut h: u32 = 0x811c_9dc5;
    for b in folder.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (((h & 0x7fff_ffff) as u64) << 32) | uid as u64
}

/// Plain IMAP: the local label of a server folder from its LIST attributes (RFC 6154 special use).
fn special_label(name: &str, attrs: &[String]) -> String {
    let has = |a: &str| attrs.iter().any(|x| x.eq_ignore_ascii_case(a));
    if name.eq_ignore_ascii_case("INBOX") {
        "INBOX".into()
    } else if has("\\Sent") {
        "SENT".into()
    } else if has("\\Drafts") {
        "DRAFT".into()
    } else if has("\\Junk") {
        "SPAM".into()
    } else if has("\\Trash") {
        "TRASH".into()
    } else {
        name.to_string()
    }
}

/// A selectable folder on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFolder {
    /// Decoded name as the server lists it (`INBOX`, `Sent Items`, `Archiwum/2026`…).
    pub name: String,
    /// Name used locally: `INBOX`, `SENT`, `DRAFT`, `SPAM`, `TRASH` or the folder name.
    pub label: String,
}

fn plain_meta(folder: &str, label: &str, i: &FetchItem) -> GmailMeta {
    GmailMeta {
        uid: i.uid,
        gm_msgid: synthetic_msgid(folder, i.uid),
        gm_thrid: 0, // derived from the headers by the sync engine
        labels: vec![label.to_string()],
        seen: i.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")),
        starred: i.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Flagged")),
    }
}

fn to_meta(i: &FetchItem) -> GmailMeta {
    GmailMeta {
        uid: i.uid,
        gm_msgid: i.msgid,
        gm_thrid: i.thrid,
        labels: i.labels.iter().filter_map(|l| map_label(l)).collect(),
        seen: i.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")),
        starred: i.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Flagged")),
    }
}

// ---------- client ----------

pub struct ImapClient<S: Read + Write> {
    stream: S,
    tag: u32,
    selected: Option<(String, FolderStatus)>,
    /// `None`: Gmail (X-GM-* attributes). `Some`: plain IMAP, server folder name -> local label.
    plain: Option<HashMap<String, String>>,
}

struct Reply {
    untagged: Vec<Vec<u8>>,
}

impl<S: Read + Write> ImapClient<S> {
    /// Reads the server greeting.
    pub fn new(stream: S) -> Result<Self> {
        let mut c = Self::without_greeting(stream);
        let greeting = c.read_line()?;
        if !greeting.starts_with(b"* OK") && !greeting.starts_with(b"* PREAUTH") {
            return Err(err(format!(
                "unexpected greeting: {}",
                String::from_utf8_lossy(&greeting).trim()
            )));
        }
        Ok(c)
    }

    /// A client over a stream whose greeting was already read (after STARTTLS).
    fn without_greeting(stream: S) -> Self {
        Self {
            stream,
            tag: 0,
            selected: None,
            plain: None,
        }
    }

    /// Switches to plain IMAP (no Gmail extensions); `list_folders` fills in the folder labels.
    pub fn plain_mode(&mut self) {
        self.plain.get_or_insert_with(HashMap::new);
    }

    fn read_byte(&mut self) -> Result<u8> {
        let mut b = [0u8; 1];
        match self.stream.read(&mut b) {
            Ok(0) => Err(err("connection closed")),
            Ok(_) => Ok(b[0]),
            Err(e) => Err(err(format!("read: {e}"))),
        }
    }

    fn read_line(&mut self) -> Result<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            let b = self.read_byte()?;
            line.push(b);
            if line.ends_with(b"\r\n") {
                return Ok(line);
            }
        }
    }

    /// One logical response: a line plus any `{N}` literals it announces and the rest after them.
    fn read_response(&mut self) -> Result<Vec<u8>> {
        let mut full = self.read_line()?;
        loop {
            let trimmed = &full[..full.len() - 2];
            let Some(open) = trimmed.iter().rposition(|&c| c == b'{') else {
                return Ok(full);
            };
            let Some(n) = std::str::from_utf8(&trimmed[open + 1..])
                .ok()
                .and_then(|s| s.strip_suffix('}'))
                .and_then(|s| s.parse::<usize>().ok())
            else {
                return Ok(full);
            };
            let mut data = vec![0u8; n];
            self.stream
                .read_exact(&mut data)
                .map_err(|e| err(format!("read literal: {e}")))?;
            full.extend_from_slice(&data);
            full.extend_from_slice(&self.read_line()?);
        }
    }

    fn command(&mut self, cmd: &str) -> Result<Reply> {
        self.tag += 1;
        let tag = format!("A{}", self.tag);
        self.stream
            .write_all(format!("{tag} {cmd}\r\n").as_bytes())
            .and_then(|_| self.stream.flush())
            .map_err(|e| err(format!("write: {e}")))?;
        let mut untagged = Vec::new();
        loop {
            let resp = self.read_response()?;
            if let Some(rest) = resp
                .strip_prefix(tag.as_bytes())
                .and_then(|r| r.strip_prefix(b" "))
            {
                let text = String::from_utf8_lossy(rest).trim().to_string();
                return if text.to_ascii_uppercase().starts_with("OK") {
                    Ok(Reply { untagged })
                } else {
                    Err(err(format!(
                        "{cmd_name}: {text}",
                        cmd_name = cmd.split(' ').next().unwrap_or(cmd)
                    )))
                };
            }
            untagged.push(resp);
        }
    }

    /// SASL XOAUTH2 login (Gmail). The token must come from a completed OAuth flow.
    pub fn authenticate_xoauth2(&mut self, user: &str, access_token: &str) -> Result<()> {
        self.command(&format!(
            "AUTHENTICATE XOAUTH2 {}",
            xoauth2_initial_response(user, access_token)
        ))
        .map(|_| ())
    }

    /// LOGIN with a user name and password (any IMAP server; the connection is already TLS).
    pub fn login(&mut self, user: &str, password: &str) -> Result<()> {
        let cmd = format!("LOGIN {} {}", quote_raw(user)?, quote_raw(password)?);
        // Errors name only the command word and the server's answer, never the password.
        self.command(&cmd).map(|_| ())
    }

    /// Every selectable folder (`\Noselect` and `\NonExistent` are left out). In plain mode
    /// this also records each folder's local label for the fetches that follow.
    pub fn list_folders(&mut self) -> Result<Vec<ServerFolder>> {
        let reply = self.command("LIST \"\" \"*\"")?;
        let mut out = Vec::new();
        for r in &reply.untagged {
            if !r.starts_with(b"* LIST ") {
                continue;
            }
            let mut p = Parser {
                b: &r["* LIST ".len()..],
                i: 0,
            };
            let (Ok(Value::List(attrs)), Ok(_delim), Ok(name)) = (p.value(), p.value(), p.value())
            else {
                continue;
            };
            let attrs: Vec<String> = attrs.iter().filter_map(Value::text).collect();
            if attrs.iter().any(|a| {
                a.eq_ignore_ascii_case("\\Noselect") || a.eq_ignore_ascii_case("\\NonExistent")
            }) {
                continue;
            }
            let Some(name) = name.text().map(|n| utf7_decode(&n)) else {
                continue;
            };
            let label = special_label(&name, &attrs);
            out.push(ServerFolder { name, label });
        }
        // Two folders flagged \Sent (rare): the second keeps its own name.
        let mut seen = std::collections::HashSet::new();
        for f in &mut out {
            if !seen.insert(f.label.clone()) {
                f.label = f.name.clone();
            }
        }
        if let Some(map) = &mut self.plain {
            for f in &out {
                map.insert(f.name.clone(), f.label.clone());
            }
        }
        Ok(out)
    }

    /// Stores a copy of a sent message in `folder` (plain IMAP has no automatic Sent copy).
    pub fn append(&mut self, folder: &str, flags: &str, raw: &[u8]) -> Result<()> {
        self.tag += 1;
        let tag = format!("A{}", self.tag);
        self.stream
            .write_all(
                format!(
                    "{tag} APPEND {} ({flags}) {{{}}}\r\n",
                    quote(folder),
                    raw.len()
                )
                .as_bytes(),
            )
            .and_then(|_| self.stream.flush())
            .map_err(|e| err(format!("write: {e}")))?;
        loop {
            let line = self.read_response()?;
            if line.starts_with(b"+") {
                break;
            }
            if line.starts_with(tag.as_bytes()) {
                return Err(err(format!(
                    "APPEND: {}",
                    String::from_utf8_lossy(&line[tag.len()..]).trim()
                )));
            }
        }
        self.stream
            .write_all(raw)
            .and_then(|_| self.stream.write_all(b"\r\n"))
            .and_then(|_| self.stream.flush())
            .map_err(|e| err(format!("write: {e}")))?;
        loop {
            let resp = self.read_response()?;
            if let Some(rest) = resp
                .strip_prefix(tag.as_bytes())
                .and_then(|r| r.strip_prefix(b" "))
            {
                let text = String::from_utf8_lossy(rest).trim().to_string();
                return if text.to_ascii_uppercase().starts_with("OK") {
                    Ok(())
                } else {
                    Err(err(format!("APPEND: {text}")))
                };
            }
        }
    }

    /// The FETCH items and meta builder for the current mode.
    fn fetch_items(&self, body: bool) -> &'static str {
        match (self.plain.is_some(), body) {
            (false, true) => "UID FLAGS X-GM-MSGID X-GM-THRID X-GM-LABELS BODY.PEEK[]",
            (false, false) => "UID FLAGS X-GM-MSGID X-GM-THRID X-GM-LABELS",
            (true, true) => "UID FLAGS BODY.PEEK[]",
            (true, false) => "UID FLAGS",
        }
    }

    fn meta(&self, folder: &str, item: &FetchItem) -> GmailMeta {
        match &self.plain {
            None => to_meta(item),
            Some(map) => plain_meta(folder, map.get(folder).map_or(folder, String::as_str), item),
        }
    }

    pub fn logout(&mut self) -> Result<()> {
        self.command("LOGOUT").map(|_| ())
    }

    /// Finds the folder flagged `\All` (Gmail's "All Mail", whose name depends on the UI language,
    /// e.g. `[Gmail]/Wszystkie wiadomości`).
    pub fn find_all_mail_folder(&mut self) -> Result<String> {
        let reply = self.command("LIST \"\" \"*\"")?;
        for r in &reply.untagged {
            let text = String::from_utf8_lossy(r);
            if !text.starts_with("* LIST ") {
                continue;
            }
            let mut p = Parser {
                b: &r["* LIST ".len()..],
                i: 0,
            };
            let (Ok(Value::List(attrs)), Ok(_delim), Ok(name)) = (p.value(), p.value(), p.value())
            else {
                continue;
            };
            if attrs
                .iter()
                .filter_map(Value::text)
                .any(|a| a.eq_ignore_ascii_case("\\All"))
            {
                if let Some(n) = name.text() {
                    return Ok(utf7_decode(&n));
                }
            }
        }
        Err(err(
            "no folder with the \\All attribute (is this a Gmail account with IMAP enabled?)",
        ))
    }

    fn ensure_selected(&mut self, folder: &str) -> Result<FolderStatus> {
        if let Some((f, s)) = &self.selected {
            if f == folder {
                return Ok(*s);
            }
        }
        self.select(folder)
    }

    fn fetch(&mut self, range: &str, items: &str) -> Result<Vec<FetchItem>> {
        let reply = self.command(&format!("UID FETCH {range} ({items})"))?;
        let mut out = Vec::new();
        for r in &reply.untagged {
            if let Some(item) = parse_fetch(r)? {
                out.push(item);
            }
        }
        Ok(out)
    }

    /// Fetch exactly one UID without advancing incremental synchronization.
    pub fn fetch_one(&mut self, folder: &str, uid: u32) -> Result<Option<FetchedMessage>> {
        if uid == 0 {
            return Err(err("invalid UID"));
        }
        self.ensure_selected(folder)?;
        let items = self.fetch(&uid.to_string(), self.fetch_items(true))?;
        Ok(items
            .into_iter()
            .find(|item| item.uid == uid && item.body.is_some())
            .map(|item| {
                let meta = self.meta(folder, &item);
                FetchedMessage {
                    meta,
                    raw: item.body.unwrap_or_default(),
                }
            }))
    }
}

impl<S: Read + Write> MailServer for ImapClient<S> {
    fn select(&mut self, folder: &str) -> Result<FolderStatus> {
        let reply = self.command(&format!("SELECT {}", quote(folder)))?;
        let (mut validity, mut next) = (0u32, 0u32);
        for r in &reply.untagged {
            let line = String::from_utf8_lossy(r).to_ascii_uppercase();
            let grab = |key: &str| {
                line.find(key).and_then(|p| {
                    line[p + key.len()..]
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .and_then(|n| n.parse::<u32>().ok())
                })
            };
            validity = grab("[UIDVALIDITY ").unwrap_or(validity);
            next = grab("[UIDNEXT ").unwrap_or(next);
        }
        if validity == 0 {
            return Err(err("server did not report UIDVALIDITY"));
        }
        let status = FolderStatus {
            uidvalidity: validity,
            uid_next: next,
        };
        self.selected = Some((folder.to_string(), status));
        Ok(status)
    }

    fn fetch_after(
        &mut self,
        folder: &str,
        after_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>> {
        let status = self.ensure_selected(folder)?;
        let mut from = after_uid.saturating_add(1);
        // UIDs can be sparse, so widen the window until something is found or the end is reached.
        while from < status.uid_next {
            let to = from
                .saturating_add(limit.max(1) - 1)
                .min(status.uid_next - 1);
            let mut items = self.fetch(&format!("{from}:{to}"), self.fetch_items(true))?;
            items.retain(|i| i.uid > after_uid && i.body.is_some());
            if !items.is_empty() {
                items.sort_by_key(|i| i.uid);
                return Ok(items
                    .into_iter()
                    .map(|i| FetchedMessage {
                        meta: self.meta(folder, &i),
                        raw: i.body.unwrap_or_default(),
                    })
                    .collect());
            }
            from = to + 1;
        }
        Ok(Vec::new())
    }

    fn fetch_state(&mut self, folder: &str, up_to_uid: u32) -> Result<Vec<GmailMeta>> {
        if up_to_uid == 0 {
            return Ok(Vec::new());
        }
        self.ensure_selected(folder)?;
        let items = self.fetch(&format!("1:{up_to_uid}"), self.fetch_items(false))?;
        Ok(items
            .iter()
            .filter(|i| i.uid != 0 && i.uid <= up_to_uid)
            .map(|i| self.meta(folder, i))
            .collect())
    }
}

// ---------- TLS transport ----------

pub type TlsStream = rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>;

pub const GMAIL_HOST: &str = "imap.gmail.com";
pub const GMAIL_PORT: u16 = 993;

/// Opens an implicit-TLS connection (port 993) and reads the greeting. Certificates are checked
/// against the bundled Mozilla roots; there is deliberately no way to disable verification.
// The ring provider without post-quantum key exchange is enough for Gmail; the replacement
// provider lives behind a feature we do not otherwise need.
#[allow(deprecated)]
fn tls_config() -> Result<std::sync::Arc<rustls::ClientConfig>> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| err(format!("tls: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

fn tcp_connect(host: &str, port: u16) -> Result<std::net::TcpStream> {
    use std::net::ToSocketAddrs;
    let timeout = std::time::Duration::from_secs(20);
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| err(format!("connect {host}:{port}: {e}")))?;
    let mut last = None;
    for addr in addrs {
        match std::net::TcpStream::connect_timeout(&addr, timeout) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(std::time::Duration::from_secs(60)))
                    .ok();
                tcp.set_write_timeout(Some(std::time::Duration::from_secs(60)))
                    .ok();
                return Ok(tcp);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(err(match last {
        Some(e) => format!("connect {host}:{port}: {e}"),
        None => format!("connect {host}:{port}: no address"),
    }))
}

fn tls_over(host: &str, tcp: std::net::TcpStream) -> Result<TlsStream> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|e| err(format!("bad host: {e}")))?;
    let conn =
        rustls::ClientConnection::new(tls_config()?, name).map_err(|e| err(format!("tls: {e}")))?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

pub fn connect_tls(host: &str, port: u16) -> Result<ImapClient<TlsStream>> {
    ImapClient::new(tls_over(host, tcp_connect(host, port)?)?)
}

/// Plain connection upgraded with STARTTLS (usually port 143) before anything else is sent.
pub fn connect_starttls(host: &str, port: u16) -> Result<ImapClient<TlsStream>> {
    let mut tcp = tcp_connect(host, port)?;
    starttls_handshake(&mut tcp)?;
    Ok(ImapClient::without_greeting(tls_over(host, tcp)?))
}

fn read_plain_line<S: Read>(stream: &mut S) -> Result<String> {
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while !line.ends_with(b"\r\n") {
        match stream.read(&mut b) {
            Ok(0) => return Err(err("connection closed")),
            Ok(_) => line.push(b[0]),
            Err(e) => return Err(err(format!("read: {e}"))),
        }
        if line.len() > 65536 {
            return Err(err("line too long"));
        }
    }
    Ok(String::from_utf8_lossy(&line).trim().to_string())
}

/// Reads the greeting and asks for STARTTLS on an unencrypted stream.
fn starttls_handshake<S: Read + Write>(stream: &mut S) -> Result<()> {
    let greeting = read_plain_line(stream)?;
    if !greeting.starts_with("* OK") {
        return Err(err(format!("unexpected greeting: {greeting}")));
    }
    stream
        .write_all(b"S0 STARTTLS\r\n")
        .and_then(|_| stream.flush())
        .map_err(|e| err(format!("write: {e}")))?;
    loop {
        let line = read_plain_line(stream)?;
        if let Some(rest) = line.strip_prefix("S0 ") {
            return if rest.to_ascii_uppercase().starts_with("OK") {
                Ok(())
            } else {
                Err(err(format!("STARTTLS: {rest}")))
            };
        }
    }
}

/// How the connection to a mail server is encrypted. There is deliberately no unencrypted mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// Implicit TLS from the first byte (IMAP 993, SMTP 465).
    Tls,
    /// Plain connection upgraded with STARTTLS (IMAP 143, SMTP 587).
    Starttls,
}

/// Plain IMAP account: connects, logs in with the password and switches off Gmail extensions.
pub fn connect_password(
    host: &str,
    port: u16,
    security: Security,
    user: &str,
    password: &str,
) -> Result<ImapClient<TlsStream>> {
    let mut c = match security {
        Security::Tls => connect_tls(host, port)?,
        Security::Starttls => connect_starttls(host, port)?,
    };
    c.plain_mode();
    c.login(user, password)?;
    Ok(c)
}

/// Gmail connection authenticated with an OAuth access token.
pub fn connect_gmail(user: &str, access_token: &str) -> Result<ImapClient<TlsStream>> {
    let mut c = connect_tls(GMAIL_HOST, GMAIL_PORT)?;
    c.authenticate_xoauth2(user, access_token)?;
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::sync::sync_folder;
    use std::io::Cursor;

    /// Serves canned bytes and records what the client wrote.
    struct Scripted {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Scripted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }
    impl Write for Scripted {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn scripted(s: &str) -> Scripted {
        Scripted {
            input: Cursor::new(s.as_bytes().to_vec()),
            output: Vec::new(),
        }
    }

    fn mail(id: &str, subject: &str, body: &str) -> String {
        format!(
            "Message-ID: <{id}>\r\nDate: Sat, 19 Dec 2026 14:20:00 +0100\r\nFrom: Anna <anna@klient.pl>\r\nTo: jan@firma.pl\r\nSubject: {subject}\r\n\r\n{body}\r\n"
        )
    }

    fn fetch_line(seq: u32, uid: u32, flags: &str, labels: &str, raw: &str) -> String {
        format!(
            "* {seq} FETCH (UID {uid} FLAGS ({flags}) X-GM-MSGID {m} X-GM-THRID {t} X-GM-LABELS ({labels}) BODY[] {{{n}}}\r\n{raw})\r\n",
            m = 1000 + uid,
            t = 500 + uid,
            n = raw.len()
        )
    }

    #[test]
    fn xoauth2_string_matches_google_docs_example() {
        // https://developers.google.com/gmail/imap/xoauth2-protocol
        let s = xoauth2_initial_response(
            "someuser@example.com",
            "ya29.vF9dft4qmTc2Nvb3RlckBhdHRhdmlzdGEuY29tCg",
        );
        assert_eq!(
            s,
            "dXNlcj1zb21ldXNlckBleGFtcGxlLmNvbQFhdXRoPUJlYXJlciB5YTI5LnZGOWRmdDRxbVRjMk52YjNSbGNrQmhkSFJoZG1semRHRXVZMjl0Q2cBAQ=="
        );
    }

    #[test]
    fn utf7_roundtrip_polish_gmail_folder() {
        let name = "[Gmail]/Wszystkie wiadomości";
        let enc = utf7_encode(name);
        assert_eq!(enc, "[Gmail]/Wszystkie wiadomo&AVs-ci");
        assert_eq!(utf7_decode(&enc), name);
        assert_eq!(utf7_decode("R&-D"), "R&D");
        assert_eq!(utf7_encode("R&D"), "R&-D");
    }

    #[test]
    fn finds_localised_all_mail_folder() {
        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n\
             * LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
             * LIST (\\HasNoChildren \\Drafts) \"/\" \"[Gmail]/Wersje robocze\"\r\n\
             * LIST (\\HasNoChildren \\All) \"/\" \"[Gmail]/Wszystkie wiadomo&AVs-ci\"\r\n\
             A1 OK Success\r\n",
        ))
        .unwrap();
        assert_eq!(
            c.find_all_mail_folder().unwrap(),
            "[Gmail]/Wszystkie wiadomości"
        );
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert_eq!(out, "A1 LIST \"\" \"*\"\r\n");
    }

    #[test]
    fn select_authenticate_and_error_reporting() {
        let mut c = ImapClient::new(scripted(
            "* OK Gimap ready\r\nA1 NO [AUTHENTICATIONFAILED] Invalid credentials\r\n",
        ))
        .unwrap();
        let e = c.authenticate_xoauth2("jan@firma.pl", "tok").unwrap_err();
        assert!(e.to_string().contains("AUTHENTICATIONFAILED"), "{e}");
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.starts_with("A1 AUTHENTICATE XOAUTH2 "), "{out}");

        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n* 3 EXISTS\r\n* OK [UIDVALIDITY 77] ok\r\n* OK [UIDNEXT 9] next\r\nA1 OK [READ-WRITE] done\r\n",
        ))
        .unwrap();
        assert_eq!(
            c.select("[Gmail]/All Mail").unwrap(),
            FolderStatus {
                uidvalidity: 77,
                uid_next: 9
            }
        );
    }

    #[test]
    fn fetch_one_requests_and_returns_only_the_exact_uid() {
        let raw = mail("a@x", "Example", "body");
        let script = format!(
            "* OK ready\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 8] n\r\nA1 OK selected\r\n{}A2 OK fetched\r\n",
            fetch_line(1, 7, "", "\\Inbox", &raw)
        );
        let mut client = ImapClient::new(scripted(&script)).unwrap();
        let result = client.fetch_one("INBOX", 7).unwrap().unwrap();
        assert_eq!(result.meta.uid, 7);
        assert_eq!(result.meta.gm_msgid, 1007);
        assert_eq!(result.raw, raw.as_bytes());
        let commands = String::from_utf8(client.stream.output).unwrap();
        assert!(commands
            .contains("UID FETCH 7 (UID FLAGS X-GM-MSGID X-GM-THRID X-GM-LABELS BODY.PEEK[])"));
    }

    #[test]
    fn sync_through_imap_client_into_store() {
        let m1 = mail("a@klient.pl", "Pierwsza", "Cześć, to treść.");
        let m2 = mail("b@klient.pl", "Druga", "Zażółć gęślą jaźń");
        let script = format!(
            "* OK ready\r\n\
             * 2 EXISTS\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 8] n\r\nA1 OK selected\r\n\
             {f2}{f1}A2 OK fetch done\r\n\
             A3 OK fetch empty\r\n",
            f1 = fetch_line(1, 3, "\\Seen", "\\Inbox \"Fakt&AVs-\"", &m1),
            f2 = fetch_line(2, 7, "\\Flagged", "\\Sent \\Starred", &m2),
        );
        let mut client = ImapClient::new(scripted(&script)).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@firma.pl", "Jan").unwrap();
        // The unsorted reply order must not matter; a window of 200 UIDs covers 1..=7.
        let report = sync_folder(&mut store, &mut client, acc, "[Gmail]/All Mail").unwrap();
        assert_eq!(report.added, 2);
        let inbox = store.list_messages(acc, "INBOX", None, 10).unwrap();
        assert_eq!(inbox.len(), 1);
        assert!(inbox[0].seen);
        assert_eq!(inbox[0].subject, "Pierwsza");
        let sent = store.list_messages(acc, "SENT", None, 10).unwrap();
        assert!(sent[0].starred && !sent[0].seen);
        let labels = store.list_labels(acc).unwrap();
        assert!(
            labels.iter().any(|l| l.label == "Fakt\u{15b}"),
            "{labels:?}"
        );
        let out = String::from_utf8(client.stream.output.clone()).unwrap();
        assert!(out.contains("A1 SELECT \"[Gmail]/All Mail\"\r\n"), "{out}");
        assert!(
            out.contains(
                "A2 UID FETCH 1:7 (UID FLAGS X-GM-MSGID X-GM-THRID X-GM-LABELS BODY.PEEK[])"
            ),
            "{out}"
        );
    }

    #[test]
    fn plain_account_login_lists_folders_and_syncs_each_into_its_label() {
        let m1 = mail("p1@klient.pl", "Witaj", "Treść w skrzynce");
        let m2 = mail("p2@klient.pl", "Re: Witaj", "Wysłana odpowiedź");
        let f1 = format!(
            "* 1 FETCH (UID 4 FLAGS (\\Flagged) BODY[] {{{}}}\r\n{m1})\r\n",
            m1.len()
        );
        let f2 = format!(
            "* 1 FETCH (UID 1 FLAGS (\\Seen) BODY[] {{{}}}\r\n{m2})\r\n",
            m2.len()
        );
        let script = format!(
            "* OK Dovecot ready\r\n\
             A1 OK Logged in\r\n\
             * LIST (\\HasNoChildren) \".\" INBOX\r\n\
             * LIST (\\HasNoChildren \\Sent) \".\" \"Wys&AUI-ane\"\r\n\
             * LIST (\\Noselect \\HasChildren) \".\" \"Archiwum\"\r\n\
             * LIST (\\HasNoChildren) \".\" \"Archiwum.2026\"\r\n\
             A2 OK List done\r\n\
             * OK [UIDVALIDITY 9] v\r\n* OK [UIDNEXT 5] n\r\nA3 OK selected\r\n\
             {f1}A4 OK fetched\r\n\
             * OK [UIDVALIDITY 3] v\r\n* OK [UIDNEXT 2] n\r\nA5 OK selected\r\n\
             {f2}A6 OK fetched\r\n",
        );
        let mut client = ImapClient::new(scripted(&script)).unwrap();
        client.plain_mode();
        client.login("jan@firma.pl", "ha\"sło").unwrap();
        let folders = client.list_folders().unwrap();
        assert_eq!(
            folders,
            vec![
                ServerFolder {
                    name: "INBOX".into(),
                    label: "INBOX".into()
                },
                ServerFolder {
                    name: "Wysłane".into(),
                    label: "SENT".into()
                },
                ServerFolder {
                    name: "Archiwum.2026".into(),
                    label: "Archiwum.2026".into()
                },
            ]
        );
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@firma.pl", "").unwrap();
        assert_eq!(
            sync_folder(&mut store, &mut client, acc, "INBOX")
                .unwrap()
                .added,
            1
        );
        assert_eq!(
            sync_folder(&mut store, &mut client, acc, "Wysłane")
                .unwrap()
                .added,
            1
        );
        let inbox = store.list_messages(acc, "INBOX", None, 10).unwrap();
        assert_eq!(
            (inbox.len(), inbox[0].starred, inbox[0].seen),
            (1, true, false)
        );
        let sent = store.list_messages(acc, "SENT", None, 10).unwrap();
        assert_eq!((sent.len(), sent[0].seen), (1, true));
        assert_ne!(inbox[0].gm_thrid, 0, "threads come from the headers");
        let out = String::from_utf8(client.stream.output.clone()).unwrap();
        assert!(
            out.starts_with("A1 LOGIN \"jan@firma.pl\" \"ha\\\"sło\"\r\n"),
            "{out}"
        );
        assert!(
            out.contains("A3 SELECT \"INBOX\"\r\nA4 UID FETCH 1:4 (UID FLAGS BODY.PEEK[])"),
            "{out}"
        );
        assert!(out.contains("A5 SELECT \"Wys&AUI-ane\""), "{out}");
        assert!(!out.contains("X-GM"), "{out}");
    }

    #[test]
    fn append_waits_for_continuation_and_starttls_needs_ok() {
        let mut c =
            ImapClient::new(scripted("* OK ready\r\n+ go ahead\r\nA1 OK appended\r\n")).unwrap();
        c.append("Sent", "\\Seen", b"Subject: x\r\n\r\nhi").unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert_eq!(
            out,
            "A1 APPEND \"Sent\" (\\Seen) {16}\r\nSubject: x\r\n\r\nhi\r\n"
        );

        let mut s = scripted("* OK ready\r\nS0 OK Begin TLS\r\n");
        starttls_handshake(&mut s).unwrap();
        assert_eq!(s.output, b"S0 STARTTLS\r\n");
        let mut s = scripted("* OK ready\r\nS0 BAD no TLS here\r\n");
        assert!(starttls_handshake(&mut s)
            .unwrap_err()
            .to_string()
            .contains("no TLS"));
        assert!(quote_raw("a\r\nA2 LOGOUT").is_err());
    }

    #[test]
    fn synthetic_ids_differ_by_folder_and_stay_positive() {
        let a = synthetic_msgid("INBOX", 7);
        assert_eq!(a, synthetic_msgid("INBOX", 7));
        assert_ne!(a, synthetic_msgid("Sent", 7));
        assert!((a as i64) > 0 && a & 0xffff_ffff == 7);
    }
}
