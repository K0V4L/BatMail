//! Sync engine: pulls new messages from a `MailServer` into the `Store`.
//! The transport (IMAP + XOAUTH2) implements `MailServer`; tests use an in-memory fake.

use crate::{
    parse::parse_message,
    store::{GmailMeta, Store, Upserted},
    Error, Result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderStatus {
    pub uidvalidity: u32,
    pub uid_next: u32,
}

#[derive(Debug, Clone)]
pub struct FetchedMessage {
    pub meta: GmailMeta,
    pub raw: Vec<u8>,
}

pub trait MailServer {
    fn select(&mut self, folder: &str) -> Result<FolderStatus>;
    /// Messages with `uid > after_uid`, oldest first, at most `limit`.
    fn fetch_after(
        &mut self,
        folder: &str,
        after_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>>;
    /// Current flags and labels of messages with `uid <= up_to_uid` (to pick up read/starred/label changes).
    fn fetch_state(&mut self, folder: &str, up_to_uid: u32) -> Result<Vec<GmailMeta>>;
    /// Adds `\Seen` to these messages on the server. Never deletes or moves anything.
    fn mark_seen(&mut self, _folder: &str, _uids: &[u32]) -> Result<()> {
        Ok(())
    }
}

/// What a sync may change on the server.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncOptions {
    /// Mark newly downloaded unread messages as read on the server (like Gmail's POP option
    /// "keep Gmail's copy and mark it as read"). Not applied to the first full download, so an
    /// existing unread backlog is left as it is.
    pub mark_seen_on_server: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub added: u32,
    pub refreshed: u32,
    pub skipped_unparsable: u32,
    pub uidvalidity_reset: bool,
    /// Messages marked read on the server by this sync.
    pub marked_seen: u32,
}

pub const BATCH: u32 = 200;

/// Thread of a message from a server without thread ids (plain IMAP): the first entry of
/// `References` (the thread's root), else `In-Reply-To`, else the message's own Message-ID.
/// Replies filed in other folders (Sent) land in the same thread. Always positive as i64.
pub fn header_thread_id(msg: &crate::parse::ParsedMessage, fallback: u64) -> u64 {
    let root = msg
        .references
        .iter()
        .find(|r| !r.trim().is_empty())
        .or(Some(&msg.in_reply_to).filter(|r| !r.trim().is_empty()))
        .or(Some(&msg.message_id).filter(|r| !r.trim().is_empty()));
    let Some(root) = root else { return fallback };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root
        .trim()
        .trim_matches(['<', '>'])
        .to_ascii_lowercase()
        .bytes()
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & 0x7fff_ffff_ffff_ffff).max(1)
}

/// Incremental sync of one folder (Gmail: `[Gmail]/All Mail`, which holds every message once).
/// Read-only on the server.
pub fn sync_folder(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
) -> Result<SyncReport> {
    sync_folder_with(store, server, account_id, folder, SyncOptions::default())
}

pub fn sync_folder_with(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    opts: SyncOptions,
) -> Result<SyncReport> {
    let folder_id = store.ensure_folder(account_id, folder)?;
    let status = server.select(folder)?;
    let (known_validity, mut last_uid) = store.folder_state(folder_id)?;
    let mut report = SyncReport::default();

    if known_validity != 0 && known_validity != status.uidvalidity {
        store.reset_folder(folder_id)?;
        last_uid = 0;
        report.uidvalidity_reset = true;
    }

    let first_download = last_uid == 0;
    // (uid, X-GM-MSGID) of new unread messages to mark read on the server.
    let mut to_mark: Vec<(u32, u64)> = Vec::new();

    // Refresh mutable state of what we already have before fetching new mail.
    if last_uid > 0 {
        for meta in server.fetch_state(folder, last_uid)? {
            if store.update_state(account_id, &meta)? {
                report.refreshed += 1;
            }
        }
    }

    loop {
        let batch = server.fetch_after(folder, last_uid, BATCH)?;
        if batch.is_empty() {
            break;
        }
        let mut progressed = false;
        for f in batch {
            if f.meta.uid <= last_uid {
                return Err(Error::Server(format!(
                    "server returned uid {} <= {last_uid}",
                    f.meta.uid
                )));
            }
            progressed = true;
            last_uid = f.meta.uid;
            match parse_message(&f.raw) {
                Ok(parsed) => {
                    let mut meta = f.meta;
                    if meta.gm_thrid == 0 {
                        meta.gm_thrid = header_thread_id(&parsed, meta.gm_msgid);
                    }
                    match store.upsert_message(account_id, folder_id, &meta, &parsed)? {
                        Upserted::Inserted(_) => {
                            report.added += 1;
                            if opts.mark_seen_on_server && !first_download && !meta.seen {
                                to_mark.push((meta.uid, meta.gm_msgid));
                            }
                        }
                        Upserted::Updated(_) => report.refreshed += 1,
                    }
                }
                Err(_) => report.skipped_unparsable += 1,
            }
            // Persist progress per message so an interrupted sync resumes where it stopped.
            store.set_folder_state(folder_id, status.uidvalidity, last_uid)?;
        }
        if !progressed {
            break;
        }
    }
    store.set_folder_state(folder_id, status.uidvalidity, last_uid)?;
    for chunk in to_mark.chunks(BATCH as usize) {
        let uids: Vec<u32> = chunk.iter().map(|(uid, _)| *uid).collect();
        server.mark_seen(folder, &uids)?;
        let ids: Vec<u64> = chunk.iter().map(|(_, id)| *id).collect();
        store.set_remote_seen(account_id, &ids)?;
        report.marked_seen += chunk.len() as u32;
    }
    Ok(report)
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub struct FakeServer {
        pub validity: u32,
        pub messages: Vec<FetchedMessage>,
    }

    impl MailServer for FakeServer {
        fn select(&mut self, _: &str) -> Result<FolderStatus> {
            let uid_next = self.messages.iter().map(|m| m.meta.uid).max().unwrap_or(0) + 1;
            Ok(FolderStatus {
                uidvalidity: self.validity,
                uid_next,
            })
        }
        fn fetch_after(
            &mut self,
            _: &str,
            after_uid: u32,
            limit: u32,
        ) -> Result<Vec<FetchedMessage>> {
            let mut v: Vec<_> = self
                .messages
                .iter()
                .filter(|m| m.meta.uid > after_uid)
                .cloned()
                .collect();
            v.sort_by_key(|m| m.meta.uid);
            v.truncate(limit as usize);
            Ok(v)
        }
        fn fetch_state(&mut self, _: &str, up_to_uid: u32) -> Result<Vec<GmailMeta>> {
            Ok(self
                .messages
                .iter()
                .filter(|m| m.meta.uid <= up_to_uid)
                .map(|m| m.meta.clone())
                .collect())
        }
        fn mark_seen(&mut self, _: &str, uids: &[u32]) -> Result<()> {
            for m in self
                .messages
                .iter_mut()
                .filter(|m| uids.contains(&m.meta.uid))
            {
                m.meta.seen = true;
            }
            Ok(())
        }
    }

    pub fn msg(
        uid: u32,
        thrid: u64,
        subject: &str,
        body: &str,
        labels: &[&str],
        seen: bool,
    ) -> FetchedMessage {
        let raw = format!(
            "Message-ID: <m{uid}@klient.pl>\r\nDate: Sat, 19 Dec 2026 12:{:02}:00 +0000\r\nFrom: Anna <anna@klient.pl>\r\nTo: jan@firma.pl\r\nSubject: {subject}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{body}\r\n",
            uid % 60
        );
        FetchedMessage {
            meta: GmailMeta {
                uid,
                gm_msgid: 1000 + uid as u64,
                gm_thrid: thrid,
                labels: labels.iter().map(|s| s.to_string()).collect(),
                seen,
                starred: false,
            },
            raw: raw.into_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    const ALL_MAIL: &str = "[Gmail]/All Mail";

    fn setup() -> (Store, i64) {
        let s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("jan@firma.pl", "Jan").unwrap();
        (s, a)
    }

    #[test]
    fn first_sync_then_incremental() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 7,
            messages: vec![
                msg(
                    1,
                    10,
                    "Zapytanie ofertowe",
                    "Prosimy o wycenę wdrożenia",
                    &["INBOX"],
                    false,
                ),
                msg(
                    2,
                    10,
                    "Re: Zapytanie ofertowe",
                    "Dziękujemy",
                    &["INBOX"],
                    true,
                ),
                msg(
                    3,
                    20,
                    "Faktura",
                    "Termin płatności 14 dni",
                    &["INBOX", "Faktury"],
                    true,
                ),
            ],
        };
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 3);
        let threads = store.list_threads(acc, "INBOX", None, 50).unwrap();
        assert_eq!(threads.len(), 2, "uids 1 and 2 share a thread");
        let t10 = threads.iter().find(|t| t.gm_thrid == 10).unwrap();
        assert_eq!(t10.message_count, 2);
        assert!(t10.unread, "one message in the thread is unread");

        srv.messages
            .push(msg(4, 20, "Re: Faktura", "Opłacone", &["INBOX"], false));
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(store.message_count().unwrap(), 4);
        // Nothing new: no duplicates.
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 0);
        assert_eq!(store.message_count().unwrap(), 4);
    }

    #[test]
    fn flag_and_label_changes_are_picked_up() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Temat", "treść", &["INBOX"], false)],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 1)]
        );

        srv.messages[0].meta.seen = true;
        srv.messages[0].meta.labels = vec!["Archiwum".into()];
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.refreshed, 1);
        assert!(store
            .list_threads(acc, "INBOX", None, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            store.list_threads(acc, "Archiwum", None, 10).unwrap().len(),
            1
        );
        assert!(store.unread_counts(acc).unwrap().is_empty());
    }

    #[test]
    fn uidvalidity_change_resets_the_folder() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Stary", "a", &["INBOX"], true)],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.validity = 2;
        srv.messages = vec![msg(1, 30, "Nowy", "b", &["INBOX"], true)];
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(r.uidvalidity_reset);
        let threads = store.list_threads(acc, "INBOX", None, 10).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].subject, "Nowy");
    }

    #[test]
    fn unparsable_messages_are_skipped_not_fatal() {
        let (mut store, acc) = setup();
        let mut bad = msg(1, 10, "x", "y", &["INBOX"], true);
        bad.raw = Vec::new();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![bad, msg(2, 11, "Dobry", "ok", &["INBOX"], true)],
        };
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!((r.added, r.skipped_unparsable), (1, 1));
    }

    #[test]
    fn search_ignores_polish_diacritics_and_matches_prefixes() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![
                msg(
                    1,
                    10,
                    "Zapytanie ofertowe",
                    "Prosimy o wycenę wdrożenia",
                    &["INBOX"],
                    true,
                ),
                msg(2, 11, "Faktura", "Termin płatności", &["INBOX"], true),
            ],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let hit = |q: &str| store.list_threads(acc, "INBOX", Some(q), 10).unwrap().len();
        assert_eq!(hit("wdrozenia"), 1);
        assert_eq!(hit("platnosci"), 1);
        assert_eq!(hit("zapyt"), 1);
        assert_eq!(hit("nieistnieje"), 0);
        assert_eq!(
            hit("\"; DROP TABLE messages; --"),
            0,
            "hostile input is just text"
        );
        assert_eq!(hit("   "), 2, "blank query means no filter");
    }

    #[test]
    fn starred_view_and_thread_messages() {
        let (mut store, acc) = setup();
        let mut m = msg(1, 10, "Ważne", "treść", &["INBOX"], true);
        m.meta.starred = true;
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![m],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.list_threads(acc, "STARRED", None, 10).unwrap().len(),
            1
        );
        let msgs = store.thread_messages(acc, 10).unwrap();
        assert_eq!(msgs[0].to, vec!["jan@firma.pl"]);
        assert_eq!(msgs[0].rfc_message_id, "<m1@klient.pl>");
    }

    #[test]
    fn new_mail_is_marked_read_on_server_but_stays_unread_here() {
        let (mut store, acc) = setup();
        let opts = SyncOptions {
            mark_seen_on_server: true,
        };
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Stara", "treść", &["INBOX"], false)],
        };
        // First full download: the existing unread backlog is left alone on the server.
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!((r.added, r.marked_seen), (1, 0));
        assert!(!srv.messages[0].meta.seen);

        srv.messages
            .push(msg(2, 20, "Nowa", "treść", &["INBOX"], false));
        srv.messages
            .push(msg(3, 30, "Już przeczytana", "treść", &["INBOX"], true));
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!((r.added, r.marked_seen), (2, 1));
        assert!(srv.messages[1].meta.seen, "new mail marked read on Gmail");
        assert_eq!(srv.messages.len(), 3, "nothing removed from the server");
        // Locally both unread messages are still unread, also after the next refresh.
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!(r.marked_seen, 0);
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 2)]
        );

        // A change made on Gmail later is still copied here.
        srv.messages[1].meta.seen = false;
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.messages[1].meta.seen = true;
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 1)]
        );
    }

    #[test]
    fn local_read_state_survives_a_sync_without_server_changes() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Temat", "treść", &["INBOX"], false)],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store.set_seen(id, true).unwrap();
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(store.unread_counts(acc).unwrap().is_empty());
    }

    #[test]
    fn default_sync_never_changes_the_server() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], false)],
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.messages.push(msg(2, 20, "B", "b", &["INBOX"], false));
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.marked_seen, 0);
        assert!(srv.messages.iter().all(|m| !m.meta.seen));
    }
}
