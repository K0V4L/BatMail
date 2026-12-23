//! Changes made in StormBox that have to reach the server: read/unread, star, and deleting.
//!
//! A change is saved locally first (so it survives a crash or a missing connection) and pushed by
//! the next sync of its folder, before the server's state is read back; until then the local
//! state wins. Nothing is ever deleted on the server unless the user asked for it explicitly.

use crate::{
    store::{GmailMeta, Store},
    Error, Result,
};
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
    /// Gmail: add the label named by the change's `arg`.
    Label,
    /// Gmail: remove the label named by `arg`.
    Unlabel,
    /// Plain IMAP (and Gmail's Spam): move to the folder whose local label is `arg`.
    Move,
    /// Plain IMAP: copy to the folder whose local label is `arg`.
    Copy,
}

/// What the server behind an account can store, which decides how labels and moves are sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerMode {
    /// No server (demo, imported mail), or one that keeps no folders and flags (POP3).
    #[default]
    Local,
    /// Labels are kept per message. `keep_read`: "mark downloaded mail as read on Gmail" is on,
    /// so an "unread" set here is not sent.
    Gmail { keep_read: bool },
    /// A message is in exactly one folder; labels beyond that exist only in StormBox.
    Imap,
}

/// Names the UI uses for its own views; a server folder must not hide behind them.
pub const VIRTUAL_LABELS: [&str; 5] = ["ALL", "STARRED", "UNREAD", "PARKED", "ATTACHMENTS"];
/// Labels Gmail sets itself: they cannot be added or removed with a label change.
const GMAIL_FIXED: [&str; 4] = ["SENT", "DRAFT", "SPAM", "TRASH"];

/// A label Gmail accepts in a label change.
fn gmail_label(label: &str) -> bool {
    label == "INBOX" || check_folder_name(label).is_ok()
}

/// Checks a folder name typed by the user or written in a filter.
pub fn check_folder_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().any(char::is_control)
        || name.starts_with('\\')
        || name.split('/').any(|part| part.trim().is_empty())
    {
        return Err(Error::Invalid("niepoprawna nazwa folderu".into()));
    }
    let upper = name.to_uppercase();
    if VIRTUAL_LABELS.contains(&upper.as_str())
        || GMAIL_FIXED.contains(&upper.as_str())
        || upper == "INBOX"
        || upper == "[GMAIL]"
        || upper.starts_with("[GMAIL]/")
    {
        return Err(Error::Invalid(format!("nazwa „{name}” jest zastrzeżona")));
    }
    Ok(name)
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
            Self::Label => "label",
            Self::Unlabel => "unlabel",
            Self::Move => "move",
            Self::Copy => "copy",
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
            "label" => Self::Label,
            "unlabel" => Self::Unlabel,
            "move" => Self::Move,
            "copy" => Self::Copy,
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
            Self::Label => Some(Self::Unlabel),
            Self::Unlabel => Some(Self::Label),
            Self::Trash | Self::Delete | Self::Move | Self::Copy => None,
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
    /// Label or target folder of `Label`, `Unlabel` and `Move`; otherwise empty.
    pub arg: String,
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
        self.queue_server_change_arg(account_id, message_id, action, "")
    }

    /// As [`Store::queue_server_change`], for changes that name a label or folder. A later move
    /// replaces a pending one.
    pub fn queue_server_change_arg(
        &mut self,
        account_id: i64,
        message_id: i64,
        action: ChangeAction,
        arg: &str,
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
                 AND uidvalidity = ?3 AND uid = ?4 AND gm_msgid = ?5 AND action = ?6
                 AND (arg = ?7 OR ?6 = 'move')",
                params![
                    account_id,
                    loc.folder,
                    loc.uidvalidity,
                    loc.uid,
                    loc.gm_msgid as i64,
                    a,
                    arg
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
            "INSERT INTO server_changes(account_id, folder, uidvalidity, uid, gm_msgid, action, arg)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                account_id,
                loc.folder,
                loc.uidvalidity,
                loc.uid,
                loc.gm_msgid as i64,
                action.as_str(),
                arg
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
            "SELECT id, folder, uidvalidity, uid, gm_msgid, action, attempts, last_error, arg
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
                    r.get::<_, String>(8)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(
                |(id, folder, uidvalidity, uid, gm, action, attempts, last_error, arg)| {
                    Some(ServerChange {
                        id,
                        folder,
                        uidvalidity,
                        uid,
                        gm_msgid: gm as u64,
                        action: ChangeAction::parse(&action)?,
                        arg,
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
            // uid 0: moved here, new UID not known yet (see `relocate`).
            .prepare("SELECT uid FROM messages WHERE folder_id = ?1 AND uid <= ?2 AND uid > 0")?;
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

    /// Adds and removes labels here and queues the same change for the server.
    ///
    /// - Gmail: labels are sent as they are (removing `INBOX` archives the message).
    /// - Plain IMAP: a message is in one folder. Adding a label while removing that folder is a
    ///   move; other added labels are kept in StormBox only and survive a sync. Removing the
    ///   folder without naming another one is ignored.
    /// - No server: local only.
    ///
    /// Returns whether anything changed.
    pub fn change_labels(
        &mut self,
        account_id: i64,
        message_id: i64,
        mode: ServerMode,
        add: &[String],
        remove: &[String],
    ) -> Result<bool> {
        let on_server = self.message_location(account_id, message_id)?.is_some();
        let mode = if on_server { mode } else { ServerMode::Local };
        let mut changed = false;
        let mut add: Vec<&str> = add.iter().map(|l| l.trim()).collect();
        add.retain(|l| !l.is_empty() && !VIRTUAL_LABELS.contains(l) && !l.starts_with('\\'));
        let mut remove: Vec<&str> = remove.iter().map(String::as_str).collect();
        if mode == ServerMode::Imap {
            let own: Option<String> = self
                .conn
                .query_row(
                    "SELECT label FROM message_labels WHERE message_id = ?1 AND local = 0",
                    [message_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(own) = own.filter(|o| remove.contains(&o.as_str())) {
                remove.retain(|l| *l != own);
                if let Some(i) = add.iter().position(|l| {
                    *l != own && (gmail_label(l) || matches!(*l, "SENT" | "DRAFT" | "SPAM"))
                }) {
                    let target = add.remove(i);
                    self.conn.execute(
                        "DELETE FROM message_labels WHERE message_id = ?1 AND label = ?2",
                        params![message_id, own],
                    )?;
                    self.put_label(message_id, target, false)?;
                    self.queue_server_change_arg(
                        account_id,
                        message_id,
                        ChangeAction::Move,
                        target,
                    )?;
                    changed = true;
                }
            }
        }
        for label in add {
            let gmail = matches!(mode, ServerMode::Gmail { .. }) && gmail_label(label);
            if self.message_has_label(account_id, message_id, label)? {
                continue;
            }
            self.put_label(message_id, label, !gmail)?;
            if gmail {
                self.queue_server_change_arg(account_id, message_id, ChangeAction::Label, label)?;
            }
            changed = true;
        }
        for label in remove {
            let local: Option<bool> = self
                .conn
                .query_row(
                    "SELECT local FROM message_labels WHERE message_id = ?1 AND label = ?2",
                    params![message_id, label],
                    |r| r.get(0),
                )
                .optional()?;
            let gmail = matches!(mode, ServerMode::Gmail { .. });
            match local {
                None => continue,
                // Gmail puts these back itself; removing them here would only last until a sync.
                Some(false) if gmail && !gmail_label(label) => continue,
                Some(false) if gmail => {
                    self.queue_server_change_arg(
                        account_id,
                        message_id,
                        ChangeAction::Unlabel,
                        label,
                    )?;
                }
                // The folder of a plain IMAP message.
                Some(false) if mode == ServerMode::Imap => continue,
                _ => {}
            }
            self.conn.execute(
                "DELETE FROM message_labels WHERE message_id = ?1 AND label = ?2",
                params![message_id, label],
            )?;
            changed = true;
        }
        Ok(changed)
    }

    fn put_label(&self, message_id: i64, label: &str, local: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO message_labels(message_id, label, local) VALUES (?1, ?2, ?3)
             ON CONFLICT(message_id, label) DO UPDATE SET local = min(local, excluded.local)",
            params![message_id, label, local],
        )?;
        Ok(())
    }

    /// Moves a message from the folder it is shown in (`from`; a virtual folder means the inbox)
    /// to `to`. Spam on Gmail is a real folder, so moving into or out of it is a server move.
    pub fn move_message(
        &mut self,
        account_id: i64,
        message_id: i64,
        mode: ServerMode,
        from: &str,
        to: &str,
    ) -> Result<bool> {
        if from == to {
            return Ok(false);
        }
        if VIRTUAL_LABELS.contains(&to) || to == "TRASH" {
            return Err(Error::Invalid("do tego folderu nie można przenosić".into()));
        }
        let gmail = matches!(mode, ServerMode::Gmail { .. });
        if gmail && matches!(to, "SENT" | "DRAFT") {
            return Err(Error::Invalid(
                "Gmail sam decyduje, co jest w tym folderze".into(),
            ));
        }
        let on_server = self.message_location(account_id, message_id)?.is_some();
        let in_spam = self.message_has_label(account_id, message_id, "SPAM")?;
        if gmail && on_server && (to == "SPAM" || in_spam) {
            self.conn.execute(
                "DELETE FROM message_labels WHERE message_id = ?1 AND local = 0",
                [message_id],
            )?;
            self.put_label(message_id, to, false)?;
            return self.queue_server_change_arg(account_id, message_id, ChangeAction::Move, to);
        }
        let own: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT label FROM message_labels WHERE message_id = ?1 AND local = 0")?;
            let v = stmt
                .query_map([message_id], |r| r.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            v
        };
        let mut remove = vec!["INBOX".to_string(), from.to_string()];
        if mode == ServerMode::Imap {
            remove.extend(own);
        }
        remove.retain(|l| l != to);
        self.change_labels(account_id, message_id, mode, &[to.to_string()], &remove)
    }

    /// Puts a copy in the folder `to`. Gmail and mail without a server get the label; on plain
    /// IMAP the server copies the message, and the copy arrives with the next sync. It is noted
    /// by Message-ID, so that the filters leave it alone (see `is_filter_copy`).
    pub fn copy_message(
        &mut self,
        account_id: i64,
        message_id: i64,
        mode: ServerMode,
        to: &str,
    ) -> Result<bool> {
        if mode != ServerMode::Imap || self.message_location(account_id, message_id)?.is_none() {
            return self.change_labels(account_id, message_id, mode, &[to.to_string()], &[]);
        }
        let rfc_id: String = self.conn.query_row(
            "SELECT rfc_message_id FROM messages WHERE id = ?1",
            [message_id],
            |r| r.get(0),
        )?;
        if rfc_id.is_empty() || self.message_has_label(account_id, message_id, to)? {
            return Ok(false);
        }
        let there: bool = self
            .conn
            .prepare(
                "SELECT 1 FROM messages m JOIN message_labels l ON l.message_id = m.id
                 WHERE m.account_id = ?1 AND m.rfc_message_id = ?2 AND l.label = ?3",
            )?
            .exists(params![account_id, rfc_id, to])?;
        if there {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO filter_copies(account_id, rfc_message_id) VALUES (?1, ?2)",
            params![account_id, rfc_id],
        )?;
        self.queue_server_change_arg(account_id, message_id, ChangeAction::Copy, to)
    }

    /// Whether filters made copies of the message with this Message-ID.
    pub(crate) fn is_filter_copy(&self, account_id: i64, rfc_id: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare("SELECT 1 FROM filter_copies WHERE account_id = ?1 AND rfc_message_id = ?2")?
            .exists(params![account_id, rfc_id])?)
    }

    /// After a server move: the local copy (with its colour, parking and filter history) follows
    /// the message to its new folder instead of being downloaded again as new mail. Without the
    /// new UID (no `COPYUID`) it waits there with UID 0 until the next sync finds it by
    /// Message-ID; without a Message-ID the copy is dropped and downloaded again.
    pub fn relocate(
        &mut self,
        account_id: i64,
        gm_msgid: u64,
        folder: &str,
        new: Option<(u32, u32)>,
    ) -> Result<()> {
        let row: Option<(i64, String, String, u32)> = self
            .conn
            .query_row(
                "SELECT m.id, m.rfc_message_id, f.name, m.uid FROM messages m
                 JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1 AND m.gm_msgid = ?2",
                params![account_id, gm_msgid as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((id, rfc_id, old_folder, old_uid)) = row else {
            return Ok(());
        };
        let folder_id = self.ensure_folder(account_id, folder)?;
        let (validity, last_uid) = self.folder_state(folder_id)?;
        let mut uid = 0;
        if let Some((new_validity, new_uid)) = new {
            if validity == 0 {
                self.set_folder_state(folder_id, new_validity, last_uid)?;
            }
            if validity == 0 || validity == new_validity {
                uid = new_uid;
            }
        }
        // Gmail's own id stays with the message; a plain IMAP id is made of folder and UID.
        let own_id = gm_msgid != crate::imap::synthetic_msgid(&old_folder, old_uid);
        if uid == 0 && rfc_id.is_empty() && !own_id {
            let tx = self.conn.transaction()?;
            tx.execute("DELETE FROM messages_fts WHERE rowid = ?1", [id])?;
            tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
            tx.commit()?;
            return Ok(());
        }
        let new_msgid = if own_id {
            gm_msgid as i64
        } else if uid == 0 {
            -id
        } else {
            crate::imap::synthetic_msgid(folder, uid) as i64
        };
        self.conn.execute(
            "UPDATE messages SET folder_id = ?2, uid = ?3, gm_msgid = ?4 WHERE id = ?1",
            params![id, folder_id, uid, new_msgid],
        )?;
        Ok(())
    }

    /// Gives a message moved here without a known UID (see [`Store::relocate`]) the UID and id
    /// of the server message with the same Message-ID.
    pub fn adopt_moved(
        &self,
        folder_id: i64,
        meta: &GmailMeta,
        rfc_message_id: &str,
    ) -> Result<()> {
        if !rfc_message_id.is_empty() {
            self.conn.execute(
                "UPDATE OR IGNORE messages SET uid = ?2, gm_msgid = ?3 WHERE id =
                 (SELECT id FROM messages WHERE folder_id = ?1 AND uid = 0 AND gm_msgid < 0
                  AND rfc_message_id = ?4 ORDER BY id LIMIT 1)",
                params![folder_id, meta.uid, meta.gm_msgid as i64, rfc_message_id],
            )?;
        }
        Ok(())
    }

    // ---------- folders ----------

    /// Marks every message shown in a folder as read; returns how many were unread.
    pub fn mark_label_read(
        &mut self,
        account_id: i64,
        label: &str,
        mode: ServerMode,
    ) -> Result<usize> {
        let ids: Vec<i64> = self
            .list_messages(account_id, label, None, u32::MAX)?
            .into_iter()
            .filter(|m| !m.seen)
            .map(|m| m.id)
            .collect();
        for id in &ids {
            self.set_seen(*id, true)?;
            if mode != ServerMode::Local {
                self.queue_server_change(account_id, *id, ChangeAction::Seen)?;
            }
        }
        Ok(ids.len())
    }

    /// Remembers which folders (Gmail: labels) the server has, so empty ones are shown too.
    pub fn set_server_folders(&mut self, account_id: i64, labels: &[String]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM known_folders WHERE account_id = ?1 AND local = 0",
            [account_id],
        )?;
        for l in labels {
            tx.execute(
                "INSERT INTO known_folders(account_id, label, local) VALUES (?1, ?2, 0)
                 ON CONFLICT(account_id, label) DO UPDATE SET local = 0",
                params![account_id, l],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn add_known_folder(&self, account_id: i64, label: &str, local: bool) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO known_folders(account_id, label, local) VALUES (?1, ?2, ?3)",
            params![account_id, label, local],
        )?;
        Ok(())
    }

    /// Renames a label here, with the ones nested under it (`name/…`).
    pub fn rename_label(
        &mut self,
        account_id: i64,
        old: &str,
        new: &str,
        delimiter: &str,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let old_prefix = format!("{old}{delimiter}");
        let new_prefix = format!("{new}{delimiter}");
        // substr instead of LIKE: a folder name may contain % and _.
        for (table, filter) in [
            (
                "message_labels",
                "message_id IN (SELECT id FROM messages WHERE account_id = ?1)",
            ),
            ("known_folders", "account_id = ?1"),
        ] {
            tx.execute(
                &format!("UPDATE OR REPLACE {table} SET label = ?3 WHERE {filter} AND label = ?2"),
                params![account_id, old, new],
            )?;
            tx.execute(
                &format!(
                    "UPDATE OR REPLACE {table} SET label = ?3 || substr(label, length(?2) + 1)
                     WHERE {filter} AND substr(label, 1, length(?2)) = ?2"
                ),
                params![account_id, old_prefix, new_prefix],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// After a plain IMAP folder was renamed on the server: its messages keep their local copies.
    /// Their ids are made from the folder name, so they are computed again.
    pub fn rename_server_folder(
        &mut self,
        account_id: i64,
        old: &str,
        new: &str,
        delimiter: &str,
    ) -> Result<()> {
        let prefix = format!("{old}{delimiter}");
        let folders: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, name FROM folders WHERE account_id = ?1")?;
            let v = stmt
                .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            v
        };
        let tx = self.conn.transaction()?;
        for (id, name) in folders {
            let renamed = if name == old {
                new.to_string()
            } else if let Some(rest) = name.strip_prefix(&prefix) {
                format!("{new}{delimiter}{rest}")
            } else {
                continue;
            };
            tx.execute(
                "UPDATE folders SET name = ?2 WHERE id = ?1",
                params![id, renamed],
            )?;
            let high = |n: &str| crate::imap::synthetic_msgid(n, 0) as i64;
            for table in ["messages", "deleted_messages"] {
                tx.execute(
                    &format!(
                        "UPDATE OR REPLACE {table} SET gm_msgid = ?3 | (gm_msgid & 4294967295)
                         WHERE account_id = ?1 AND gm_msgid > 0
                         AND (gm_msgid & ~4294967295) = ?2"
                    ),
                    params![account_id, high(&name), high(&renamed)],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Forgets a folder that is gone. Messages stay in the account; they only lose the label.
    pub fn remove_label(&mut self, account_id: i64, label: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM message_labels WHERE label = ?2
             AND message_id IN (SELECT id FROM messages WHERE account_id = ?1)",
            params![account_id, label],
        )?;
        tx.execute(
            "DELETE FROM known_folders WHERE account_id = ?1 AND label = ?2",
            params![account_id, label],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// In the Trash of StormBox or of the server.
    pub fn in_trash(&self, account_id: i64, message_id: i64) -> Result<bool> {
        let here: bool = self
            .conn
            .prepare("SELECT 1 FROM messages WHERE id = ?1 AND trashed = 1")?
            .exists([message_id])?;
        Ok(here || self.message_has_label(account_id, message_id, "TRASH")?)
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

    const ALL_MAIL: &str = "[Gmail]/All Mail";
    const GMAIL: ServerMode = ServerMode::Gmail { keep_read: true };

    fn filters(actions: &str) -> Vec<crate::filters::Filter> {
        serde_json::from_str(&format!(
            r#"[{{"id":"f","conditions":[{{"type":"text","field":"subject","op":"contains","value":"faktura"}}],"actions":{actions}}}]"#
        ))
        .unwrap()
    }

    fn labels_of(s: &Store, acc: i64) -> Vec<String> {
        s.list_labels(acc)
            .unwrap()
            .into_iter()
            .filter(|l| l.total > 0 && !VIRTUAL_LABELS.contains(&l.label.as_str()))
            .map(|l| l.label)
            .collect()
    }

    fn synced(folder: &str, m: Vec<crate::sync::FetchedMessage>) -> (Store, i64, FakeServer) {
        let mut s = Store::open_in_memory().unwrap();
        let acc = s.ensure_account("jan@firma.pl", "").unwrap();
        let mut srv = FakeServer {
            validity: 3,
            messages: m,
            ..Default::default()
        };
        sync_folder(&mut s, &mut srv, acc, folder).unwrap();
        (s, acc, srv)
    }

    #[test]
    fn filter_labels_and_star_reach_gmail_and_survive_the_next_sync() {
        let (mut s, acc, mut srv) = synced(
            ALL_MAIL,
            vec![msg(1, 10, "Faktura", "x", &["INBOX"], false)],
        );
        let f = filters(r#"[{"type":"move_to","label":"Faktury"},{"type":"star"}]"#);
        s.run_filters_on(acc, &f, GMAIL).unwrap();
        assert_eq!(labels_of(&s, acc), ["Faktury"]);
        for _ in 0..2 {
            let r = sync_folder(&mut s, &mut srv, acc, ALL_MAIL).unwrap();
            assert_eq!(r.push_error, None);
            assert_eq!(labels_of(&s, acc), ["Faktury"]);
            assert_eq!(s.list_messages(acc, "STARRED", None, 9).unwrap().len(), 1);
        }
        assert_eq!(srv.messages[0].meta.labels, ["Faktury"]);
        assert!(srv.messages[0].meta.starred);
        // A second run has nothing left to change or send.
        assert_eq!(s.run_filters_on(acc, &f, GMAIL).unwrap().changed, 0);
        assert!(s.pending_server_changes(acc, None).unwrap().is_empty());
    }

    #[test]
    fn a_refused_label_keeps_the_local_state_and_does_not_block_other_changes() {
        let (mut s, acc, mut srv) = synced(
            ALL_MAIL,
            vec![msg(1, 10, "Faktura", "x", &["INBOX"], false)],
        );
        srv.refuse_labels = true;
        let f = filters(r#"[{"type":"add_label","label":"Zła"},{"type":"star"}]"#);
        s.run_filters_on(acc, &f, GMAIL).unwrap();
        let id = s.list_messages(acc, "INBOX", None, 9).unwrap()[0].id;
        s.queue_server_change(acc, id, ChangeAction::Seen).unwrap();
        let r = sync_folder(&mut s, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(r.push_error.is_some());
        assert_eq!(r.pushed, 2, "seen and star went through");
        assert_eq!(labels_of(&s, acc), ["INBOX", "Zła"]);
        let p = s.pending_server_changes(acc, None).unwrap();
        assert_eq!((p.len(), p[0].action), (1, ChangeAction::Label));
    }

    #[test]
    fn opposite_label_changes_cancel_per_label() {
        let (mut s, acc, _) = synced(ALL_MAIL, vec![msg(1, 10, "A", "x", &["INBOX", "X"], false)]);
        let id = s.list_messages(acc, "INBOX", None, 9).unwrap()[0].id;
        let l = |x: &str| vec![x.to_string()];
        s.change_labels(acc, id, GMAIL, &l("Y"), &l("X")).unwrap();
        s.change_labels(acc, id, GMAIL, &l("X"), &l("Y")).unwrap();
        let p: Vec<_> = s
            .pending_server_changes(acc, None)
            .unwrap()
            .into_iter()
            .map(|c| (c.action, c.arg))
            .collect();
        assert_eq!(
            p,
            [
                (ChangeAction::Label, "X".into()),
                (ChangeAction::Unlabel, "Y".into())
            ]
        );
        // Names that are not labels on Gmail stay here and are never sent.
        s.change_labels(acc, id, GMAIL, &l("[Gmail]/Zły"), &[])
            .unwrap();
        assert_eq!(s.pending_server_changes(acc, None).unwrap().len(), 2);
    }

    /// A message of a plain IMAP account, whose id is made of the folder name and the UID.
    fn plain(folder: &str, uid: u32) -> crate::sync::FetchedMessage {
        let mut m = msg(uid, 10, "Faktura", "x", &[folder], false);
        m.meta.gm_msgid = crate::imap::synthetic_msgid(folder, uid);
        m
    }

    /// Moves on plain IMAP keep the local copy (colour, parking, filter history), whether or not
    /// the server reports the new UID.
    #[test]
    fn imap_move_carries_the_local_copy_along() {
        for report_uids in [true, false] {
            let (mut s, acc, mut srv) = synced("INBOX", vec![plain("INBOX", 5)]);
            let id = s.list_messages(acc, "INBOX", None, 9).unwrap()[0].id;
            s.set_message_parked(id, true).unwrap();
            s.set_seen(id, true).unwrap();
            srv.report_uids = report_uids;
            let f = filters(r#"[{"type":"move_to","label":"Faktury"}]"#);
            s.run_filters_on(acc, &f, ServerMode::Imap).unwrap();
            assert_eq!(labels_of(&s, acc), ["Faktury"]);
            let r = sync_folder(&mut s, &mut srv, acc, "INBOX").unwrap();
            assert_eq!((r.pushed, r.removed), (1, 0));
            assert_eq!(srv.moved.len(), 1);
            // The target folder now holds the message under a new UID.
            let mut target = FakeServer {
                validity: 9,
                messages: srv.moved.clone(),
                ..Default::default()
            };
            for _ in 0..2 {
                let r = sync_folder(&mut s, &mut target, acc, "Faktury").unwrap();
                assert_eq!((r.added, r.removed), (0, 0), "report_uids={report_uids}");
                let rows = s.list_messages(acc, "Faktury", None, 9).unwrap();
                assert_eq!(rows.len(), 1);
                assert_eq!((rows[0].id, rows[0].parked), (id, true));
            }
            let loc = s.message_location(acc, id).unwrap().unwrap();
            assert_eq!((loc.folder.as_str(), loc.uid), ("Faktury", 77));
        }
    }

    #[test]
    fn a_filter_copy_on_imap_is_made_once_and_the_copy_is_not_filtered() {
        let (mut s, acc, mut srv) = synced("INBOX", vec![plain("INBOX", 5)]);
        let f = filters(r#"[{"type":"copy_to","label":"Kopie"}]"#);
        s.run_filters_on(acc, &f, ServerMode::Imap).unwrap();
        s.run_filters_on(acc, &f, ServerMode::Imap).unwrap();
        sync_folder(&mut s, &mut srv, acc, "INBOX").unwrap();
        assert_eq!(srv.copied, [("Kopie".to_string(), 5)]);
        assert_eq!(labels_of(&s, acc), ["INBOX"]);
        // The copy arrives as a message of its own.
        let mut target = FakeServer {
            validity: 9,
            messages: vec![plain("Kopie", 5)],
            ..Default::default()
        };
        sync_folder(&mut s, &mut target, acc, "Kopie").unwrap();
        let copy = s.list_messages(acc, "Kopie", None, 9).unwrap()[0].id;
        let run = crate::sorting::apply_event_on(
            &mut s,
            acc,
            &filters(r#"[{"type":"star"}]"#),
            crate::filters::Category::Incoming,
            &[copy],
            &[],
            0,
            ServerMode::Imap,
        )
        .unwrap();
        assert_eq!((run.processed, run.changed), (1, 0));
        s.run_filters_on(acc, &f, ServerMode::Imap).unwrap();
        assert!(s.pending_server_changes(acc, None).unwrap().is_empty());
        // On Gmail a copy is one more label.
        let (mut g, acc, _) = synced(
            ALL_MAIL,
            vec![msg(5, 10, "Faktura", "x", &["INBOX"], false)],
        );
        g.run_filters_on(acc, &f, GMAIL).unwrap();
        assert_eq!(labels_of(&g, acc), ["INBOX", "Kopie"]);
    }

    #[test]
    fn labels_kept_only_here_survive_an_imap_sync() {
        let (mut s, acc, mut srv) =
            synced("INBOX", vec![msg(5, 10, "Faktura", "x", &["INBOX"], false)]);
        let f = filters(
            r#"[{"type":"add_label","label":"Ważne"},{"type":"remove_label","label":"Inne"}]"#,
        );
        s.run_filters_on(acc, &f, ServerMode::Imap).unwrap();
        sync_folder(&mut s, &mut srv, acc, "INBOX").unwrap();
        assert_eq!(labels_of(&s, acc), ["INBOX", "Ważne"]);
        assert!(srv.applied.is_empty() && srv.moved.is_empty());
    }

    #[test]
    fn gmail_spam_moves_both_ways_keep_gmails_id() {
        let (mut s, acc, mut srv) = synced(
            ALL_MAIL,
            vec![msg(5, 10, "Reklama", "x", &["INBOX"], false)],
        );
        srv.report_uids = true;
        let id = s.list_messages(acc, "INBOX", None, 9).unwrap()[0].id;
        assert!(s.move_message(acc, id, GMAIL, "INBOX", "SPAM").unwrap());
        assert_eq!(labels_of(&s, acc), ["SPAM"]);
        assert!(s.list_messages(acc, "ALL", None, 9).unwrap().is_empty());
        assert!(s.list_messages(acc, "UNREAD", None, 9).unwrap().is_empty());
        let r = sync_folder(&mut s, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!((r.pushed, r.removed), (1, 0));
        let loc = s.message_location(acc, id).unwrap().unwrap();
        assert_eq!((loc.folder.as_str(), loc.gm_msgid), ("SPAM", 1005));
        assert!(s.move_message(acc, id, GMAIL, "SPAM", "INBOX").unwrap());
        let p = s.pending_server_changes(acc, Some("SPAM")).unwrap();
        assert_eq!(
            (p[0].action, p[0].arg.as_str()),
            (ChangeAction::Move, "INBOX")
        );
    }

    #[test]
    fn renaming_an_imap_folder_keeps_its_messages() {
        let (mut s, acc, _) = synced("Stare", vec![msg(5, 10, "A", "x", &["Stare"], false)]);
        s.conn
            .execute(
                "UPDATE messages SET gm_msgid = ?1",
                [crate::imap::synthetic_msgid("Stare", 5) as i64],
            )
            .unwrap();
        s.set_server_folders(
            acc,
            &["Stare".into(), "Stare.2025".into(), "Stare_x".into()],
        )
        .unwrap();
        s.rename_server_folder(acc, "Stare", "Nowe", ".").unwrap();
        s.rename_label(acc, "Stare", "Nowe", ".").unwrap();
        let id = s.list_messages(acc, "Nowe", None, 9).unwrap()[0].id;
        let loc = s.message_location(acc, id).unwrap().unwrap();
        assert_eq!(loc.folder, "Nowe");
        assert_eq!(loc.gm_msgid, crate::imap::synthetic_msgid("Nowe", 5));
        let all: Vec<String> = s
            .list_labels(acc)
            .unwrap()
            .into_iter()
            .map(|l| l.label)
            .filter(|l| l.contains('e'))
            .collect();
        assert_eq!(all, ["Nowe", "Nowe.2025", "Stare_x"]);
    }

    #[test]
    fn folder_names_are_checked() {
        for bad in [
            "",
            " ",
            "inbox",
            "Trash",
            "All",
            "[Gmail]/X",
            "\\Seen",
            "a\r\nb",
            "a//b",
        ] {
            assert!(check_folder_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(check_folder_name(" Klienci/Łódź ").unwrap(), "Klienci/Łódź");
    }

    #[test]
    fn a_queue_from_version_12_is_kept() {
        let path = std::env::temp_dir().join(format!("batmail-v12-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let s = Store::open(&path).unwrap();
            let acc = s.ensure_account("jan@firma.pl", "").unwrap();
            s.conn
                .execute_batch(&format!(
                    "DROP TABLE server_changes; DROP TABLE known_folders;
                     ALTER TABLE message_labels DROP COLUMN local;
                     CREATE TABLE server_changes (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL,
                       folder TEXT NOT NULL, uidvalidity INTEGER NOT NULL, uid INTEGER NOT NULL,
                       gm_msgid INTEGER NOT NULL,
                       action TEXT NOT NULL CHECK (action IN ('seen','unseen','flag','unflag','trash','delete')),
                       attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT NOT NULL DEFAULT '',
                       created_ts INTEGER NOT NULL DEFAULT 0);
                     INSERT INTO server_changes(account_id, folder, uidvalidity, uid, gm_msgid, action)
                       VALUES ({acc}, 'INBOX', 3, 7, 1007, 'flag');
                     PRAGMA user_version = 12;"
                ))
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        let acc = s.ensure_account("jan@firma.pl", "").unwrap();
        let p = s.pending_server_changes(acc, None).unwrap();
        assert_eq!(
            (p[0].action, p[0].uid, p[0].arg.as_str()),
            (ChangeAction::Flag, 7, "")
        );
        drop(s);
        let _ = std::fs::remove_file(&path);
    }
}
