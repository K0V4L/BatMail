//! Messages being written, kept locally until they are sent or discarded.
//!
//! The composer's fields are an opaque JSON document; attachments are stored apart from it, so
//! that saving while typing does not rewrite megabytes of files.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::{store::Store, Error, Result};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS drafts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    payload_json TEXT NOT NULL,
    files_json TEXT NOT NULL DEFAULT '[]',
    updated_ts INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
";

/// A draft without its attachments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DraftRow {
    pub id: i64,
    pub payload_json: String,
    pub updated_ts: i64,
}

impl Store {
    /// Adds a draft (`id` None) or replaces an existing one. `files_json` None keeps its files.
    /// A draft that is gone (sent or discarded) is not brought back: that is an error.
    pub fn save_draft(
        &self,
        account_id: i64,
        id: Option<i64>,
        payload_json: &str,
        files_json: Option<&str>,
    ) -> Result<i64> {
        let Some(id) = id else {
            self.conn.execute(
                "INSERT INTO drafts(account_id, payload_json, files_json) VALUES (?1, ?2, ?3)",
                params![account_id, payload_json, files_json.unwrap_or("[]")],
            )?;
            return Ok(self.conn.last_insert_rowid());
        };
        let changed = self.conn.execute(
            "UPDATE drafts SET payload_json = ?2, files_json = COALESCE(?3, files_json),
                 updated_ts = strftime('%s','now') WHERE id = ?1",
            params![id, payload_json, files_json],
        )?;
        if changed == 0 {
            return Err(Error::Server("nie ma takiego szkicu".into()));
        }
        Ok(id)
    }

    /// Drafts of the account, the most recently edited first.
    pub fn list_drafts(&self, account_id: i64) -> Result<Vec<DraftRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, payload_json, updated_ts FROM drafts WHERE account_id = ?1 AND outbox_id IS NULL
             ORDER BY updated_ts DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([account_id], |r| {
                Ok(DraftRow {
                    id: r.get(0)?,
                    payload_json: r.get(1)?,
                    updated_ts: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Attachments of a draft as the JSON they were saved with.
    pub fn draft_files(&self, id: i64) -> Result<String> {
        self.conn
            .query_row("SELECT files_json FROM drafts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::Server("nie ma takiego szkicu".into()))
    }

    pub fn delete_draft(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM drafts WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_are_saved_updated_and_removed_per_account() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x", "").unwrap();
        let b = s.ensure_account("b@x", "").unwrap();
        let id = s.save_draft(a, None, r#"{"n":1}"#, Some("[1]")).unwrap();
        s.save_draft(b, None, "{}", None).unwrap();

        // Text saved again without files keeps the files.
        assert_eq!(s.save_draft(a, Some(id), r#"{"n":2}"#, None).unwrap(), id);
        assert_eq!(s.draft_files(id).unwrap(), "[1]");
        s.save_draft(a, Some(id), r#"{"n":3}"#, Some("[]")).unwrap();
        assert_eq!(s.draft_files(id).unwrap(), "[]");
        let list = s.list_drafts(a).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].payload_json, r#"{"n":3}"#);

        // A late autosave must not resurrect a sent draft, nor may its id be reused.
        s.delete_draft(id).unwrap();
        assert!(s.save_draft(a, Some(id), "{}", None).is_err());
        assert!(s.draft_files(id).is_err());
        assert_ne!(s.save_draft(a, None, "{}", None).unwrap(), id);

        s.delete_account(b).unwrap();
        assert!(s.list_drafts(b).unwrap().is_empty());
        assert_eq!(s.list_drafts(a).unwrap().len(), 1);
    }
}
