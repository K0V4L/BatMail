//! Minimal IMAP client with Gmail extensions (X-GM-MSGID, X-GM-THRID, X-GM-LABELS), and a plain
//! mode for any other IMAP server (login and password, one local folder per server folder).
//!
//! Generic over any `Read + Write` stream: production wraps a TLS socket, tests use a scripted
//! in-memory stream. Implements `MailServer`, so `sync_folder` works unchanged.

use crate::{
    changes::ChangeAction,
    store::GmailMeta,
    sync::{FetchedMessage, FolderStatus, MailServer, Moved},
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
    flags_present: bool,
    msgid: u64,
    thrid: u64,
    labels: Vec<String>,
    body: Option<Vec<u8>>,
    modseq: Option<u64>,
    size: u64,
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
            "RFC822.SIZE" => out.size = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "X-GM-MSGID" => out.msgid = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "X-GM-THRID" => out.thrid = v.text().and_then(|s| s.parse().ok()).unwrap_or(0),
            "FLAGS" => {
                if let Value::List(l) = v {
                    out.flags_present = true;
                    out.flags = l.iter().filter_map(Value::text).collect();
                }
            }
            "MODSEQ" => {
                if let Value::List(l) = v {
                    out.modseq = l.first().and_then(Value::text).and_then(|s| s.parse().ok());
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

/// Usual names of the special folders, for servers that do not say which they are.
const USUAL_NAMES: [(&str, &[&str]); 4] = [
    (
        "SENT",
        &[
            "sent",
            "sent items",
            "sent messages",
            "sent mail",
            "wysłane",
            "elementy wysłane",
            "wiadomości wysłane",
        ],
    ),
    (
        "DRAFT",
        &["drafts", "draft", "szkice", "kopie robocze", "robocze"],
    ),
    (
        "SPAM",
        &["spam", "junk", "junk e-mail", "junk email", "niechciane"],
    ),
    (
        "TRASH",
        &[
            "trash",
            "deleted items",
            "deleted messages",
            "kosz",
            "elementy usunięte",
        ],
    ),
];

/// Gives the special labels no folder was marked with to folders with the usual names, at the top
/// level or under INBOX.
fn label_by_name(folders: &mut [ServerFolder], delimiter: &str) {
    let inbox = format!("inbox{delimiter}");
    for (label, names) in USUAL_NAMES {
        if folders.iter().any(|f| f.label == label) {
            continue;
        }
        let found = names.iter().find_map(|usual| {
            folders.iter().position(|f| {
                let name = f.name.to_lowercase();
                f.label == f.name && name.trim_start_matches(inbox.as_str()) == *usual
            })
        });
        if let Some(i) = found {
            folders[i].label = label.into();
        }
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
    conditional_store: bool,
    standard_selected: bool,
    /// CAPABILITY after login, asked for on first need.
    caps: Option<Vec<String>>,
    /// Gmail's Spam folder, known after `list_folders`: Gmail does not repeat the selected
    /// folder among a message's labels.
    spam_folder: Option<String>,
    /// Hierarchy delimiter from LIST (`/` or `.`).
    delimiter: String,
}

/// Most messages and bytes asked for with bodies in one command. Nothing of a command is stored
/// before all of it arrives, so a broken connection costs at most this much. A single larger
/// message is still asked for, alone.
const BODIES_PER_FETCH: usize = 50;
const BYTES_PER_FETCH: u64 = 4 * 1024 * 1024;

/// How a wait with IDLE ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Idle {
    NewMail,
    /// `go_on` said to stop.
    Stopped,
}

struct Reply {
    untagged: Vec<Vec<u8>>,
    completion: String,
}

/// `* N EXISTS` in a SELECT reply.
fn exists_of(untagged: &[Vec<u8>]) -> Option<u32> {
    untagged.iter().rev().find_map(|l| {
        let t = String::from_utf8_lossy(l);
        let mut w = t.trim().split_ascii_whitespace();
        match (w.next(), w.next(), w.next()) {
            (Some("*"), Some(n), Some(k)) if k.eq_ignore_ascii_case("EXISTS") => n.parse().ok(),
            _ => None,
        }
    })
}

fn parse_selection(reply: &Reply) -> Result<(FolderStatus, bool, bool)> {
    let (mut validity, mut next, mut has_modseq, mut no_modseq) = (0u32, 0u32, false, false);
    for line in reply
        .untagged
        .iter()
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .chain(std::iter::once(reply.completion.clone()))
    {
        let line = line.to_ascii_uppercase();
        let number = |key: &str| {
            line.find(key).and_then(|p| {
                line[p + key.len()..]
                    .split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        };
        if let Some(n) = number("[UIDVALIDITY ") {
            validity = u32::try_from(n).map_err(|_| err("invalid UIDVALIDITY"))?;
        }
        if let Some(n) = number("[UIDNEXT ") {
            next = u32::try_from(n).map_err(|_| err("invalid UIDNEXT"))?;
        }
        if number("[HIGHESTMODSEQ ").is_some_and(|n| n > 0) {
            has_modseq = true;
        }
        if line.contains("[NOMODSEQ]") {
            no_modseq = true;
        }
    }
    if validity == 0 || next == 0 {
        return Err(err("server did not report UIDVALIDITY and UIDNEXT"));
    }
    Ok((
        FolderStatus {
            uidvalidity: validity,
            uid_next: next,
            exists: exists_of(&reply.untagged),
        },
        has_modseq,
        no_modseq,
    ))
}

/// UIDVALIDITY of the target folder and (old UID, new UID) pairs.
type CopyUid = (u32, Vec<(u32, u32)>);

/// `[COPYUID validity old-set new-set]` (RFC 4315): COPY sends it in the tagged line, MOVE
/// usually in an untagged one.
fn copyuid(reply: &Reply) -> Option<CopyUid> {
    fn expand(set: &str) -> Option<Vec<u32>> {
        let mut out = Vec::new();
        for part in set.split(',') {
            let (a, b) = part.split_once(':').unwrap_or((part, part));
            let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
            if a.abs_diff(b) > 100_000 {
                return None;
            }
            out.extend(a.min(b)..=a.max(b));
        }
        Some(out)
    }
    let lines = reply
        .untagged
        .iter()
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .chain(std::iter::once(reply.completion.clone()));
    let mut found: Option<CopyUid> = None;
    for line in lines {
        let upper = line.to_ascii_uppercase();
        let Some(start) = upper.find("[COPYUID ") else {
            continue;
        };
        let rest = &upper[start + "[COPYUID ".len()..];
        let mut words = rest.split(']').next()?.split_ascii_whitespace();
        let validity = words.next()?.parse().ok()?;
        let (old, new) = (expand(words.next()?)?, expand(words.next()?)?);
        if old.len() != new.len() {
            return None;
        }
        let pairs = old.into_iter().zip(new);
        match &mut found {
            Some(f) if f.0 == validity => f.1.extend(pairs),
            _ => found = Some((validity, pairs.collect())),
        }
    }
    found
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Labels of Gmail folders worth showing: the user's own (`[Gmail]/…` are views of All Mail).
pub fn gmail_user_labels(folders: &[ServerFolder]) -> Vec<String> {
    folders
        .iter()
        .filter(|f| f.name == f.label && f.name != "INBOX")
        .filter(|f| !f.name.starts_with("[Gmail]") && !f.name.starts_with("[Google Mail]"))
        .map(|f| f.name.clone())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardFolder {
    pub name: String,
    pub attributes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardMessage {
    pub uid: u32,
    pub seen: bool,
    pub starred: bool,
    pub modseq: Option<u64>,
    pub raw: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionalFlag {
    Seen,
    Starred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreResult {
    Applied,
    Conflict,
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
            conditional_store: false,
            standard_selected: false,
            caps: None,
            delimiter: "/".into(),
            spam_folder: None,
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
                return if text
                    .split_ascii_whitespace()
                    .next()
                    .is_some_and(|status| status.eq_ignore_ascii_case("OK"))
                {
                    Ok(Reply {
                        untagged,
                        completion: text,
                    })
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
            let (Ok(Value::List(attrs)), Ok(delim), Ok(name)) = (p.value(), p.value(), p.value())
            else {
                continue;
            };
            if let Some(d) = delim.text().filter(|d| !d.eq_ignore_ascii_case("NIL")) {
                self.delimiter = d;
            }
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
        if self.plain.is_some() {
            label_by_name(&mut out, &self.delimiter);
        }
        self.spam_folder = out
            .iter()
            .find(|f| f.label == "SPAM")
            .map(|f| f.name.clone());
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
            None => {
                let mut meta = to_meta(item);
                if self.spam_folder.as_deref() == Some(folder)
                    && !meta.labels.iter().any(|l| l == "SPAM")
                {
                    meta.labels = vec!["SPAM".into()];
                }
                meta
            }
            Some(map) => plain_meta(folder, map.get(folder).map_or(folder, String::as_str), item),
        }
    }

    /// LOGIN is only suitable after a verified TLS connection has been established.
    pub fn authenticate_password(&mut self, user: &str, password: &str) -> Result<()> {
        fn credential(s: &str) -> Result<String> {
            if s.contains(['\r', '\n', '\0']) {
                return Err(err("invalid character in IMAP credentials"));
            }
            Ok(format!(
                "\"{}\"",
                s.replace('\\', "\\\\").replace('"', "\\\"")
            ))
        }
        self.command(&format!(
            "LOGIN {} {}",
            credential(user)?,
            credential(password)?
        ))
        .map(|_| ())
    }

    pub fn capabilities(&mut self) -> Result<Vec<String>> {
        let reply = self.command("CAPABILITY")?;
        let mut capabilities = Vec::new();
        for line in reply.untagged {
            let text = String::from_utf8_lossy(&line);
            if let Some(rest) = text.strip_prefix("* CAPABILITY ") {
                capabilities.extend(
                    rest.split_ascii_whitespace()
                        .map(|s| s.to_ascii_uppercase()),
                );
            }
        }
        if capabilities.is_empty() {
            return Err(err("server did not report IMAP capabilities"));
        }
        Ok(capabilities)
    }

    /// Waits with IDLE (RFC 2177) in the selected folder. The stream's read timeout sets how often
    /// `go_on` is asked; false ends the waiting. `known` is the number of messages in the folder.
    pub fn idle(&mut self, known: &mut u32, mut go_on: impl FnMut() -> bool) -> Result<Idle> {
        self.tag += 1;
        let tag = format!("A{}", self.tag);
        let send = |stream: &mut S, line: &str| {
            stream
                .write_all(line.as_bytes())
                .and_then(|_| stream.flush())
                .map_err(|e| err(format!("write: {e}")))
        };
        send(&mut self.stream, &format!("{tag} IDLE\r\n"))?;
        let mut line = Vec::new();
        let (mut accepted, mut leaving, mut arrived) = (false, false, false);
        // Quiet reads since DONE: a server that does not answer is gone.
        let mut unanswered = 0;
        loop {
            let mut b = [0u8; 1];
            match self.stream.read(&mut b) {
                Ok(0) => return Err(err("connection closed")),
                Ok(_) => line.push(b[0]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if leaving || !accepted {
                        unanswered += 1;
                        if unanswered > 3 {
                            return Err(err("no answer to IDLE"));
                        }
                    } else if !go_on() {
                        send(&mut self.stream, "DONE\r\n")?;
                        leaving = true;
                    }
                    continue;
                }
                Err(e) => return Err(err(format!("read: {e}"))),
            }
            if line.len() > 65536 {
                return Err(err("line too long"));
            }
            if !line.ends_with(b"\r\n") {
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            if text.starts_with('+') {
                accepted = true;
            } else if let Some(rest) = text.strip_prefix(&format!("{tag} ")) {
                return if rest.to_ascii_uppercase().starts_with("OK") {
                    Ok(if arrived {
                        Idle::NewMail
                    } else {
                        Idle::Stopped
                    })
                } else {
                    Err(err(format!("IDLE: {rest}")))
                };
            } else if let Some(n) = exists_of(&[text.clone().into_bytes()]) {
                arrived |= n > *known;
                *known = n;
            } else if text.to_ascii_uppercase().ends_with(" EXPUNGE") {
                *known = known.saturating_sub(1);
            }
            if arrived && accepted && !leaving {
                send(&mut self.stream, "DONE\r\n")?;
                leaving = true;
            }
        }
    }

    pub fn standard_folders(&mut self) -> Result<Vec<StandardFolder>> {
        let reply = self.command("LIST \"\" \"*\"")?;
        let mut folders = Vec::new();
        for line in reply.untagged {
            let Some(rest) = line.strip_prefix(b"* LIST ") else {
                continue;
            };
            let mut parser = Parser { b: rest, i: 0 };
            let (Value::List(attrs), _, name) = (parser.value()?, parser.value()?, parser.value()?)
            else {
                return Err(err("malformed LIST response"));
            };
            let name = name.text().ok_or_else(|| err("missing folder name"))?;
            let attributes = attrs.iter().filter_map(Value::text).collect();
            folders.push(StandardFolder {
                name: utf7_decode(&name),
                attributes,
            });
        }
        Ok(folders)
    }

    /// Selects a folder; lacking CONDSTORE or a persistent MODSEQ makes it read-only for mutations.
    pub fn select_standard(
        &mut self,
        folder: &str,
        supports_condstore: bool,
    ) -> Result<(FolderStatus, bool)> {
        self.selected = None;
        self.conditional_store = false;
        self.standard_selected = true;
        let suffix = if supports_condstore {
            " (CONDSTORE)"
        } else {
            ""
        };
        let command = if supports_condstore {
            "SELECT"
        } else {
            "EXAMINE"
        };
        let reply = self.command(&format!("{command} {}{suffix}", quote(folder)))?;
        let (status, has_modseq, no_modseq) = parse_selection(&reply)?;
        let writable = supports_condstore
            && has_modseq
            && !no_modseq
            && reply
                .completion
                .to_ascii_uppercase()
                .contains("[READ-WRITE]");
        self.conditional_store = writable;
        self.selected = Some((folder.to_string(), status));
        Ok((status, writable))
    }

    pub fn fetch_standard(
        &mut self,
        from: u32,
        to: u32,
        bodies: bool,
    ) -> Result<Vec<StandardMessage>> {
        if self.selected.is_none() || from == 0 || from > to {
            return Err(err("invalid IMAP folder or UID range"));
        }
        let items = match (self.conditional_store, bodies) {
            (true, true) => "UID FLAGS MODSEQ BODY.PEEK[]",
            (true, false) => "UID FLAGS MODSEQ",
            (false, true) => "UID FLAGS BODY.PEEK[]",
            (false, false) => "UID FLAGS",
        };
        self.fetch(&format!("{from}:{to}"), items)?
            .into_iter()
            .map(|item| {
                if item.uid == 0
                    || item.uid < from
                    || item.uid > to
                    || !item.flags_present
                    || (bodies && item.body.is_none())
                    || (self.conditional_store && !item.modseq.is_some_and(|n| n > 0))
                {
                    return Err(err("incomplete or invalid IMAP FETCH response"));
                }
                Ok(StandardMessage {
                    uid: item.uid,
                    seen: item.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")),
                    starred: item
                        .flags
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case("\\Flagged")),
                    modseq: item.modseq,
                    raw: item.body,
                })
            })
            .collect()
    }

    pub fn store_flag_conditional(
        &mut self,
        uid: u32,
        modseq: u64,
        flag: ConditionalFlag,
        value: bool,
    ) -> Result<StoreResult> {
        if !self.conditional_store || uid == 0 || modseq == 0 {
            return Err(err("conditional IMAP writes are unavailable"));
        }
        let flag = match flag {
            ConditionalFlag::Seen => "\\Seen",
            ConditionalFlag::Starred => "\\Flagged",
        };
        let op = if value { "+FLAGS" } else { "-FLAGS" };
        let reply = self.command(&format!(
            "UID STORE {uid} (UNCHANGEDSINCE {modseq}) {op} ({flag})"
        ))?;
        let modified = reply.completion.to_ascii_uppercase().contains("[MODIFIED")
            || reply.untagged.iter().any(|line| {
                String::from_utf8_lossy(line)
                    .to_ascii_uppercase()
                    .contains("[MODIFIED")
            });
        if modified {
            return Ok(StoreResult::Conflict);
        }
        for line in &reply.untagged {
            if let Some(item) = parse_fetch(line)? {
                if item.uid == uid
                    && item.flags_present
                    && item.modseq.is_some_and(|current| current >= modseq)
                    && item.flags.iter().any(|f| f.eq_ignore_ascii_case(flag)) == value
                {
                    return Ok(StoreResult::Applied);
                }
            }
        }
        Err(err("IMAP server did not confirm the requested flag change"))
    }

    fn has_cap(&mut self, cap: &str) -> Result<bool> {
        if self.caps.is_none() {
            self.caps = Some(self.capabilities()?);
        }
        Ok(self
            .caps
            .as_ref()
            .is_some_and(|c| c.iter().any(|x| x == cap)))
    }

    /// The folder flagged `\Trash` (Gmail: `[Gmail]/Trash` or its localised name).
    fn trash_folder(&mut self) -> Result<Option<String>> {
        Ok(self
            .list_folders()?
            .into_iter()
            .find(|f| f.label == "TRASH")
            .map(|f| f.name))
    }

    /// Deletes exactly these UIDs for good. Without UIDPLUS a plain EXPUNGE would also remove
    /// messages other programs marked `\Deleted`, so it is refused.
    fn expunge_uids(&mut self, set: &str) -> Result<()> {
        if !self.has_cap("UIDPLUS")? {
            return Err(err(
                "serwer nie obsługuje UIDPLUS, więc nie da się bezpiecznie usunąć tylko tej wiadomości",
            ));
        }
        self.command(&format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)"))?;
        self.command(&format!("UID EXPUNGE {set}")).map(|_| ())
    }

    /// Moves the messages; returns the `COPYUID` answer when the server sent one.
    fn move_uids(&mut self, set: &str, target: &str) -> Result<Option<CopyUid>> {
        if self.has_cap("MOVE")? {
            return self
                .command(&format!("UID MOVE {set} {}", quote(target)))
                .map(|r| copyuid(&r));
        }
        if !self.has_cap("UIDPLUS")? {
            return Err(err(
                "serwer nie obsługuje MOVE ani UIDPLUS, więc nie da się bezpiecznie przenieść wiadomości",
            ));
        }
        let copied = self.command(&format!("UID COPY {set} {}", quote(target)))?;
        self.expunge_uids(set)?;
        Ok(copyuid(&copied))
    }

    pub fn delimiter(&self) -> &str {
        &self.delimiter
    }

    /// Server name of the folder with this local label; created when there is none.
    fn ensure_label_folder(&mut self, label: &str) -> Result<String> {
        let folders = self.list_folders()?;
        if let Some(f) = folders
            .iter()
            .find(|f| f.label == label)
            .or_else(|| folders.iter().find(|f| f.name == label))
        {
            return Ok(f.name.clone());
        }
        if matches!(label, "SENT" | "DRAFT" | "SPAM" | "TRASH") {
            return Err(err("na serwerze nie ma takiego folderu"));
        }
        self.create_folder(label)?;
        Ok(label.to_string())
    }

    /// Server name of the folder for sent mail; created when there is none.
    pub fn sent_folder(&mut self) -> Result<String> {
        let folders = self.list_folders()?;
        if let Some(f) = folders.into_iter().find(|f| f.label == "SENT") {
            return Ok(f.name);
        }
        // Some servers keep every folder under INBOX. Not `create_folder`: the user may not take
        // this name.
        let mut name = "Sent".to_string();
        match self.command(&format!("CREATE {}", quote(&name))) {
            Err(e) if e.is_connection() => return Err(e),
            Err(_) => {
                name = format!("INBOX{}Sent", self.delimiter);
                self.command(&format!("CREATE {}", quote(&name)))?;
            }
            Ok(_) => {}
        }
        let _ = self.command(&format!("SUBSCRIBE {}", quote(&name)));
        Ok(name)
    }

    /// Creates a folder (Gmail: a label).
    pub fn create_folder(&mut self, name: &str) -> Result<()> {
        crate::changes::check_folder_name(name)?;
        self.command(&format!("CREATE {}", quote(name)))?;
        // Most clients show only subscribed folders; a server without it is no reason to fail.
        let _ = self.command(&format!("SUBSCRIBE {}", quote(name)));
        if let Some(map) = &mut self.plain {
            map.insert(name.to_string(), name.to_string());
        }
        Ok(())
    }

    pub fn rename_folder(&mut self, old: &str, new: &str) -> Result<()> {
        crate::changes::check_folder_name(old)?;
        crate::changes::check_folder_name(new)?;
        self.selected = None;
        self.command(&format!("RENAME {} {}", quote(old), quote(new)))?;
        let _ = self.command(&format!("SUBSCRIBE {}", quote(new)));
        Ok(())
    }

    /// Deletes a folder. On Gmail this removes only the label. Elsewhere the messages in it would
    /// be lost, so only an empty folder is deleted.
    pub fn delete_folder(&mut self, name: &str) -> Result<()> {
        crate::changes::check_folder_name(name)?;
        if self.plain.is_some() {
            let status = self.select(name)?;
            if status.exists != Some(0) {
                return Err(err(
                    "folder na serwerze nie jest pusty; najpierw przenieś lub usuń z niego wiadomości",
                ));
            }
            // DELETE of the selected folder is refused by some servers.
            self.select("INBOX")?;
        }
        self.selected = None;
        self.command(&format!("DELETE {}", quote(name))).map(|_| ())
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
        self.selected = None;
        self.conditional_store = false;
        self.standard_selected = false;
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
            exists: exists_of(&reply.untagged),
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
            let mut sizes: Vec<(u32, u64)> = self
                .fetch(&format!("{from}:{to}"), "UID RFC822.SIZE")?
                .iter()
                .filter(|i| i.uid >= from && i.uid <= to)
                .map(|i| (i.uid, i.size))
                .collect();
            sizes.sort_unstable();
            let mut bytes = 0u64;
            let Some(last) = sizes
                .iter()
                .take(BODIES_PER_FETCH)
                .enumerate()
                .take_while(|(n, (_, size))| {
                    bytes = bytes.saturating_add(*size);
                    *n == 0 || bytes <= BYTES_PER_FETCH
                })
                .map(|(_, (uid, _))| *uid)
                .last()
            else {
                from = to + 1;
                continue;
            };
            let first = sizes[0].0;
            let mut items = self.fetch(&format!("{first}:{last}"), self.fetch_items(true))?;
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
            from = last + 1;
        }
        Ok(Vec::new())
    }

    fn fetch_newest(
        &mut self,
        folder: &str,
        above_uid: u32,
        up_to_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>> {
        self.ensure_selected(folder)?;
        let mut to = up_to_uid;
        let mut span = limit.max(1);
        while to > above_uid {
            let from = to.saturating_sub(span - 1).max(above_uid + 1);
            let mut sizes: Vec<(u32, u64)> = self
                .fetch(&format!("{from}:{to}"), "UID RFC822.SIZE")?
                .iter()
                .filter(|i| i.uid >= from && i.uid <= to)
                .map(|i| (i.uid, i.size))
                .collect();
            sizes.sort_unstable_by(|a, b| b.cmp(a));
            let mut bytes = 0u64;
            let Some(first) = sizes
                .iter()
                .take(BODIES_PER_FETCH)
                .enumerate()
                .take_while(|(n, (_, size))| {
                    bytes = bytes.saturating_add(*size);
                    *n == 0 || bytes <= BYTES_PER_FETCH
                })
                .map(|(_, (uid, _))| *uid)
                .last()
            else {
                // Long runs of deleted messages are passed in growing steps.
                span = span.saturating_mul(4).min(20_000);
                to = from - 1;
                continue;
            };
            let last = sizes[0].0;
            let mut items = self.fetch(&format!("{first}:{last}"), self.fetch_items(true))?;
            items.retain(|i| i.uid >= first && i.uid <= last && i.body.is_some());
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
            to = first - 1;
        }
        Ok(Vec::new())
    }

    /// `UID STORE +FLAGS.SILENT (\Seen)`: only adds the read flag. Downloading never deletes or
    /// moves anything; MOVE and `\Deleted` are sent only by `apply_change`, when the user deletes.
    fn mark_seen(&mut self, folder: &str, uids: &[u32]) -> Result<()> {
        if self.standard_selected {
            return Err(err(
                "unconditional writes are unavailable for standard IMAP",
            ));
        }
        if uids.is_empty() {
            return Ok(());
        }
        self.ensure_selected(folder)?;
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.command(&format!("UID STORE {set} +FLAGS.SILENT (\\Seen)"))
            .map(|_| ())
    }

    /// Changes the user made in StormBox. Flags use `UID STORE …FLAGS.SILENT`; deleting moves the
    /// messages to Trash (`UID MOVE`), and only in Trash deletes them for good, always by UID.
    fn apply_change(&mut self, folder: &str, action: ChangeAction, uids: &[u32]) -> Result<()> {
        if self.standard_selected {
            return Err(err(
                "unconditional writes are unavailable for standard IMAP",
            ));
        }
        if uids.is_empty() {
            return Ok(());
        }
        if uids.contains(&0) {
            return Err(err("invalid UID"));
        }
        self.ensure_selected(folder)?;
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let store = |op: &str, flag: &str| format!("UID STORE {set} {op}FLAGS.SILENT ({flag})");
        match action {
            ChangeAction::Seen => self.command(&store("+", "\\Seen")).map(|_| ()),
            ChangeAction::Unseen => self.command(&store("-", "\\Seen")).map(|_| ()),
            ChangeAction::Flag => self.command(&store("+", "\\Flagged")).map(|_| ()),
            ChangeAction::Unflag => self.command(&store("-", "\\Flagged")).map(|_| ()),
            ChangeAction::Trash => match self.trash_folder()? {
                Some(trash) if trash != folder => self.move_uids(&set, &trash).map(|_| ()),
                Some(_) => self.expunge_uids(&set),
                None => Err(err("na serwerze nie ma folderu Kosz")),
            },
            ChangeAction::Delete => self.expunge_uids(&set),
            ChangeAction::Label
            | ChangeAction::Unlabel
            | ChangeAction::Move
            | ChangeAction::Copy => Err(err("this change needs a label")),
        }
    }

    fn change_label(&mut self, folder: &str, add: bool, label: &str, uids: &[u32]) -> Result<()> {
        if self.plain.is_some() || self.standard_selected {
            return Err(err("labels exist only on Gmail"));
        }
        if uids.is_empty() || uids.contains(&0) {
            return Err(err("invalid UID"));
        }
        let name = if label == "INBOX" {
            "\\Inbox".to_string()
        } else {
            crate::changes::check_folder_name(label)?;
            if add {
                self.ensure_label_folder(label)?;
            }
            quote(label)
        };
        self.ensure_selected(folder)?;
        let op = if add { "+" } else { "-" };
        self.command(&format!(
            "UID STORE {} {op}X-GM-LABELS.SILENT ({name})",
            uid_set(uids)
        ))
        .map(|_| ())
    }

    fn move_to(&mut self, folder: &str, label: &str, uids: &[u32]) -> Result<Moved> {
        if self.standard_selected {
            return Err(err(
                "unconditional writes are unavailable for standard IMAP",
            ));
        }
        if uids.is_empty() || uids.contains(&0) {
            return Err(err("invalid UID"));
        }
        let target = self.ensure_label_folder(label)?;
        if target == folder {
            return Ok(Moved {
                folder: target,
                ..Moved::default()
            });
        }
        self.ensure_selected(folder)?;
        let copied = self.move_uids(&uid_set(uids), &target)?.unwrap_or_default();
        Ok(Moved {
            folder: target,
            uidvalidity: copied.0,
            uids: copied.1,
        })
    }

    fn copy_to(&mut self, folder: &str, label: &str, uids: &[u32]) -> Result<()> {
        if self.standard_selected {
            return Err(err(
                "unconditional writes are unavailable for standard IMAP",
            ));
        }
        if uids.is_empty() || uids.contains(&0) {
            return Err(err("invalid UID"));
        }
        let target = self.ensure_label_folder(label)?;
        if target == folder {
            return Ok(());
        }
        self.ensure_selected(folder)?;
        self.command(&format!("UID COPY {} {}", uid_set(uids), quote(&target)))
            .map(|_| ())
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

impl ImapClient<TlsStream> {
    /// How long one read waits; for `idle`, which must look around between reads.
    pub fn set_read_timeout(&self, timeout: std::time::Duration) -> Result<()> {
        self.stream
            .sock
            .set_read_timeout(Some(timeout))
            .map_err(|e| err(format!("timeout: {e}")))
    }
}

pub const GMAIL_HOST: &str = "imap.gmail.com";
pub const GMAIL_PORT: u16 = 993;

/// Opens an implicit-TLS connection (port 993) and reads the greeting. Certificates are checked
/// against the bundled Mozilla roots; there is deliberately no way to disable verification.
/// `system` also accepts the authorities this computer trusts, e.g. the one of a company.
// The ring provider without post-quantum key exchange is enough for Gmail; the replacement
// provider lives behind a feature we do not otherwise need.
#[allow(deprecated)]
fn tls_config(system: bool) -> Result<std::sync::Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if system {
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    }
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| err(format!("tls: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

pub(crate) fn tcp_connect(host: &str, port: u16) -> Result<std::net::TcpStream> {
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

pub(crate) fn tls_over(host: &str, tcp: std::net::TcpStream) -> Result<TlsStream> {
    tls_trusting(host, tcp, false)
}

/// `system`: see [`tls_config`].
pub(crate) fn tls_trusting(
    host: &str,
    tcp: std::net::TcpStream,
    system: bool,
) -> Result<TlsStream> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|e| err(format!("bad host: {e}")))?;
    let conn = rustls::ClientConnection::new(tls_config(system)?, name)
        .map_err(|e| err(format!("tls: {e}")))?;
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
    c.authenticate_password(user, password)?;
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

    /// A server that says nothing (a read timeout) at every `~`.
    struct Quiet(Scripted);
    impl Read for Quiet {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            if n == 1 && buf[0] == b'~' {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            Ok(n)
        }
    }
    impl Write for Quiet {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn idle_notices_new_mail_only() {
        let idle = |script: &str, known: u32, ticks: u32| {
            let mut c = ImapClient::new(Quiet(scripted(&format!("* OK hi\r\n{script}")))).unwrap();
            let (mut known, mut left) = (known, ticks);
            let r = c.idle(&mut known, || {
                left = left.saturating_sub(1);
                left > 0
            });
            let sent = String::from_utf8(c.stream.0.output).unwrap();
            (r.map_err(|e| e.to_string()), known, sent)
        };
        // A line cut by a timeout is still read whole.
        let (r, known, sent) = idle("+ idling\r\n~* 4 EX~ISTS\r\nA1 OK done\r\n", 3, 9);
        assert_eq!((r, known), (Ok(Idle::NewMail), 4));
        assert_eq!(sent, "A1 IDLE\r\nDONE\r\n");
        // A deleted message and a changed flag are no new mail; the next arrival is.
        let quiet = "+ idling\r\n* 2 EXPUNGE\r\n* 2 EXISTS\r\n* 1 FETCH (FLAGS (\\Seen))\r\n";
        let (r, known, _) = idle(&format!("{quiet}~~A1 OK done\r\n"), 3, 2);
        assert_eq!((r, known), (Ok(Idle::Stopped), 2));
        let (r, known, _) = idle(&format!("{quiet}* 3 EXISTS\r\nA1 OK done\r\n"), 3, 9);
        assert_eq!((r, known), (Ok(Idle::NewMail), 3));
        assert!(idle("A1 BAD unknown command\r\n", 3, 9).0.is_err());
        assert!(idle("+ idling\r\n~~~~~~", 3, 1).0.is_err());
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
    fn mark_seen_only_adds_the_flag() {
        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 9] n\r\nA1 OK selected\r\nA2 OK stored\r\n",
        ))
        .unwrap();
        c.mark_seen("[Gmail]/All Mail", &[3, 7]).unwrap();
        c.mark_seen("[Gmail]/All Mail", &[]).unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert_eq!(
            out,
            "A1 SELECT \"[Gmail]/All Mail\"\r\nA2 UID STORE 3,7 +FLAGS.SILENT (\\Seen)\r\n"
        );
        assert!(!out.contains("EXPUNGE") && !out.contains("Deleted"));
    }

    const SEL: &str = "* 2 EXISTS\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 9] n\r\n";
    const LIST: &str = "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n* LIST (\\HasNoChildren \\Trash) \"/\" \"[Gmail]/Kosz\"\r\n";

    #[test]
    fn deleting_moves_only_these_uids_to_trash() {
        let mut c = ImapClient::new(scripted(&format!(
            "* OK ready\r\n{SEL}A1 OK selected\r\n{LIST}A2 OK list\r\n* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\nA3 OK caps\r\nA4 OK moved\r\n"
        )))
        .unwrap();
        c.apply_change("[Gmail]/All Mail", ChangeAction::Trash, &[4, 8])
            .unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(
            out.ends_with("A4 UID MOVE 4,8 \"[Gmail]/Kosz\"\r\n"),
            "{out}"
        );
        assert!(!out.contains("EXPUNGE"));
    }

    #[test]
    fn deleting_in_trash_expunges_by_uid_and_needs_uidplus() {
        let mut c = ImapClient::new(scripted(&format!(
            "* OK ready\r\n{SEL}A1 OK selected\r\n{LIST}A2 OK list\r\n* CAPABILITY IMAP4rev1 UIDPLUS\r\nA3 OK caps\r\nA4 OK stored\r\nA5 OK expunged\r\n"
        )))
        .unwrap();
        c.apply_change("[Gmail]/Kosz", ChangeAction::Trash, &[4])
            .unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(
            out.ends_with("A4 UID STORE 4 +FLAGS.SILENT (\\Deleted)\r\nA5 UID EXPUNGE 4\r\n"),
            "{out}"
        );

        // No UIDPLUS: a bare EXPUNGE could remove other messages, so nothing is sent.
        let mut c = ImapClient::new(scripted(&format!(
            "* OK ready\r\n{SEL}A1 OK selected\r\n* CAPABILITY IMAP4rev1\r\nA2 OK caps\r\n"
        )))
        .unwrap();
        assert!(c.apply_change("INBOX", ChangeAction::Delete, &[4]).is_err());
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(!out.contains("STORE") && !out.contains("EXPUNGE"), "{out}");
    }

    #[test]
    fn flag_changes_use_silent_store() {
        let mut c = ImapClient::new(scripted(&format!(
            "* OK ready\r\n{SEL}A1 OK selected\r\nA2 OK\r\nA3 OK\r\n"
        )))
        .unwrap();
        c.apply_change("INBOX", ChangeAction::Unseen, &[3]).unwrap();
        c.apply_change("INBOX", ChangeAction::Flag, &[3, 5])
            .unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.ends_with(
            "A2 UID STORE 3 -FLAGS.SILENT (\\Seen)\r\nA3 UID STORE 3,5 +FLAGS.SILENT (\\Flagged)\r\n"
        ));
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
                uid_next: 9,
                exists: Some(3),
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
    fn standard_imap_detects_conditional_write_conflicts() {
        let script = concat!(
            "* OK ready\r\n",
            "A1 OK logged in\r\n",
            "* CAPABILITY IMAP4rev1 CONDSTORE\r\nA2 OK capabilities\r\n",
            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\nA3 OK listed\r\n",
            "* OK [UIDVALIDITY 55] v\r\n* OK [UIDNEXT 8] n\r\n",
            "* OK [HIGHESTMODSEQ 123] modseq\r\nA4 OK [READ-WRITE] selected\r\n",
            "* 1 FETCH (UID 7 FLAGS (\\Seen) MODSEQ (123))\r\nA5 OK fetched\r\n",
            "A6 OK [MODIFIED 7] changed\r\n",
            "* 1 FETCH (UID 7 FLAGS (\\Seen \\Flagged) MODSEQ (125))\r\nA7 OK stored\r\n"
        );
        let mut client = ImapClient::new(scripted(script)).unwrap();
        client
            .authenticate_password("user@example.org", "fake\"password")
            .unwrap();
        assert!(client
            .capabilities()
            .unwrap()
            .contains(&"CONDSTORE".to_string()));
        assert_eq!(client.standard_folders().unwrap()[0].name, "INBOX");
        let (_, writable) = client.select_standard("INBOX", true).unwrap();
        assert!(writable);
        let messages = client.fetch_standard(7, 7, false).unwrap();
        assert_eq!(messages[0].modseq, Some(123));
        assert!(messages[0].seen);
        assert_eq!(
            client
                .store_flag_conditional(7, 123, ConditionalFlag::Seen, false)
                .unwrap(),
            StoreResult::Conflict
        );
        assert_eq!(
            client
                .store_flag_conditional(7, 124, ConditionalFlag::Starred, true)
                .unwrap(),
            StoreResult::Applied
        );
        let commands = String::from_utf8(client.stream.output).unwrap();
        assert!(commands.contains("LOGIN \"user@example.org\" \"fake\\\"password\""));
        assert!(commands.contains("UID STORE 7 (UNCHANGEDSINCE 123) -FLAGS (\\Seen)"));
    }

    #[test]
    fn standard_imap_never_writes_without_condstore() {
        let script = concat!(
            "* OK ready\r\n",
            "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 3] n\r\n",
            "* OK [NOMODSEQ] unsupported\r\nA1 OK [READ-WRITE] selected\r\n"
        );
        let mut client = ImapClient::new(scripted(script)).unwrap();
        let (_, writable) = client.select_standard("INBOX", true).unwrap();
        assert!(!writable);
        assert!(client
            .store_flag_conditional(1, 1, ConditionalFlag::Seen, true)
            .is_err());
        assert!(!String::from_utf8(client.stream.output)
            .unwrap()
            .contains("UID STORE"));
        let mut client = ImapClient::new(scripted(concat!(
            "* OK ready\r\n",
            "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 3] n\r\n",
            "A1 OK [READ-ONLY] examined\r\n"
        )))
        .unwrap();
        assert!(!client.select_standard("INBOX", false).unwrap().1);
        assert!(client.mark_seen("INBOX", &[1]).is_err());
        let commands = String::from_utf8(client.stream.output).unwrap();
        assert!(commands.contains("EXAMINE \"INBOX\""));
        assert!(!commands.contains("UID STORE"));
        let mut client = ImapClient::new(scripted("* OK ready\r\n")).unwrap();
        assert!(client
            .authenticate_password("bad\r\nNOOP", "secret")
            .is_err());
        assert!(client.stream.output.is_empty());
    }

    #[test]
    fn conditional_store_does_not_claim_success_for_an_expunged_uid() {
        let script = concat!(
            "* OK ready\r\n",
            "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 3] n\r\n",
            "* OK [HIGHESTMODSEQ 10] m\r\nA1 OK [READ-WRITE] selected\r\n",
            "A2 OK stored\r\n"
        );
        let mut client = ImapClient::new(scripted(script)).unwrap();
        assert!(client.select_standard("INBOX", true).unwrap().1);
        assert!(client
            .store_flag_conditional(1, 10, ConditionalFlag::Seen, true)
            .is_err());
    }

    #[test]
    fn standard_fetch_rejects_missing_flags_and_invalid_modseq() {
        let script = concat!(
            "* OK ready\r\n",
            "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 3] n\r\n",
            "* OK [HIGHESTMODSEQ 10] m\r\nA1 OK [READ-WRITE] selected\r\n",
            "* 1 FETCH (UID 1 MODSEQ (10))\r\nA2 OK fetched\r\n",
            "* 1 FETCH (UID 1 FLAGS () MODSEQ (0))\r\nA3 OK fetched\r\n"
        );
        let mut client = ImapClient::new(scripted(script)).unwrap();
        assert!(client.select_standard("INBOX", true).unwrap().1);
        assert!(client.fetch_standard(1, 1, false).is_err());
        assert!(client.fetch_standard(1, 1, false).is_err());
    }

    #[test]
    fn standard_selection_requires_explicit_read_write_confirmation() {
        let script = concat!(
            "* OK ready\r\n",
            "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 3] n\r\n",
            "* OK [HIGHESTMODSEQ 10] m\r\nA1 OK selected\r\n"
        );
        let mut client = ImapClient::new(scripted(script)).unwrap();
        assert!(!client.select_standard("INBOX", true).unwrap().1);
        assert!(client
            .store_flag_conditional(1, 10, ConditionalFlag::Seen, true)
            .is_err());
    }

    #[test]
    fn standard_imap_exchanges_conditional_store_with_emulated_server() {
        use std::io::{BufRead, BufReader};
        use std::net::{TcpListener, TcpStream};
        use std::thread;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            socket.write_all(b"* OK test server\r\n").unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            for (expected, response) in [
                ("A1 LOGIN \"user\" \"example-password\"\r\n", "A1 OK logged in\r\n"),
                ("A2 CAPABILITY\r\n", "* CAPABILITY IMAP4rev1 CONDSTORE\r\nA2 OK capabilities\r\n"),
                ("A3 SELECT \"INBOX\" (CONDSTORE)\r\n", "* OK [UIDVALIDITY 7] valid\r\n* OK [UIDNEXT 3] next\r\n* OK [HIGHESTMODSEQ 10] modseq\r\nA3 OK [READ-WRITE] selected\r\n"),
                ("A4 UID FETCH 1:1 (UID FLAGS MODSEQ)\r\n", "* 1 FETCH (UID 1 FLAGS () MODSEQ (10))\r\nA4 OK fetched\r\n"),
                ("A5 UID STORE 1 (UNCHANGEDSINCE 10) +FLAGS (\\Seen)\r\n", "A5 OK [MODIFIED 1] conflict\r\n"),
            ] {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, expected);
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        let stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut client = ImapClient::new(stream).unwrap();
        client
            .authenticate_password("user", "example-password")
            .unwrap();
        assert!(client
            .capabilities()
            .unwrap()
            .iter()
            .any(|c| c == "CONDSTORE"));
        assert!(client.select_standard("INBOX", true).unwrap().1);
        assert_eq!(
            client.fetch_standard(1, 1, false).unwrap()[0].modseq,
            Some(10)
        );
        assert_eq!(
            client
                .store_flag_conditional(1, 10, ConditionalFlag::Seen, true)
                .unwrap(),
            StoreResult::Conflict
        );
        server.join().unwrap();
    }

    #[test]
    fn sync_through_imap_client_into_store() {
        let m1 = mail("a@klient.pl", "Pierwsza", "Cześć, to treść.");
        let m2 = mail("b@klient.pl", "Druga", "Zażółć gęślą jaźń");
        let script = format!(
            "* OK ready\r\n\
             * 2 EXISTS\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 8] n\r\nA1 OK selected\r\n\
             * 2 FETCH (UID 7 RFC822.SIZE 90)\r\n* 1 FETCH (UID 3 RFC822.SIZE 80)\r\nA2 OK sizes\r\n\
             {f2}{f1}A3 OK fetch done\r\nA4 OK nothing older\r\n",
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
                "A2 UID FETCH 1:7 (UID RFC822.SIZE)\r\nA3 UID FETCH 3:7 (UID FLAGS X-GM-MSGID X-GM-THRID X-GM-LABELS BODY.PEEK[])"
            ),
            "{out}"
        );
    }

    #[test]
    fn bodies_are_asked_for_in_limited_portions() {
        let m = mail("a@klient.pl", "T", "x");
        let sel = "* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 500] n\r\nA1 OK\r\n";
        let body = |uid| fetch_line(1, uid, "", "", &m);
        // Nothing in 1:200; then 3 MB + 2 MB is over the limit, so only the first is fetched.
        let script = format!(
            "* OK ready\r\n{sel}A2 OK\r\n\
             * 2 FETCH (UID 300 RFC822.SIZE 2000000)\r\n* 1 FETCH (UID 250 RFC822.SIZE 3000000)\r\nA3 OK\r\n\
             {}A4 OK\r\n\
             * 1 FETCH (UID 300 RFC822.SIZE 99000000)\r\n* 2 FETCH (UID 301 RFC822.SIZE 1)\r\nA5 OK\r\n\
             {}A6 OK\r\n",
            body(250),
            body(300)
        );
        let mut c = ImapClient::new(scripted(&script)).unwrap();
        assert_eq!(c.fetch_after("X", 0, 200).unwrap()[0].meta.uid, 250);
        // One message over the limit is fetched alone.
        assert_eq!(c.fetch_after("X", 250, 200).unwrap()[0].meta.uid, 300);
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        for sent in [
            "A2 UID FETCH 1:200 (UID RFC822.SIZE)",
            "A3 UID FETCH 201:400 (UID RFC822.SIZE)",
            "A4 UID FETCH 250:250 (UID FLAGS",
            "A6 UID FETCH 300:300 (UID FLAGS",
        ] {
            assert!(out.contains(sent), "{sent}: {out}");
        }

        let sizes: String = (1..=80)
            .map(|u| format!("* {u} FETCH (UID {u} RFC822.SIZE 10)\r\n"))
            .collect();
        let script = format!("* OK ready\r\n{sel}{sizes}A2 OK\r\n{}A3 OK\r\n", body(1));
        let mut c = ImapClient::new(scripted(&script)).unwrap();
        c.fetch_after("X", 0, 200).unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.contains("A3 UID FETCH 1:50 (UID FLAGS"), "{out}");
    }

    #[test]
    fn the_newest_bodies_are_asked_for_first() {
        let m = mail("a@klient.pl", "T", "x");
        // 401:500 is empty, so the next look goes further down; 2 MB + 3 MB is over the limit.
        let script = format!(
            "* OK ready\r\n* OK [UIDVALIDITY 5] v\r\n* OK [UIDNEXT 501] n\r\nA1 OK\r\nA2 OK\r\n\
             * 1 FETCH (UID 250 RFC822.SIZE 3000000)\r\n* 2 FETCH (UID 300 RFC822.SIZE 2000000)\r\nA3 OK\r\n\
             {}A4 OK\r\nA5 OK\r\n",
            fetch_line(2, 300, "", "", &m)
        );
        let mut c = ImapClient::new(scripted(&script)).unwrap();
        let got = c.fetch_newest("X", 10, 500, 100).unwrap();
        assert_eq!((got.len(), got[0].meta.uid), (1, 300));
        assert!(c.fetch_newest("X", 10, 20, 100).unwrap().is_empty());
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        for sent in [
            "A2 UID FETCH 401:500 (UID RFC822.SIZE)",
            "A3 UID FETCH 11:400 (UID RFC822.SIZE)",
            "A4 UID FETCH 300:300 (UID FLAGS",
            "A5 UID FETCH 11:20 (UID RFC822.SIZE)",
        ] {
            assert!(out.contains(sent), "{sent}: {out}");
        }
    }

    #[test]
    fn special_folders_are_known_by_name_when_the_server_does_not_say() {
        let labels = |list: &str| {
            let mut c =
                ImapClient::new(scripted(&format!("* OK ready\r\n{list}A1 OK\r\n"))).unwrap();
            c.plain_mode();
            let folders = c.list_folders().unwrap();
            folders.into_iter().map(|f| f.label).collect::<Vec<_>>()
        };
        assert_eq!(
            labels(
                "* LIST () \".\" INBOX\r\n* LIST () \".\" INBOX.Sent\r\n\
                 * LIST () \".\" \"INBOX.Elementy usuni&ARk-te\"\r\n* LIST () \".\" INBOX.Klient.Sent\r\n"
            ),
            ["INBOX", "SENT", "TRASH", "INBOX.Klient.Sent"]
        );
        // What the server says goes first.
        assert_eq!(
            labels("* LIST () \"/\" Sent\r\n* LIST (\\Sent) \"/\" Poczta\r\n"),
            ["Sent", "SENT"]
        );
    }

    #[test]
    fn a_missing_sent_folder_is_created_where_the_server_allows() {
        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n* LIST () \".\" INBOX\r\nA1 OK\r\nA2 NO prefix INBOX. needed\r\n\
             A3 OK\r\nA4 OK\r\n",
        ))
        .unwrap();
        c.plain_mode();
        assert_eq!(c.sent_folder().unwrap(), "INBOX.Sent");
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.contains("A3 CREATE \"INBOX.Sent\"\r\n"), "{out}");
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
             * 1 FETCH (UID 4 RFC822.SIZE 90)\r\nA4 OK sizes\r\n\
             {f1}A5 OK fetched\r\nA6 OK nothing older\r\n\
             * OK [UIDVALIDITY 3] v\r\n* OK [UIDNEXT 2] n\r\nA7 OK selected\r\n\
             * 1 FETCH (UID 1 RFC822.SIZE 90)\r\nA8 OK sizes\r\n\
             {f2}A9 OK fetched\r\n",
        );
        let mut client = ImapClient::new(scripted(&script)).unwrap();
        client.plain_mode();
        client
            .authenticate_password("jan@firma.pl", "ha\"sło")
            .unwrap();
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
            out.contains("A3 SELECT \"INBOX\"\r\nA4 UID FETCH 1:4 (UID RFC822.SIZE)\r\nA5 UID FETCH 4:4 (UID FLAGS BODY.PEEK[])"),
            "{out}"
        );
        assert!(out.contains("A7 SELECT \"Wys&AUI-ane\""), "{out}");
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
    }

    #[test]
    fn synthetic_ids_differ_by_folder_and_stay_positive() {
        let a = synthetic_msgid("INBOX", 7);
        assert_eq!(a, synthetic_msgid("INBOX", 7));
        assert_ne!(a, synthetic_msgid("Sent", 7));
        assert!((a as i64) > 0 && a & 0xffff_ffff == 7);
    }

    #[test]
    fn gmail_labels_are_stored_encoded_and_created_when_missing() {
        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n\
             * LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
             * LIST (\\All \\HasNoChildren) \"/\" \"[Gmail]/All Mail\"\r\n\
             * LIST (\\HasNoChildren) \"/\" \"Klienci\"\r\n\
             A1 OK\r\nA2 OK created\r\nA3 OK\r\n\
             * OK [UIDVALIDITY 1] v\r\n* OK [UIDNEXT 9] n\r\nA4 OK\r\nA5 OK\r\nA6 OK\r\n",
        ))
        .unwrap();
        c.change_label("[Gmail]/All Mail", true, "Łódź", &[3, 5])
            .unwrap();
        c.change_label("[Gmail]/All Mail", false, "INBOX", &[3])
            .unwrap();
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.contains("A2 CREATE \"&AUEA8w-d&AXo-\"\r\n"), "{out}");
        assert!(
            out.contains("A5 UID STORE 3,5 +X-GM-LABELS.SILENT (\"&AUEA8w-d&AXo-\")\r\n"),
            "{out}"
        );
        assert!(
            out.ends_with("A6 UID STORE 3 -X-GM-LABELS.SILENT (\\Inbox)\r\n"),
            "{out}"
        );
    }

    #[test]
    fn move_reads_copyuid_and_only_empty_folders_are_deleted() {
        let mut c = ImapClient::new(scripted(
            "* OK ready\r\n\
             * LIST (\\HasNoChildren) \".\" INBOX\r\n\
             * LIST (\\HasNoChildren) \".\" Faktury\r\nA1 OK\r\n\
             * OK [UIDVALIDITY 1] v\r\n* OK [UIDNEXT 9] n\r\nA2 OK\r\n\
             * CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\nA3 OK\r\n\
             * OK [COPYUID 44 3:4,8 101:103] moved\r\nA4 OK\r\n\
             * 2 EXISTS\r\n* OK [UIDVALIDITY 1] v\r\n* OK [UIDNEXT 9] n\r\nA5 OK\r\n",
        ))
        .unwrap();
        c.plain_mode();
        let m = c.move_to("INBOX", "Faktury", &[3, 4, 8]).unwrap();
        assert_eq!(
            m,
            Moved {
                folder: "Faktury".into(),
                uidvalidity: 44,
                uids: vec![(3, 101), (4, 102), (8, 103)]
            }
        );
        assert_eq!(c.delimiter(), ".");
        assert!(c.delete_folder("Faktury").is_err());
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(out.contains("A4 UID MOVE 3,4,8 \"Faktury\"\r\n"), "{out}");
        assert!(!out.contains("DELETE"), "{out}");
    }
}
