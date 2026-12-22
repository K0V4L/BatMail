//! What to announce: new mail for a notification and the unread count for the Dock.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::{store::Store, Result};

/// Older mail (a first download, an import) is not news.
const NEWS_DAYS: i64 = 3;
/// Names shown in one notification.
const SHOWN: i64 = 3;
/// Newest message already announced; kept with the mail.
const FLAG: &str = "announced_up_to";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arrival {
    pub from: String,
    pub subject: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Arrivals {
    pub count: i64,
    /// The newest of them.
    pub newest: Vec<Arrival>,
}

/// Unread, in an Inbox, not in Trash.
const INBOX_UNREAD: &str = "FROM messages m WHERE m.seen = 0 AND m.trashed = 0
    AND EXISTS (SELECT 1 FROM message_labels l WHERE l.message_id = m.id AND l.label = 'INBOX')
    AND NOT EXISTS (SELECT 1 FROM message_labels l WHERE l.message_id = m.id AND l.label IN ('SPAM', 'TRASH'))";

impl Store {
    /// Unread messages in the Inbox of every account.
    pub fn inbox_unread(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row(&format!("SELECT COUNT(*) {INBOX_UNREAD}"), [], |r| r.get(0))?)
    }

    /// Unread Inbox messages of every account stored since the last call; each is reported once.
    /// The first call only remembers where to start.
    pub fn take_arrivals(&mut self, now_ts: i64) -> Result<Arrivals> {
        let last: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0);
        let since = self.flag(FLAG)?.and_then(|v| v.parse::<i64>().ok());
        if since != Some(last) {
            self.set_flag(FLAG, &last.to_string())?;
        }
        let Some(since) = since else {
            return Ok(Arrivals::default());
        };
        let fresh = format!("{INBOX_UNREAD} AND m.id > ?1 AND m.date_ts > ?2");
        let oldest = now_ts - NEWS_DAYS * 86_400;
        let count = self.conn.query_row(
            &format!("SELECT COUNT(*) {fresh}"),
            params![since, oldest],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT COALESCE(NULLIF(m.from_name, ''), m.from_email), m.subject {fresh}
             ORDER BY m.date_ts DESC, m.id DESC LIMIT ?3"
        ))?;
        let newest = stmt
            .query_map(params![since, oldest, SHOWN], |r| {
                Ok(Arrival {
                    from: r.get(0)?,
                    subject: r.get(1)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Arrivals { count, newest })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn add(s: &Store, account: i64, n: i64, label: &str, seen: bool, age_days: i64) {
        let folder = s.ensure_folder(account, "X").unwrap();
        s.conn
            .execute(
                "INSERT INTO messages(account_id, folder_id, uid, gm_msgid, gm_thrid, rfc_message_id,
                     subject, from_name, from_email, date_ts, snippet, body_text, seen)
                 VALUES (?1, ?2, ?3, ?3, ?3, '', 'S' || ?3, '', 'a' || ?3 || '@x', ?4, '', '', ?5)",
                params![account, folder, n, NOW - age_days * 86_400, seen],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO message_labels(message_id, label) VALUES (?1, ?2)",
                params![s.conn.last_insert_rowid(), label],
            )
            .unwrap();
    }

    #[test]
    fn the_list_is_sorted_and_filtered_before_it_is_cut() {
        use crate::store::{ListOnly, ListSort, ListView};
        let s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        for (n, seen) in [(1, false), (2, true), (3, true), (4, true)] {
            add(&s, a, n, "INBOX", seen, 10 - n);
        }
        let ids = |sort, desc, only, limit| {
            let view = ListView {
                sort,
                desc,
                only,
                threads: false,
            };
            s.list_messages_view(a, "INBOX", None, view, limit)
                .unwrap()
                .iter()
                .map(|m| m.subject.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(ListSort::Date, true, ListOnly::All, 2), ["S4", "S3"]);
        // The oldest message is the only unread one: a cut made first would lose it.
        assert_eq!(ids(ListSort::Date, true, ListOnly::Unread, 2), ["S1"]);
        assert_eq!(ids(ListSort::From, false, ListOnly::All, 1), ["S1"]);
        assert_eq!(ids(ListSort::Subject, true, ListOnly::All, 1), ["S4"]);
        assert!(ids(ListSort::Date, true, ListOnly::Parked, 9).is_empty());
    }

    #[test]
    fn threads_stay_together_where_their_newest_message_would_be() {
        use crate::store::{ListSort, ListView};
        let s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        for n in 1..=5 {
            add(&s, a, n, "INBOX", true, 10 - n);
        }
        // Oldest to newest: S1 … S5; S1 and S4 are one thread, S2 has none.
        s.conn
            .execute_batch(
                "UPDATE messages SET gm_thrid = 77 WHERE subject IN ('S1', 'S4');
                 UPDATE messages SET gm_thrid = 0 WHERE subject IN ('S2', 'S3');",
            )
            .unwrap();
        let list = |sort, desc, limit| {
            let view = ListView {
                sort,
                desc,
                threads: true,
                ..Default::default()
            };
            s.list_messages_view(a, "INBOX", None, view, limit)
                .unwrap()
                .iter()
                .map(|m| m.subject.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            list(ListSort::Date, true, 9),
            ["S5", "S1", "S4", "S3", "S2"]
        );
        assert_eq!(list(ListSort::Date, true, 2), ["S5", "S1"]);
        assert_eq!(
            list(ListSort::Subject, false, 9),
            ["S1", "S4", "S2", "S3", "S5"]
        );
    }

    #[test]
    fn only_fresh_unread_inbox_mail_is_announced_and_only_once() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        let b = s.ensure_account("b@x", "").unwrap();
        add(&s, a, 1, "INBOX", false, 0);
        assert_eq!(s.take_arrivals(NOW).unwrap(), Arrivals::default());

        add(&s, a, 2, "INBOX", false, 1);
        add(&s, b, 3, "INBOX", false, 0);
        add(&s, a, 4, "INBOX", true, 0); // read by a filter or elsewhere
        add(&s, a, 5, "SPAM", false, 0);
        add(&s, a, 6, "INBOX", false, 30); // an old message of a first download
        let got = s.take_arrivals(NOW).unwrap();
        assert_eq!(got.count, 2);
        assert_eq!(got.newest[0].from, "a3@x");
        assert_eq!(got.newest[1].subject, "S2");
        assert_eq!(s.take_arrivals(NOW).unwrap().count, 0);
        // The Dock counts all unread Inbox mail, old and announced too.
        assert_eq!(s.inbox_unread().unwrap(), 4);
    }
}
