//! Maintenance centre of The Bat!: checking and compacting the database, duplicates, and local
//! copies of old attachments. Nothing here touches the server.

use crate::{changes::POP3_FOLDER, import::IMPORT_FOLDER, store::fold, store::Store, Result};
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Stats {
    /// Size of the database, and how much of it is empty.
    pub bytes: i64,
    pub free_bytes: i64,
    pub messages: i64,
    pub attachments: i64,
    pub attachment_bytes: i64,
    pub duplicates: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Check {
    /// What SQLite found wrong with the file; empty: nothing.
    pub damage: Vec<String>,
    /// The search index did not match the messages and was built anew.
    pub index_rebuilt: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Freed {
    pub attachments: i64,
    pub bytes: i64,
}

/// Another copy of a message with a lower id: the same folder, Message-ID, text and labels.
/// Copies in different folders are there on purpose.
const DUPLICATES: &str = "
    m.trashed = 0 AND m.rfc_message_id <> '' AND EXISTS (
        SELECT 1 FROM messages o WHERE o.rfc_message_id = m.rfc_message_id AND o.id < m.id
           AND o.account_id = m.account_id AND o.folder_id = m.folder_id AND o.trashed = 0
           AND o.date_ts = m.date_ts AND o.body_text = m.body_text
           AND (SELECT group_concat(label, char(10)) FROM
                  (SELECT label FROM message_labels WHERE message_id = o.id ORDER BY label))
            IS (SELECT group_concat(label, char(10)) FROM
                  (SELECT label FROM message_labels WHERE message_id = m.id ORDER BY label)))";

/// Attachments that can be downloaded again: the message has its place on an IMAP server.
/// Parameters: received before, and at least this many bytes.
const FREEABLE: &str = "
    SELECT a.id FROM message_attachments a
      JOIN messages m ON m.id = a.message_id JOIN folders f ON f.id = m.folder_id
     WHERE a.content IS NOT NULL AND m.uid > 0 AND f.uidvalidity > 0 AND f.name NOT IN (?1, ?2)
       AND m.attachments_state = 'ready' AND m.date_ts < ?3
       AND (SELECT SUM(b.size) FROM message_attachments b WHERE b.message_id = m.id) >= ?4";

impl Store {
    pub fn stats(&self) -> Result<Stats> {
        // An index makes looking for duplicates quick in a big mailbox.
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_messages_rfc_id ON messages(rfc_message_id)",
        )?;
        let number = |sql: &str| self.conn.query_row(sql, [], |r| r.get::<_, i64>(0));
        let page = number("PRAGMA page_size")?;
        Ok(Stats {
            bytes: number("PRAGMA page_count")? * page,
            free_bytes: number("PRAGMA freelist_count")? * page,
            messages: number("SELECT COUNT(*) FROM messages")?,
            attachments: number(
                "SELECT COUNT(*) FROM message_attachments WHERE content IS NOT NULL",
            )?,
            attachment_bytes: number(
                "SELECT COALESCE(SUM(length(content)), 0) FROM message_attachments",
            )?,
            duplicates: number(&format!(
                "SELECT COUNT(*) FROM messages m WHERE {DUPLICATES}"
            ))?,
        })
    }

    /// Checks the file and the search index; an index that lost its way is built anew.
    pub fn check(&mut self) -> Result<Check> {
        let damage = {
            let mut stmt = self.conn.prepare("PRAGMA integrity_check(20)")?;
            let lines = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            lines.into_iter().filter(|l| l != "ok").collect::<Vec<_>>()
        };
        let index_bad = self
            .conn
            .execute(
                "INSERT INTO messages_fts(messages_fts) VALUES ('integrity-check')",
                [],
            )
            .is_err()
            || self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE id NOT IN (SELECT rowid FROM messages_fts))
                     OR EXISTS (SELECT 1 FROM messages_fts WHERE rowid NOT IN (SELECT id FROM messages))",
                [],
                |r| r.get::<_, bool>(0),
            )?;
        if index_bad && damage.is_empty() {
            self.rebuild_index()?;
        }
        Ok(Check {
            index_rebuilt: index_bad && damage.is_empty(),
            damage,
        })
    }

    fn rebuild_index(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        // The table keeps its own copy of the text, so it can be emptied and filled again.
        tx.execute_batch("DELETE FROM messages_fts")?;
        {
            let mut read =
                tx.prepare("SELECT id, subject, from_name, from_email, body_text FROM messages")?;
            let mut write = tx.prepare(
                "INSERT INTO messages_fts(rowid, subject, sender, body) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut rows = read.query([])?;
            while let Some(r) = rows.next()? {
                let (name, email): (String, String) = (r.get(2)?, r.get(3)?);
                write.execute(params![
                    r.get::<_, i64>(0)?,
                    fold(&r.get::<_, String>(1)?),
                    fold(&format!("{name} {email}")),
                    fold(&r.get::<_, String>(4)?)
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Gives the empty space back to the disk. Returns by how much the file shrank.
    pub fn compact(&self) -> Result<i64> {
        let before = self.stats()?.bytes;
        self.conn
            .execute_batch("INSERT INTO messages_fts(messages_fts) VALUES ('optimize')")?;
        self.conn.execute_batch("VACUUM; ANALYZE;")?;
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        Ok(before - self.stats()?.bytes)
    }

    /// Moves repeated messages to the local Trash; the oldest copy stays.
    pub fn trash_duplicates(&self) -> Result<usize> {
        Ok(self.conn.execute(
            &format!(
                "UPDATE messages SET trashed = 1 WHERE id IN
                   (SELECT m.id FROM messages m WHERE {DUPLICATES})"
            ),
            [],
        )?)
    }

    pub fn freeable_attachments(&self, before: i64, min_bytes: i64) -> Result<Freed> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(length(content)), 0) FROM message_attachments
                 WHERE id IN ({FREEABLE})"
            ),
            params![POP3_FOLDER, IMPORT_FOLDER, before, min_bytes],
            |r| {
                Ok(Freed {
                    attachments: r.get(0)?,
                    bytes: r.get(1)?,
                })
            },
        )?)
    }

    /// Drops local copies of attachments that the server still has. The message then offers to
    /// download them, as mail from before attachments were stored does.
    pub fn free_attachments(&mut self, before: i64, min_bytes: i64) -> Result<Freed> {
        let freed = self.freeable_attachments(before, min_bytes)?;
        let tx = self.conn.transaction()?;
        let values = params![POP3_FOLDER, IMPORT_FOLDER, before, min_bytes];
        tx.execute_batch("CREATE TEMP TABLE freed(id INTEGER PRIMARY KEY)")?;
        tx.execute(&format!("INSERT INTO freed {FREEABLE}"), values)?;
        tx.execute_batch(
            "UPDATE messages SET attachments_state = 'unknown' WHERE id IN
               (SELECT message_id FROM message_attachments WHERE id IN (SELECT id FROM freed));
             UPDATE message_attachments SET content = NULL WHERE id IN (SELECT id FROM freed);
             DROP TABLE freed;",
        )?;
        tx.commit()?;
        Ok(freed)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        parse::parse_message,
        store::{GmailMeta, Store},
    };

    fn add(store: &mut Store, account: i64, folder: i64, uid: u32, id: &str, label: &str) -> i64 {
        let raw = format!("Message-ID: <{id}@x>\r\nDate: Sat, 19 Dec 2026 14:20:00 +0100\r\nFrom: Anna <anna@klient.pl>\r\nSubject: Umowa\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nzażółć\r\n--x\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\n\r\n{}\r\n--x--\r\n", "a".repeat(2000));
        let meta = GmailMeta {
            uid,
            gm_msgid: u64::from(uid) + folder as u64 * 1000,
            gm_thrid: 1,
            labels: vec![label.into()],
            ..GmailMeta::default()
        };
        let msg = parse_message(raw.as_bytes()).unwrap();
        store.upsert_message(account, folder, &meta, &msg).unwrap();
        store.conn.last_insert_rowid();
        store
            .conn
            .query_row(
                "SELECT id FROM messages WHERE gm_msgid = ?1",
                [meta.gm_msgid as i64],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn mailbox() -> (Store, i64, i64, i64) {
        let store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("a@x", "").unwrap();
        let inbox = store.ensure_folder(account, "INBOX").unwrap();
        store.set_folder_state(inbox, 7, 0).unwrap();
        let pop3 = store.ensure_folder(account, "POP3").unwrap();
        store.set_folder_state(pop3, 7, 0).unwrap();
        (store, account, inbox, pop3)
    }

    #[test]
    fn only_true_repeats_go_to_trash() {
        let (mut s, a, inbox, pop3) = mailbox();
        add(&mut s, a, inbox, 1, "m", "INBOX");
        let repeat = add(&mut s, a, inbox, 2, "m", "INBOX");
        add(&mut s, a, inbox, 3, "m", "Klienci");
        add(&mut s, a, pop3, 4, "m", "INBOX");
        add(&mut s, a, inbox, 5, "inna", "INBOX");
        assert_eq!(s.stats().unwrap().duplicates, 1);
        assert_eq!(s.trash_duplicates().unwrap(), 1);
        let trashed: i64 = s
            .conn
            .query_row("SELECT id FROM messages WHERE trashed = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(trashed, repeat);
        assert_eq!(s.stats().unwrap().duplicates, 0);
    }

    #[test]
    fn frees_only_what_the_server_still_has() {
        let (mut s, a, inbox, pop3) = mailbox();
        let kept_on_server = add(&mut s, a, inbox, 1, "m", "INBOX");
        let only_here = add(&mut s, a, pop3, 2, "p", "INBOX");
        let later = 2_000_000_000;
        assert_eq!(s.freeable_attachments(0, 0).unwrap().attachments, 0);
        assert_eq!(s.freeable_attachments(later, 5000).unwrap().attachments, 0);
        let freed = s.free_attachments(later, 1000).unwrap();
        assert_eq!((freed.attachments, freed.bytes), (1, 2000));
        let list = s.attachments(a, kept_on_server).unwrap().unwrap();
        assert_eq!(list.state, "unknown");
        assert!(!list.items[0].available);
        assert!(s.attachments(a, only_here).unwrap().unwrap().items[0].available);
        // Downloading again puts them back once, not next to the empty entry.
        let source = s.attachment_source(a, kept_on_server).unwrap().unwrap();
        let raw = b"Subject: x\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\n\r\ntu\r\n--x--\r\n";
        let msg = parse_message(raw).unwrap();
        s.recover_attachments(a, kept_on_server, source.gm_msgid, &msg)
            .unwrap();
        let list = s.attachments(a, kept_on_server).unwrap().unwrap();
        assert_eq!((list.items.len(), list.items[0].available), (1, true));
    }

    #[test]
    fn a_lost_index_is_built_anew_and_compacting_keeps_mail() {
        let (mut s, a, inbox, _) = mailbox();
        add(&mut s, a, inbox, 1, "m", "INBOX");
        assert_eq!(s.check().unwrap(), super::Check::default());
        s.conn.execute("DELETE FROM messages_fts", []).unwrap();
        assert!(s.check().unwrap().index_rebuilt);
        let found = |s: &Store| {
            s.list_messages(a, "INBOX", Some("zażółć"), 10)
                .unwrap()
                .len()
        };
        assert_eq!(found(&s), 1);
        s.compact().unwrap();
        assert_eq!(found(&s), 1);
        assert!(!s.check().unwrap().index_rebuilt);
    }

    #[test]
    fn stored_winmail_dat_is_unpacked_when_the_database_opens() {
        let dir = std::env::temp_dir().join(format!("batmail-tnef-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.sqlite");
        let mut s = Store::open(&path).unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        let inbox = s.ensure_folder(a, "INBOX").unwrap();
        let id = add(&mut s, a, inbox, 1, "m", "INBOX");
        s.conn
            .execute(
                "UPDATE message_attachments SET filename = 'winmail.dat',
                   content_type = 'application/ms-tnef', content = ?1",
                [crate::tnef::tests::sample()],
            )
            .unwrap();
        s.conn.pragma_update(None, "user_version", 17).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        let list = s.attachments(a, id).unwrap().unwrap();
        assert_eq!(list.items[0].filename, "Umowa żółta.pdf");
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
