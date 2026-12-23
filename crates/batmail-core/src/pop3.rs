//! POP3 (RFC 1939) for accounts that offer no IMAP. Mail is always left on the server: StormBox
//! remembers each downloaded UIDL and fetches only new ones. `DELE` is sent only for messages the
//! user explicitly chose to delete from the server, and takes effect at `QUIT`.

use crate::{
    changes::POP3_FOLDER,
    imap::{tcp_connect, tls_over, Security, TlsStream},
    parse::parse_message,
    store::{GmailMeta, Store, Upserted},
    sync::header_thread_id,
    Error, Result,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Read, Write},
};

fn err(msg: impl Into<String>) -> Error {
    Error::Server(msg.into())
}

/// Largest single message accepted (the same order as Gmail's limit with attachments).
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

pub struct Pop3Client<S: Read + Write> {
    stream: S,
}

fn read_line_from<S: Read>(stream: &mut S) -> Result<Vec<u8>> {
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
    line.truncate(line.len() - 2);
    Ok(line)
}

fn joined(lines: Vec<Vec<u8>>) -> Vec<u8> {
    let mut raw = Vec::new();
    for line in lines {
        raw.extend_from_slice(&line);
        raw.extend_from_slice(b"\r\n");
    }
    raw
}

fn status(line: &[u8], what: &str) -> Result<String> {
    let text = String::from_utf8_lossy(line).to_string();
    if let Some(rest) = text.strip_prefix("+OK") {
        Ok(rest.trim().to_string())
    } else {
        Err(err(format!("{what}: {}", text.trim())))
    }
}

impl<S: Read + Write> Pop3Client<S> {
    /// Reads the `+OK` greeting.
    pub fn new(mut stream: S) -> Result<Self> {
        let greeting = read_line_from(&mut stream)?;
        status(&greeting, "greeting")?;
        Ok(Self { stream })
    }

    fn without_greeting(stream: S) -> Self {
        Self { stream }
    }

    fn send(&mut self, cmd: &str) -> Result<()> {
        self.stream
            .write_all(format!("{cmd}\r\n").as_bytes())
            .and_then(|_| self.stream.flush())
            .map_err(|e| err(format!("write: {e}")))
    }

    /// One-line command.
    fn simple(&mut self, cmd: &str) -> Result<String> {
        self.send(cmd)?;
        let line = read_line_from(&mut self.stream)?;
        status(&line, cmd.split(' ').next().unwrap_or(cmd))
    }

    /// Multi-line command: lines up to the lone `.`, with dot-stuffing removed.
    fn multi(&mut self, cmd: &str) -> Result<Vec<Vec<u8>>> {
        self.simple(cmd)?;
        self.body()
    }

    fn body(&mut self) -> Result<Vec<Vec<u8>>> {
        let mut lines = Vec::new();
        let mut size = 0usize;
        loop {
            let line = read_line_from(&mut self.stream)?;
            if line == b"." {
                return Ok(lines);
            }
            size += line.len() + 2;
            if size > MAX_MESSAGE {
                return Err(err("message too large"));
            }
            lines.push(match line.strip_prefix(b".") {
                Some(rest) => rest.to_vec(),
                None => line,
            });
        }
    }

    /// USER/PASS, only ever over TLS.
    pub fn login(&mut self, user: &str, password: &str) -> Result<()> {
        if [user, password]
            .iter()
            .any(|s| s.contains(['\r', '\n', '\0']))
        {
            return Err(err("invalid character in POP3 credentials"));
        }
        self.simple(&format!("USER {user}"))?;
        self.simple(&format!("PASS {password}")).map(|_| ())
    }

    /// `(message number, UIDL)` of every message in the maildrop.
    pub fn uidl(&mut self) -> Result<Vec<(u32, String)>> {
        let mut out = Vec::new();
        for line in self.multi("UIDL")? {
            let text = String::from_utf8_lossy(&line);
            let mut w = text.split_ascii_whitespace();
            let (Some(n), Some(id)) = (w.next().and_then(|n| n.parse().ok()), w.next()) else {
                return Err(err("malformed UIDL response"));
            };
            out.push((n, id.to_string()));
        }
        Ok(out)
    }

    /// Whole message. RETR does not change anything on the server.
    pub fn retr(&mut self, n: u32) -> Result<Vec<u8>> {
        Ok(joined(self.multi(&format!("RETR {n}"))?))
    }

    /// `(message number, size in bytes)` of every message.
    pub fn list(&mut self) -> Result<Vec<(u32, u64)>> {
        self.multi("LIST")?
            .iter()
            .map(|line| {
                let text = String::from_utf8_lossy(line);
                let mut w = text.split_ascii_whitespace().map(str::parse::<u64>);
                match (w.next(), w.next()) {
                    (Some(Ok(n)), Some(Ok(size))) if n <= u32::MAX as u64 => Ok((n as u32, size)),
                    _ => Err(err("malformed LIST response")),
                }
            })
            .collect()
    }

    /// The header and the first `lines` lines of the body. `None` when the server lacks `TOP`
    /// (it is optional in RFC 1939).
    pub fn top(&mut self, n: u32, lines: u32) -> Result<Option<Vec<u8>>> {
        self.send(&format!("TOP {n} {lines}"))?;
        let first = read_line_from(&mut self.stream)?;
        if status(&first, "TOP").is_err() {
            return Ok(None);
        }
        Ok(Some(joined(self.body()?)))
    }

    /// Marks a message for deletion; the server deletes it at `QUIT`.
    fn dele(&mut self, n: u32) -> Result<()> {
        self.simple(&format!("DELE {n}")).map(|_| ())
    }

    /// Ends the session; only now are `DELE`s carried out.
    pub fn quit(&mut self) -> Result<()> {
        self.simple("QUIT").map(|_| ())
    }
}

/// Plain connection upgraded with STLS (usually port 110).
fn stls_handshake<S: Read + Write>(stream: &mut S) -> Result<()> {
    status(&read_line_from(stream)?, "greeting")?;
    stream
        .write_all(b"STLS\r\n")
        .and_then(|_| stream.flush())
        .map_err(|e| err(format!("write: {e}")))?;
    status(&read_line_from(stream)?, "STLS").map(|_| ())
}

/// Logs in to a POP3 server over TLS (995) or STLS (110). Certificates are always verified.
pub fn connect(
    host: &str,
    port: u16,
    security: Security,
    user: &str,
    password: &str,
) -> Result<Pop3Client<TlsStream>> {
    let mut c = match security {
        Security::Tls => Pop3Client::new(tls_over(host, tcp_connect(host, port)?)?)?,
        Security::Starttls => {
            let mut tcp = tcp_connect(host, port)?;
            stls_handshake(&mut tcp)?;
            Pop3Client::without_greeting(tls_over(host, tcp)?)
        }
    };
    c.login(user, password)?;
    Ok(c)
}

/// Stable local id of a POP3 message (FNV-1a of its UIDL), positive as i64.
pub fn pop3_msgid(uidl: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in "pop3:".bytes().chain(uidl.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & 0x7fff_ffff_ffff_ffff).max(1)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pop3Report {
    pub added: u32,
    pub skipped_unparsable: u32,
    /// Messages deleted from the server at the user's request.
    pub deleted: u32,
    /// New messages over the size limit, left for the dispatcher.
    pub too_big: u32,
}

/// Stores one downloaded message: `Some(true)` when it is new here, `None` when it cannot be
/// read as mail.
fn store_message(
    store: &mut Store,
    account_id: i64,
    folder_id: i64,
    uidl: &str,
    raw: &[u8],
) -> Result<Option<bool>> {
    let gm_msgid = pop3_msgid(uidl);
    let Ok(parsed) = parse_message(raw) else {
        return Ok(None);
    };
    let meta = GmailMeta {
        uid: 0,
        gm_msgid,
        gm_thrid: header_thread_id(&parsed, gm_msgid),
        labels: vec!["INBOX".into()],
        seen: false,
        starred: false,
    };
    let done = store.upsert_message(account_id, folder_id, &meta, &parsed)?;
    Ok(Some(matches!(done, Upserted::Inserted(_))))
}

/// One POP3 session: carries out deletions the user asked for, downloads new messages (left on
/// the server) and quits. Deletions count only after the server accepted `QUIT`. New messages
/// over `max_bytes` stay on the server only, for the dispatcher.
pub fn sync_pop3<S: Read + Write>(
    store: &mut Store,
    client: &mut Pop3Client<S>,
    account_id: i64,
    max_bytes: Option<u64>,
) -> Result<Pop3Report> {
    let folder_id = store.ensure_folder(account_id, POP3_FOLDER)?;
    let mut report = Pop3Report::default();
    let list = client.uidl()?;

    let requested: Vec<_> = store
        .pending_server_changes(account_id, Some(POP3_FOLDER))?
        .into_iter()
        .filter(|c| c.action.removes())
        .collect();
    let mut deleting = std::collections::HashSet::new();
    let mut done = Vec::new();
    for c in &requested {
        let uidl = store.pop3_uidl_of(account_id, c.gm_msgid)?;
        // Not on the server any more: nothing to delete there.
        if let Some((n, u)) = uidl.and_then(|u| list.iter().find(|(_, x)| *x == u).cloned()) {
            if let Err(e) = client.dele(n) {
                let ids: Vec<i64> = requested.iter().map(|c| c.id).collect();
                store.fail_server_changes(&ids, &e.to_string())?;
                return Err(e);
            }
            deleting.insert(u);
        }
        done.push((c.id, c.gm_msgid));
    }

    let known = store.pop3_known_uidls(account_id)?;
    let any_new = list.iter().any(|(_, u)| !known.contains(u));
    let sizes: HashMap<u32, u64> = match max_bytes {
        Some(_) if any_new => client.list()?.into_iter().collect(),
        _ => HashMap::new(),
    };
    for (n, uidl) in &list {
        if known.contains(uidl) || deleting.contains(uidl) {
            continue;
        }
        let gm_msgid = pop3_msgid(uidl);
        if store.is_deleted_here(account_id, gm_msgid)? {
            store.pop3_remember(account_id, uidl, gm_msgid)?;
            continue;
        }
        if max_bytes.is_some_and(|max| sizes.get(n).is_some_and(|size| *size > max)) {
            report.too_big += 1;
            continue;
        }
        let raw = client.retr(*n)?;
        match store_message(store, account_id, folder_id, uidl, &raw)? {
            Some(true) => report.added += 1,
            Some(false) => {}
            None => report.skipped_unparsable += 1,
        }
        store.pop3_remember(account_id, uidl, gm_msgid)?;
    }

    match client.quit() {
        Ok(()) => {
            store.finish_server_changes(&done.iter().map(|(id, _)| *id).collect::<Vec<_>>())?;
            for (_, gm) in &done {
                store.delete_by_msgid(account_id, *gm)?;
            }
            report.deleted = deleting.len() as u32;
            Ok(report)
        }
        Err(e) => {
            let ids: Vec<i64> = done.iter().map(|(id, _)| *id).collect();
            store.fail_server_changes(&ids, &e.to_string())?;
            Err(e)
        }
    }
}

// ---------- the dispatcher: choosing message by message what happens on the server ----------

/// What this computer knows about a message on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Here {
    /// Not downloaded yet; the next mail check takes it (unless it is over the size limit).
    New,
    Downloaded,
    /// Deleted here or marked not to be downloaded.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteMessage {
    pub uidl: String,
    pub size: u64,
    pub from_name: String,
    pub from_email: String,
    /// Empty together with the sender when the header was not read.
    pub subject: String,
    pub date_ts: i64,
    pub here: Here,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wish {
    Download,
    Delete,
    /// Deleted from the server only after it was stored here.
    DownloadDelete,
    /// Leave it on the server and never download it by itself.
    Skip,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Order {
    pub uidl: String,
    pub wish: Wish,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Dispatched {
    pub downloaded: u32,
    pub deleted: u32,
    pub skipped: u32,
    /// Gone from the server in the meantime.
    pub missing: u32,
    /// Could not be read as mail; such a message is never deleted.
    pub unreadable: u32,
}

/// Each header is a separate question to the server, so a full mailbox shows only the newest.
const MAX_HEADERS: usize = 500;

/// Everything on the server, newest first. Nothing is downloaded, marked or deleted.
pub fn list_remote<S: Read + Write>(
    store: &Store,
    client: &mut Pop3Client<S>,
    account_id: i64,
) -> Result<Vec<RemoteMessage>> {
    let sizes: HashMap<u32, u64> = client.list()?.into_iter().collect();
    let known = store.pop3_known_uidls(account_id)?;
    let (mut headers, mut has_top) = (0, true);
    let mut out = Vec::new();
    for (n, uidl) in client.uidl()?.into_iter().rev() {
        let mut m = RemoteMessage {
            size: sizes.get(&n).copied().unwrap_or(0),
            from_name: String::new(),
            from_email: String::new(),
            subject: String::new(),
            date_ts: 0,
            here: if known.contains(&uidl) {
                Here::Skipped
            } else {
                Here::New
            },
            uidl,
        };
        let local = store.pop3_local(account_id, pop3_msgid(&m.uidl))?;
        if let Some((from_name, from_email, subject, date_ts)) = local {
            m.here = Here::Downloaded;
            (m.from_name, m.from_email, m.subject, m.date_ts) =
                (from_name, from_email, subject, date_ts);
        } else if has_top && headers < MAX_HEADERS {
            headers += 1;
            match client.top(n, 0)? {
                None => has_top = false,
                Some(raw) => {
                    if let Ok(p) = parse_message(&raw) {
                        (m.from_name, m.from_email, m.subject, m.date_ts) =
                            (p.from_name, p.from_email, p.subject, p.date_ts);
                    }
                }
            }
        }
        out.push(m);
    }
    client.quit()?;
    Ok(out)
}

/// Header and the beginning of one message as readable text; `None` when it is gone or the
/// server cannot show a part of a message.
pub fn peek<S: Read + Write>(client: &mut Pop3Client<S>, uidl: &str) -> Result<Option<String>> {
    let number = client.uidl()?.into_iter().find(|(_, u)| u == uidl);
    let raw = match number {
        Some((n, _)) => client.top(n, 60)?,
        None => None,
    };
    client.quit()?;
    Ok(raw
        .and_then(|r| parse_message(&r).ok())
        .map(|p| p.body_text))
}

/// Carries out the user's choices in one session. Deletions happen only when the server accepts
/// `QUIT`; local copies always stay.
pub fn dispatch<S: Read + Write>(
    store: &mut Store,
    client: &mut Pop3Client<S>,
    account_id: i64,
    orders: &[Order],
) -> Result<Dispatched> {
    let folder_id = store.ensure_folder(account_id, POP3_FOLDER)?;
    let numbers: HashMap<String, u32> = client.uidl()?.into_iter().map(|(n, u)| (u, n)).collect();
    let mut report = Dispatched::default();
    let mut deleting = 0;
    for o in orders {
        let Some(&n) = numbers.get(&o.uidl) else {
            report.missing += 1;
            continue;
        };
        let gm_msgid = pop3_msgid(&o.uidl);
        if matches!(o.wish, Wish::Download | Wish::DownloadDelete)
            && store.pop3_local(account_id, gm_msgid)?.is_none()
        {
            let raw = client.retr(n)?;
            if store_message(store, account_id, folder_id, &o.uidl, &raw)?.is_none() {
                report.unreadable += 1;
                continue;
            }
            store.pop3_wanted_again(account_id, gm_msgid)?;
            report.downloaded += 1;
        }
        if matches!(o.wish, Wish::Delete | Wish::DownloadDelete) {
            client.dele(n)?;
            deleting += 1;
        }
        report.skipped += u32::from(o.wish == Wish::Skip);
        store.pop3_remember(account_id, &o.uidl, gm_msgid)?;
    }
    client.quit()?;
    report.deleted = deleting;
    Ok(report)
}

type LocalHeader = (String, String, String, i64);

impl Store {
    /// Sender, subject and date of a downloaded POP3 message.
    fn pop3_local(&self, account_id: i64, gm_msgid: u64) -> Result<Option<LocalHeader>> {
        Ok(self
            .conn
            .query_row(
                "SELECT from_name, from_email, subject, date_ts FROM messages
                 WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, gm_msgid as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?)
    }

    /// A message deleted here was downloaded again on purpose.
    fn pop3_wanted_again(&self, account_id: i64, gm_msgid: u64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM deleted_messages WHERE account_id = ?1 AND gm_msgid = ?2",
            params![account_id, gm_msgid as i64],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::ChangeAction;
    use std::io::Cursor;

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
    fn mail(id: &str, subject: &str) -> String {
        format!("Message-ID: <{id}>\r\nFrom: Anna <anna@klient.pl>\r\nTo: jan@wp.pl\r\nSubject: {subject}\r\n\r\n.kropka na początku\r\ntreść\r\n")
    }
    fn stuffed(m: &str) -> String {
        m.replace("\r\n.", "\r\n..")
    }

    #[test]
    fn downloads_new_mail_once_and_never_deletes_on_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let (a, b) = (mail("a@x", "Pierwsza"), mail("b@x", "Druga"));
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK POP3 ready\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK\r\n{}.\r\n+OK\r\n{}.\r\n+OK bye\r\n",
            stuffed(&a),
            stuffed(&b)
        )))
        .unwrap();
        let r = sync_pop3(&mut store, &mut c, acc, None).unwrap();
        assert_eq!(r.added, 2);
        let out = String::from_utf8(c.stream.output.clone()).unwrap();
        assert_eq!(out, "UIDL\r\nRETR 1\r\nRETR 2\r\nQUIT\r\n");
        let msgs = store.list_messages(acc, "INBOX", None, 10).unwrap();
        assert_eq!(msgs.len(), 2);
        let full = store.get_message(acc, msgs[0].id).unwrap().unwrap();
        assert!(full.body_text.contains(".kropka"), "dot-stuffing removed");

        // Next session: both already known, nothing downloaded or deleted.
        let mut c = Pop3Client::new(scripted(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK bye\r\n",
        ))
        .unwrap();
        assert_eq!(sync_pop3(&mut store, &mut c, acc, None).unwrap().added, 0);
        assert_eq!(
            String::from_utf8(c.stream.output.clone()).unwrap(),
            "UIDL\r\nQUIT\r\n"
        );
    }

    #[test]
    fn deletes_from_the_server_only_what_the_user_chose() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let a = mail("a@x", "Do usunięcia");
        let b = mail("b@x", "Zostaje");
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK\r\n{}.\r\n+OK\r\n{}.\r\n+OK\r\n",
            stuffed(&a),
            stuffed(&b)
        )))
        .unwrap();
        sync_pop3(&mut store, &mut c, acc, None).unwrap();
        let id = store
            .list_messages(acc, "INBOX", None, 10)
            .unwrap()
            .into_iter()
            .find(|m| m.subject == "Do usunięcia")
            .unwrap()
            .id;
        assert!(store
            .queue_server_change(acc, id, ChangeAction::Delete)
            .unwrap());

        // QUIT refused: the deletion did not happen and stays queued.
        let mut c = Pop3Client::new(scripted(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK\r\n-ERR busy\r\n",
        ))
        .unwrap();
        assert!(sync_pop3(&mut store, &mut c, acc, None).is_err());
        assert_eq!(store.pending_server_changes(acc, None).unwrap().len(), 1);

        let mut c = Pop3Client::new(scripted(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK marked\r\n+OK bye\r\n",
        ))
        .unwrap();
        let r = sync_pop3(&mut store, &mut c, acc, None).unwrap();
        assert_eq!(r.deleted, 1);
        assert_eq!(
            String::from_utf8(c.stream.output.clone()).unwrap(),
            "UIDL\r\nDELE 1\r\nQUIT\r\n"
        );
        assert!(store.pending_server_changes(acc, None).unwrap().is_empty());
        let left = store.list_messages(acc, "INBOX", None, 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].subject, "Zostaje");
    }

    #[test]
    fn big_messages_wait_for_the_dispatcher() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let a = stuffed(&mail("a@x", "Mała"));
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK\r\n1 200\r\n2 9000000\r\n.\r\n+OK\r\n{a}.\r\n+OK\r\n"
        )))
        .unwrap();
        let r = sync_pop3(&mut store, &mut c, acc, Some(1_000_000)).unwrap();
        assert_eq!((r.added, r.too_big), (1, 1));

        // The list: what is here comes from the database, the rest from TOP.
        let head = "From: Ola <ola@x.pl>\r\nSubject: Du=?utf-8?q?=C5=BC?=a\r\n\r\n";
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 200\r\n2 9000000\r\n.\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK\r\n{head}.\r\n+OK\r\n"
        )))
        .unwrap();
        let l = list_remote(&store, &mut c, acc).unwrap();
        assert_eq!(
            String::from_utf8(c.stream.output.clone()).unwrap(),
            "LIST\r\nUIDL\r\nTOP 2 0\r\nQUIT\r\n"
        );
        assert_eq!(l[0].from_email, "ola@x.pl");
        assert_eq!((l[0].here, l[0].size), (Here::New, 9_000_000));
        assert_eq!(l[1].here, Here::Downloaded);
        assert_eq!(l[1].subject, "Mała");
    }

    #[test]
    fn the_dispatcher_does_only_what_was_chosen() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let order = |uidl: &str, wish| Order {
            uidl: uidl.into(),
            wish,
        };
        let a = stuffed(&mail("a@x", "Pobierz i usuń"));
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 a\r\n2 b\r\n3 c\r\n4 d\r\n.\r\n+OK\r\n{a}.\r\n+OK\r\n+OK\r\n+OK bye\r\n"
        )))
        .unwrap();
        let orders = [
            order("a", Wish::DownloadDelete),
            order("b", Wish::Delete),
            order("c", Wish::Skip),
            order("gone", Wish::Delete),
        ];
        let r = dispatch(&mut store, &mut c, acc, &orders).unwrap();
        assert_eq!(
            String::from_utf8(c.stream.output.clone()).unwrap(),
            "UIDL\r\nRETR 1\r\nDELE 1\r\nDELE 2\r\nQUIT\r\n"
        );
        assert_eq!(
            (r.downloaded, r.deleted, r.skipped, r.missing),
            (1, 2, 1, 1)
        );
        assert_eq!(store.message_count().unwrap(), 1);

        // "c" is not taken by an ordinary check; chosen by hand it is, also after a local delete.
        let mut c = Pop3Client::new(scripted("+OK\r\n+OK\r\n3 c\r\n.\r\n+OK\r\n")).unwrap();
        assert_eq!(sync_pop3(&mut store, &mut c, acc, None).unwrap().added, 0);
        for _ in 0..2 {
            let m = stuffed(&mail("c@x", "Jednak"));
            let mut c = Pop3Client::new(scripted(&format!(
                "+OK\r\n+OK\r\n3 c\r\n.\r\n+OK\r\n{m}.\r\n+OK\r\n"
            )))
            .unwrap();
            let r = dispatch(&mut store, &mut c, acc, &[order("c", Wish::Download)]).unwrap();
            assert_eq!(r.downloaded, 1);
            let l = store.list_messages(acc, "INBOX", None, 10).unwrap();
            let id = l.iter().find(|m| m.subject == "Jednak").unwrap().id;
            store.delete_local_message(acc, id).unwrap();
        }
    }

    #[test]
    fn a_message_that_was_not_stored_is_never_deleted() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        // The connection breaks while the message is being downloaded.
        let mut c = Pop3Client::new(scripted("+OK\r\n+OK\r\n1 a\r\n.\r\n+OK\r\nFrom: x")).unwrap();
        let orders = [Order {
            uidl: "a".into(),
            wish: Wish::DownloadDelete,
        }];
        assert!(dispatch(&mut store, &mut c, acc, &orders).is_err());
        let sent = String::from_utf8(c.stream.output.clone()).unwrap();
        assert!(!sent.contains("DELE") && !sent.contains("QUIT"));
        assert!(!store.pop3_known_uidls(acc).unwrap().contains("a"));
    }

    #[test]
    fn local_delete_is_not_downloaded_again_and_flags_stay_local() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let a = mail("a@x", "Raz");
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 uid-a\r\n.\r\n+OK\r\n{}.\r\n+OK\r\n",
            stuffed(&a)
        )))
        .unwrap();
        sync_pop3(&mut store, &mut c, acc, None).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        let loc = store.message_location(acc, id).unwrap().unwrap();
        assert!(crate::changes::check_action(&loc, ChangeAction::Seen).is_err());
        store.delete_local_message(acc, id).unwrap();
        let mut c = Pop3Client::new(scripted("+OK\r\n+OK\r\n1 uid-a\r\n.\r\n+OK\r\n")).unwrap();
        assert_eq!(sync_pop3(&mut store, &mut c, acc, None).unwrap().added, 0);
        assert_eq!(store.message_count().unwrap(), 0);
    }

    #[test]
    fn login_refuses_injected_lines_and_reports_errors() {
        let mut c = Pop3Client::new(scripted("+OK\r\n")).unwrap();
        assert!(c.login("jan\r\nDELE 1", "x").is_err());
        assert!(c.stream.output.is_empty());
        let mut c =
            Pop3Client::new(scripted("+OK\r\n+OK\r\n-ERR [AUTH] bad password\r\n")).unwrap();
        let e = c.login("jan@wp.pl", "zle").unwrap_err();
        assert!(e.to_string().contains("bad password"), "{e}");
        assert!(Pop3Client::new(scripted("-ERR go away\r\n")).is_err());
    }
}
