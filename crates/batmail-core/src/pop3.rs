//! POP3 (RFC 1939) for accounts that offer no IMAP. Mail is always left on the server: BatMail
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
use std::io::{Read, Write};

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
        let mut raw = Vec::new();
        for line in self.multi(&format!("RETR {n}"))? {
            raw.extend_from_slice(&line);
            raw.extend_from_slice(b"\r\n");
        }
        Ok(raw)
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
}

/// One POP3 session: carries out deletions the user asked for, downloads new messages (left on
/// the server) and quits. Deletions count only after the server accepted `QUIT`.
pub fn sync_pop3<S: Read + Write>(
    store: &mut Store,
    client: &mut Pop3Client<S>,
    account_id: i64,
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
    for (n, uidl) in &list {
        if known.contains(uidl) || deleting.contains(uidl) {
            continue;
        }
        let gm_msgid = pop3_msgid(uidl);
        if store.is_deleted_here(account_id, gm_msgid)? {
            store.pop3_remember(account_id, uidl, gm_msgid)?;
            continue;
        }
        let raw = client.retr(*n)?;
        match parse_message(&raw) {
            Ok(parsed) => {
                let meta = GmailMeta {
                    uid: 0,
                    gm_msgid,
                    gm_thrid: header_thread_id(&parsed, gm_msgid),
                    labels: vec!["INBOX".into()],
                    seen: false,
                    starred: false,
                };
                if let Upserted::Inserted(_) =
                    store.upsert_message(account_id, folder_id, &meta, &parsed)?
                {
                    report.added += 1;
                }
            }
            Err(_) => report.skipped_unparsable += 1,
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
        let r = sync_pop3(&mut store, &mut c, acc).unwrap();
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
        assert_eq!(sync_pop3(&mut store, &mut c, acc).unwrap().added, 0);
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
        sync_pop3(&mut store, &mut c, acc).unwrap();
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
        assert!(sync_pop3(&mut store, &mut c, acc).is_err());
        assert_eq!(store.pending_server_changes(acc, None).unwrap().len(), 1);

        let mut c = Pop3Client::new(scripted(
            "+OK\r\n+OK\r\n1 uid-a\r\n2 uid-b\r\n.\r\n+OK marked\r\n+OK bye\r\n",
        ))
        .unwrap();
        let r = sync_pop3(&mut store, &mut c, acc).unwrap();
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
    fn local_delete_is_not_downloaded_again_and_flags_stay_local() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("jan@wp.pl", "").unwrap();
        let a = mail("a@x", "Raz");
        let mut c = Pop3Client::new(scripted(&format!(
            "+OK\r\n+OK\r\n1 uid-a\r\n.\r\n+OK\r\n{}.\r\n+OK\r\n",
            stuffed(&a)
        )))
        .unwrap();
        sync_pop3(&mut store, &mut c, acc).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        let loc = store.message_location(acc, id).unwrap().unwrap();
        assert!(crate::changes::check_action(&loc, ChangeAction::Seen).is_err());
        store.delete_local_message(acc, id).unwrap();
        let mut c = Pop3Client::new(scripted("+OK\r\n+OK\r\n1 uid-a\r\n.\r\n+OK\r\n")).unwrap();
        assert_eq!(sync_pop3(&mut store, &mut c, acc).unwrap().added, 0);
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
