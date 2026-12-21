//! The key/certificate store (one for the whole app, like the address book in The Bat!).

use super::{KeyInfo, KeyMeta};
use crate::{store::Store, Error, Result};
use rusqlite::{params, OptionalExtension};

pub(crate) struct KeyRow {
    pub id: i64,
    pub kind: String,
    pub fingerprint: String,
    pub emails: Vec<String>,
    pub public: Vec<u8>,
    pub secret: Option<Vec<u8>>,
    pub source: String,
}

fn split_emails(s: String) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

impl Store {
    /// Adds a key, or refreshes the public part of one already stored. A private part is
    /// never dropped by importing the public key again.
    pub fn save_crypto_key(
        &self,
        kind: &str,
        meta: &KeyMeta,
        public: &[u8],
        secret: Option<&[u8]>,
        source: &str,
    ) -> Result<(i64, bool)> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM crypto_keys WHERE kind = ?1 AND fingerprint = ?2",
                params![kind, meta.fingerprint],
                |r| r.get(0),
            )
            .optional()?;
        self.conn.execute(
            "INSERT INTO crypto_keys(kind, fingerprint, emails, label, algorithm, created_ts, expires_ts,
                can_sign, can_encrypt, revoked, public_data, secret_data, source)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(kind, fingerprint) DO UPDATE SET
                emails = excluded.emails, label = excluded.label, algorithm = excluded.algorithm,
                expires_ts = excluded.expires_ts, can_sign = excluded.can_sign,
                can_encrypt = excluded.can_encrypt, revoked = MAX(revoked, excluded.revoked),
                public_data = excluded.public_data,
                secret_data = COALESCE(excluded.secret_data, secret_data),
                source = CASE WHEN excluded.source = 'signature' THEN source ELSE excluded.source END",
            params![
                kind,
                meta.fingerprint,
                meta.emails.join(" "),
                meta.label,
                meta.algorithm,
                meta.created_ts,
                meta.expires_ts,
                meta.can_sign,
                meta.can_encrypt,
                meta.revoked,
                public,
                secret,
                source
            ],
        )?;
        let id = existing.unwrap_or_else(|| self.conn.last_insert_rowid());
        Ok((id, existing.is_none()))
    }

    pub fn list_crypto_keys(&self) -> Result<Vec<KeyInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, fingerprint, emails, label, algorithm, created_ts, expires_ts,
                    can_sign, can_encrypt, revoked, secret_data IS NOT NULL, source
             FROM crypto_keys ORDER BY label COLLATE NOCASE, kind, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(KeyInfo {
                id: r.get(0)?,
                kind: r.get(1)?,
                meta: KeyMeta {
                    fingerprint: r.get(2)?,
                    emails: split_emails(r.get(3)?),
                    label: r.get(4)?,
                    algorithm: r.get(5)?,
                    created_ts: r.get(6)?,
                    expires_ts: r.get(7)?,
                    can_sign: r.get(8)?,
                    can_encrypt: r.get(9)?,
                    revoked: r.get(10)?,
                },
                has_secret: r.get(11)?,
                source: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub(crate) fn crypto_key_rows(&self) -> Result<Vec<KeyRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, fingerprint, emails, public_data, secret_data, source FROM crypto_keys
             ORDER BY created_ts DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(KeyRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                fingerprint: r.get(2)?,
                emails: split_emails(r.get(3)?),
                public: r.get(4)?,
                secret: r.get(5)?,
                source: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub(crate) fn crypto_key_row(&self, id: i64) -> Result<KeyRow> {
        self.crypto_key_rows()?
            .into_iter()
            .find(|k| k.id == id)
            .ok_or_else(|| Error::Invalid("nie znaleziono klucza".into()))
    }

    pub fn delete_crypto_key(&self, id: i64) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM crypto_keys WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(Error::Invalid("nie znaleziono klucza".into()));
        }
        Ok(())
    }

    /// The raw signed/encrypted message kept for checking or decrypting it later.
    pub fn message_security(
        &self,
        account_id: i64,
        message_id: i64,
    ) -> Result<Option<(String, Vec<u8>, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT s.kind, s.raw, m.from_email FROM message_security s JOIN messages m ON m.id = s.message_id
                 WHERE s.message_id = ?1 AND m.account_id = ?2",
                params![message_id, account_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    }
}
