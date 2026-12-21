//! Changes made in BatMail that have to reach the server: read/unread, star, and deleting.
//!
//! A change is saved locally first (so it survives a crash or a missing connection) and pushed by
//! the next sync of its folder, before the server's state is read back; until then the local
//! state wins. Nothing is ever deleted on the server unless the user asked for it explicitly.

use crate::{store::Store, Error, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// What to do on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeAction {
    /// Add `\Seen`.
    Seen,
    /// Remove `\Seen`.
    Unseen,
    /// Add `\Flagged` (star).
    Flag,
    /// Remove `\Flagged`.
    Unflag,
    /// Move to the Trash folder (Gmail: to `[Gmail]/Trash`). In Trash itself: delete for good.
    Trash,
    /// Delete for good (`\Deleted` + `UID EXPUNGE` of just these UIDs; POP3: `DELE`).
    Delete,
}

impl ChangeAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Seen => "seen",
            Self::Unseen => "unseen",
            Self::Flag => "flag",
            Self::Unflag => "unflag",
            Self::Trash => "trash",
            Self::Delete => "delete",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "seen" => Self::Seen,
            "unseen" => Self::Unseen,
            "flag" => Self::Flag,
            "unflag" => Self::Unflag,
            "trash" => Self::Trash,
            "delete" => Self::Delete,
            _ => return None,
        })
    }

    /// The change that cancels this one (a later "unread" replaces a pending "read").
    fn opposite(self) -> Option<Self> {
        match self {
            Self::Seen => Some(Self::Unseen),
            Self::Unseen => Some(Self::Seen),
            Self::Flag => Some(Self::Unflag),
            Self::Unflag => Some(Self::Flag),
            Self::Trash | Self::Delete => None,
        }
    }

    pub fn removes(self) -> bool {
        matches!(self, Self::Trash | Self::Delete)
    }
}

/// A queued change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerChange {
    pub id: i64,
    pub folder: String,
    pub uidvalidity: u32,
    pub uid: u32,
    pub gm_msgid: u64,
    pub action: ChangeAction,
    pub attempts: u32,
    pub last_error: String,
}

/// Where a cached message lives on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub folder: String,
    pub uidvalidity: u32,
    pub uid: u32,
    pub gm_msgid: u64,
}

/// Folder name under which POP3 mail is kept (POP3 has only one mailbox).
pub const POP3_FOLDER: &str = "POP3";

impl Store {
    /// The server folder and UID of a message, or `None` when it did not come from a server
    /// (imported, demo) or is unknown.
    pub fn message_location(&self, account_id: i64, message_id: i64) -> Result<Option<Location>> {
        let row: Option<(String, u32, u32, i64)> = self
            .conn
            .query_row(
                "SELECT f.name, f.uidvalidity, m.uid, m.gm_msgid FROM messages m
                 JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1 AND m.id = ?2",
                params![account_id, message_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        Ok(row.and_then(|(folder, uidvalidity, uid, gm_msgid)| {
            if folder == crate::import::IMPORT_FOLDER {
                return None;
            }
            let pop3 = folder == POP3_FOLDER;
            // IMAP mail always has a UIDVALIDITY and a UID; POP3 mail is found by its UIDL.
            (pop3 || (uidvalidity != 0 && uid != 0)).then_some(Location {
                folder,
                uidvalidity,
                uid,
                gm_msgid: gm_msgid as u64,
            })
        }))
    }

    /// Queues a change for the message's server copy. A pending opposite flag change is
    /// replaced, a repeated one is not added twice. Returns false when the message has no
    /// server copy.
    pub fn queue_server_change(
        &mut self,
        account_id: i64,
        message_id: i64,
        action: ChangeAction,
    ) -> Result<bool> {
        let Some(loc) = self.message_location(account_id, message_id)? else {
            return Ok(false);
        };
        let tx = self.conn.transaction()?;
        let mut drop = vec![action.as_str()];
        if let Some(o) = action.opposite() {
            drop.push(o.as_str());
        }
        for a in drop {
            tx.execute(
                "DELETE FROM server_changes WHERE account_id = ?1 AND folder = ?2
                 AND uidvalidity = ?3 AND uid = ?4 AND gm_msgid = ?5 AND action = ?6",
                params![
                    account_id,
                    loc.folder,
                    loc.uidvalidity,
                    loc.uid,
                    loc.gm_msgid as i64,
                    a
                ],
            )?;
        }
        if action.removes() {
            // A message about to be deleted needs no flag changes any more.
            tx.execute(
                "DELETE FROM server_changes WHERE account_id = ?1 AND folder = ?2
                 AND uidvalidity = ?3 AND uid = ?4 AND gm_msgid = ?5",
                params![
                    account_id,
                    loc.folder,
                    loc.uidvalidity,
                    loc.uid,
                    loc.gm_msgid as i64
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO server_changes(account_id, folder, uidvalidity, uid, gm_msgid, action)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                account_id,
                loc.folder,
                loc.uidvalidity,
                loc.uid,
                loc.gm_msgid as i64,
                action.as_str()
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Pending changes of one folder (all folders when `folder` is `None`), oldest first.
    pub fn pending_server_changes(
        &self,
        account_id: i64,
        folder: Option<&str>,
    ) -> Result<Vec<ServerChange>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, folder, uidvalidity, uid, gm_msgid, action, attempts, last_error
             FROM server_changes WHERE account_id = ?1 AND (?2 IS NULL OR folder = ?2)
             ORDER BY id",
        )?;
        let rows = stmt
            .query_map(params![account_id, folder], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, u32>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, u32>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(
                |(id, folder, uidvalidity, uid, gm, action, attempts, last_error)| {
                    Some(ServerChange {
                        id,
                        folder,
                        uidvalidity,
                        uid,
                        gm_msgid: gm as u64,
                        action: ChangeAction::parse(&action)?,
                        attempts,
                        last_error,
                    })
                },
            )
            .collect())
    }

    /// Server folders that have pending changes.
    pub fn folders_with_changes(&self, account_id: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT folder FROM server_changes WHERE account_id = ?1 ORDER BY folder",
        )?;
        let rows = stmt
            .query_map([account_id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The change reached the server (or can never apply) and is forgotten.
    pub fn finish_server_changes(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM server_changes WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The server could not be reached or refused; the change stays queued for the next sync.
    pub fn fail_server_changes(&mut self, ids: &[i64], error: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE server_changes SET attempts = attempts + 1, last_error = ?2 WHERE id = ?1",
                params![id, error],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// After pushing `\Seen`: the server now has this read state, so the next refresh keeps it.
    pub fn set_remote_seen_to(&mut self, account_id: i64, gm_msgid: u64, seen: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET remote_seen = ?3 WHERE account_id = ?1 AND gm_msgid = ?2",
            params![account_id, gm_msgid as i64, seen],
        )?;
        Ok(())
    }

    /// Whether the user deleted this message here (it is not downloaded again).
    pub fn is_deleted_here(&self, account_id: i64, gm_msgid: u64) -> Result<bool> {
        Ok(self
            .conn
            .prepare("SELECT 1 FROM deleted_messages WHERE account_id = ?1 AND gm_msgid = ?2")?
            .exists(params![account_id, gm_msgid as i64])?)
    }

    /// Local UIDs of a folder up to `up_to_uid`.
    pub fn folder_uids(&self, folder_id: i64, up_to_uid: u32) -> Result<Vec<u32>> {
        let mut stmt = self
            .conn
            .prepare("SELECT uid FROM messages WHERE folder_id = ?1 AND uid <= ?2")?;
        let rows = stmt
            .query_map(params![folder_id, up_to_uid], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Removes local copies of messages that are no longer in the server folder (deleted or moved
    /// away by another client or in the Gmail web UI). Returns how many were removed.
    pub fn prune_vanished(
        &mut self,
        folder_id: i64,
        up_to_uid: u32,
        present: &HashSet<u32>,
    ) -> Result<u32> {
        let gone: Vec<u32> = self
            .folder_uids(folder_id, up_to_uid)?
            .into_iter()
            .filter(|u| !present.contains(u))
            .collect();
        if gone.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        for uid in &gone {
            tx.execute(
                "DELETE FROM messages_fts WHERE rowid IN
                 (SELECT id FROM messages WHERE folder_id = ?1 AND uid = ?2)",
                params![folder_id, uid],
            )?;
            tx.execute(
                "DELETE FROM messages WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid],
            )?;
        }
        tx.commit()?;
        Ok(gone.len() as u32)
    }

    /// Removes the local copy of a message by its server id (after it was deleted on the server).
    pub fn delete_by_msgid(&mut self, account_id: i64, gm_msgid: u64) -> Result<()> {
        let id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, gm_msgid as i64],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            self.delete_local_message(account_id, id)?;
        }
        Ok(())
    }

    pub fn message_has_label(&self, account_id: i64, message_id: i64, label: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare(
                "SELECT 1 FROM message_labels l JOIN messages m ON m.id = l.message_id
                 WHERE m.account_id = ?1 AND m.id = ?2 AND l.label = ?3",
            )?
            .exists(params![account_id, message_id, label])?)
    }

    // ---------- POP3 ----------

    pub fn pop3_known_uidls(&self, account_id: i64) -> Result<HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT uidl FROM pop3_uidls WHERE account_id = ?1")?;
        let rows = stmt
            .query_map([account_id], |r| r.get(0))?
            .collect::<std::result::Result<HashSet<String>, _>>()?;
        Ok(rows)
    }

    pub fn pop3_remember(&self, account_id: i64, uidl: &str, gm_msgid: u64) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO pop3_uidls(account_id, uidl, gm_msgid) VALUES (?1, ?2, ?3)",
            params![account_id, uidl, gm_msgid as i64],
        )?;
        Ok(())
    }

    /// The UIDL a POP3 message was downloaded under.
    pub fn pop3_uidl_of(&self, account_id: i64, gm_msgid: u64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT uidl FROM pop3_uidls WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, gm_msgid as i64],
                |r| r.get(0),
            )
            .optional()?)
    }
}

/// Rejects a change on the wrong kind of message before it is queued.
pub fn check_action(loc: &Location, action: ChangeAction) -> Result<()> {
    if loc.folder == POP3_FOLDER && !action.removes() {
        return Err(Error::Invalid(
            "POP3 nie przechowuje flag na serwerze".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::fake::*;
    use crate::sync::sync_folder;

    #[test]
    fn opposite_flag_changes_cancel_and_a_delete_drops_flag_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let acc = s.ensure_account("jan@firma.pl", "").unwrap();
        let mut srv = FakeServer {
            validity: 3,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut s, &mut srv, acc, "INBOX").unwrap();
        let id = s.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        assert!(s.queue_server_change(acc, id, ChangeAction::Seen).unwrap());
        assert!(s
            .queue_server_change(acc, id, ChangeAction::Unseen)
            .unwrap());
        assert!(s.queue_server_change(acc, id, ChangeAction::Flag).unwrap());
        let p = s.pending_server_changes(acc, None).unwrap();
        assert_eq!(
            p.iter().map(|c| c.action).collect::<Vec<_>>(),
            vec![ChangeAction::Unseen, ChangeAction::Flag]
        );
        assert_eq!(
            (p[0].folder.as_str(), p[0].uidvalidity, p[0].uid),
            ("INBOX", 3, 1)
        );
        assert!(s.queue_server_change(acc, id, ChangeAction::Trash).unwrap());
        let p = s.pending_server_changes(acc, Some("INBOX")).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].action, ChangeAction::Trash);
    }

    #[test]
    fn imported_mail_has_no_server_copy() {
        let mut s = Store::open_in_memory().unwrap();
        let acc = s.ensure_account("jan@firma.pl", "").unwrap();
        let raw = b"Message-ID: <x@y>\r\nSubject: Imp\r\nFrom: a@b.pl\r\n\r\nbody\r\n";
        crate::import::import_into(&mut s, acc, raw, "Import").unwrap();
        let id = s.list_messages(acc, "Import", None, 10).unwrap()[0].id;
        assert_eq!(s.message_location(acc, id).unwrap(), None);
        assert!(!s.queue_server_change(acc, id, ChangeAction::Trash).unwrap());
    }
}
