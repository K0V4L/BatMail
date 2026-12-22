//! SmartBat: a notepad kept in the database, so notes are encrypted and backed up with the mail.

use crate::{store::Store, Error, Result};
use rusqlite::params;
use serde::Serialize;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    body TEXT NOT NULL,
    updated_ts INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub id: i64,
    pub body: String,
    pub updated_ts: i64,
}

impl Store {
    /// Notes, the most recently edited first.
    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, body, updated_ts FROM notes ORDER BY updated_ts DESC, id DESC")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Note {
                    id: r.get(0)?,
                    body: r.get(1)?,
                    updated_ts: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(rows)
    }

    /// Adds a note (`id` None) or changes one. A deleted note is not brought back.
    pub fn save_note(&self, id: Option<i64>, body: &str) -> Result<i64> {
        let Some(id) = id else {
            self.conn
                .execute("INSERT INTO notes(body) VALUES (?1)", [body])?;
            return Ok(self.conn.last_insert_rowid());
        };
        let changed = self.conn.execute(
            "UPDATE notes SET body = ?2, updated_ts = strftime('%s','now') WHERE id = ?1",
            params![id, body],
        )?;
        if changed == 0 {
            return Err(Error::Invalid("nie ma takiej notatki".into()));
        }
        Ok(id)
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_kept_changed_and_deleted() {
        let store = Store::open_in_memory().unwrap();
        let a = store.save_note(None, "Lista zakupów\n- chleb").unwrap();
        let b = store.save_note(None, "Druga").unwrap();
        assert_eq!(store.save_note(Some(a), "Lista\n- mleko").unwrap(), a);
        let list = store.list_notes().unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|n| n.id == a && n.body.contains("mleko")));
        store.delete_note(b).unwrap();
        assert_eq!(store.list_notes().unwrap().len(), 1);
        assert!(store.save_note(Some(b), "wraca").is_err());
    }
}
