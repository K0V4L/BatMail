//! Things that happen at a chosen time: messages sent later and reminders about messages.
//!
//! A message sent later waits in the outbox with `send_at`. Its draft is kept, hidden from the
//! Drafts folder, so the message can still be opened and changed before it goes out.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::{store::Store, Error, Result};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS reminders (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    due_ts INTEGER NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    notified INTEGER NOT NULL DEFAULT 0
);
";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reminder {
    pub message_id: i64,
    pub account_id: i64,
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub due_ts: i64,
    pub note: String,
    /// The system notification was shown; the reminder itself stays until it is dismissed.
    pub notified: bool,
}

impl Store {
    /// Puts a message in the outbox to be sent at `send_at` and hides its draft.
    pub fn schedule_delivery(
        &mut self,
        account_id: i64,
        payload_json: &str,
        send_at: i64,
        draft_id: Option<i64>,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO outbox_mutations(account_id, kind, payload_json, status, send_at)
             VALUES (?1, 'smtp_send', ?2, 'pending', ?3)",
            params![account_id, payload_json, send_at],
        )?;
        let id = tx.last_insert_rowid();
        if let Some(draft) = draft_id {
            tx.execute(
                "UPDATE drafts SET outbox_id = ?2 WHERE id = ?1",
                [draft, id],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Messages whose time has come, as account and outbox ids, oldest time first.
    pub fn due_deliveries(&self, now: i64) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT account_id, id FROM outbox_mutations
             WHERE kind = 'smtp_send' AND status = 'pending' AND send_at <= ?1 ORDER BY send_at, id",
        )?;
        let rows = stmt
            .query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Next try of a message that could not be sent yet (no network, say).
    pub fn postpone_delivery(&self, id: i64, until: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox_mutations SET send_at = ?2
             WHERE id = ?1 AND status = 'pending' AND send_at IS NOT NULL",
            [id, until],
        )?;
        Ok(())
    }

    /// Takes a message back from the outbox for changes; returns its draft.
    pub fn reopen_delivery(&mut self, id: i64) -> Result<i64> {
        let gone = || Error::Invalid("tej wiadomości nie można już zmienić".into());
        let tx = self.conn.transaction()?;
        let draft: i64 = tx
            .query_row("SELECT id FROM drafts WHERE outbox_id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(gone)?;
        // One being sent right now is no longer 'pending', so it cannot go out twice.
        if tx.execute(
            "DELETE FROM outbox_mutations WHERE id = ?1 AND kind = 'smtp_send'
             AND status IN ('pending', 'failed')",
            [id],
        )? != 1
        {
            return Err(gone());
        }
        tx.execute("UPDATE drafts SET outbox_id = NULL WHERE id = ?1", [draft])?;
        tx.commit()?;
        Ok(draft)
    }

    /// After restoring a backup nothing leaves by itself: the messages may have been sent long
    /// ago, and the file may come from someone else. They stay in the outbox.
    pub(crate) fn unschedule_all(&self) -> Result<()> {
        self.conn
            .execute("UPDATE outbox_mutations SET send_at = NULL", [])?;
        Ok(())
    }

    /// Sets, moves or (with `None`) removes the reminder of a message.
    pub fn set_reminder(&self, message_id: i64, due: Option<i64>, note: &str) -> Result<()> {
        match due {
            Some(due) => self.conn.execute(
                "INSERT INTO reminders(message_id, due_ts, note) VALUES (?1, ?2, ?3)
                 ON CONFLICT(message_id) DO UPDATE SET
                     due_ts = excluded.due_ts, note = excluded.note, notified = 0",
                params![message_id, due, note],
            )?,
            None => self
                .conn
                .execute("DELETE FROM reminders WHERE message_id = ?1", [message_id])?,
        };
        Ok(())
    }

    /// Reminders of all accounts, the nearest first.
    pub fn reminders(&self) -> Result<Vec<Reminder>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.account_id, m.from_name, m.from_email, m.subject, r.due_ts, r.note, r.notified
             FROM reminders r JOIN messages m ON m.id = r.message_id ORDER BY r.due_ts, m.id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Reminder {
                    message_id: r.get(0)?,
                    account_id: r.get(1)?,
                    from_name: r.get(2)?,
                    from_email: r.get(3)?,
                    subject: r.get(4)?,
                    due_ts: r.get(5)?,
                    note: r.get(6)?,
                    notified: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn reminders_notified(&self, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE reminders SET notified = 1 WHERE due_ts <= ?1",
            [now],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheduled_message_waits_goes_out_once_and_takes_its_draft_along() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        let draft = s.save_draft(a, None, "{}", None).unwrap();
        let id = s.schedule_delivery(a, "{}", 100, Some(draft)).unwrap();
        assert!(s.list_drafts(a).unwrap().is_empty());
        let row = &s.waiting_deliveries(a).unwrap()[0];
        assert_eq!((row.send_at, row.editable), (Some(100), true));
        assert!(s.due_deliveries(99).unwrap().is_empty());
        assert_eq!(s.due_deliveries(100).unwrap(), [(a, id)]);
        s.postpone_delivery(id, 400).unwrap();
        assert!(s.due_deliveries(399).unwrap().is_empty());

        assert!(s.claim_delivery(a, id).unwrap());
        assert!(s.due_deliveries(999).unwrap().is_empty());
        assert!(s.reopen_delivery(id).is_err());
        s.finish_delivery(a, id, "sent", "").unwrap();
        assert!(s.draft_files(draft).is_err());
        // An ordinary message is never picked up by the clock.
        s.queue_delivery(a, "{}").unwrap();
        assert!(s.due_deliveries(i64::MAX).unwrap().is_empty());
    }

    #[test]
    fn a_scheduled_message_can_be_taken_back_or_deleted() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        let draft = s.save_draft(a, None, "{}", None).unwrap();
        let id = s.schedule_delivery(a, "{}", 100, Some(draft)).unwrap();
        assert_eq!(s.reopen_delivery(id).unwrap(), draft);
        assert_eq!(s.list_drafts(a).unwrap().len(), 1);
        assert!(s.waiting_deliveries(a).unwrap().is_empty());

        let id = s.schedule_delivery(a, "{}", 100, Some(draft)).unwrap();
        s.unschedule_all().unwrap();
        assert!(s.due_deliveries(999).unwrap().is_empty());
        s.delete_delivery(a, id).unwrap();
        assert!(s.draft_files(draft).is_err());
        // Encrypted: no draft on disk, so nothing to open.
        let secret = s.schedule_delivery(a, "{}", 100, None).unwrap();
        assert!(!s.waiting_deliveries(a).unwrap()[0].editable);
        assert!(s.reopen_delivery(secret).is_err());
    }

    #[test]
    fn reminders_follow_their_message() {
        let mut s = Store::open_in_memory().unwrap();
        let a = crate::demo::startup_account(&mut s, true).unwrap();
        let rows = s.list_messages(a, "INBOX", None, 10).unwrap();
        s.set_reminder(rows[0].id, Some(200), "oddzwonić").unwrap();
        s.set_reminder(rows[1].id, Some(100), "").unwrap();
        let list = s.reminders().unwrap();
        assert_eq!(
            list.iter().map(|r| r.message_id).collect::<Vec<_>>(),
            [rows[1].id, rows[0].id]
        );
        s.reminders_notified(150).unwrap();
        let notified = |s: &Store| -> Vec<bool> {
            s.reminders().unwrap().iter().map(|r| r.notified).collect()
        };
        assert_eq!(notified(&s), [true, false]);
        // Put off: it will notify again.
        s.set_reminder(rows[1].id, Some(300), "").unwrap();
        assert_eq!(notified(&s), [false, false]);
        s.set_reminder(rows[1].id, None, "").unwrap();
        s.delete_account(a).unwrap();
        assert!(s.reminders().unwrap().is_empty());
    }
}
