//! Local SQLite cache (WAL) with an FTS5 index. Gmail model: one canonical copy of each message
//! (identified by `X-GM-MSGID`), labels in `message_labels`, threads from `X-GM-THRID`.

use crate::{
    addressbook::ContactDetails,
    filters::{norm, Filter},
    parse::ParsedMessage,
    Result,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS folders (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    uidvalidity INTEGER NOT NULL DEFAULT 0,
    last_uid INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account_id, name)
);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    uid INTEGER NOT NULL,
    gm_msgid INTEGER NOT NULL,
    gm_thrid INTEGER NOT NULL,
    rfc_message_id TEXT NOT NULL DEFAULT '',
    in_reply_to TEXT NOT NULL DEFAULT '',
    references_json TEXT NOT NULL DEFAULT '[]',
    subject TEXT NOT NULL DEFAULT '',
    from_name TEXT NOT NULL DEFAULT '',
    from_email TEXT NOT NULL DEFAULT '',
    date_ts INTEGER NOT NULL DEFAULT 0,
    snippet TEXT NOT NULL DEFAULT '',
    body_text TEXT NOT NULL DEFAULT '',
    body_html TEXT,
    has_attachments INTEGER NOT NULL DEFAULT 0,
    seen INTEGER NOT NULL DEFAULT 0,
    starred INTEGER NOT NULL DEFAULT 0,
    color TEXT,
    UNIQUE (account_id, gm_msgid)
);
CREATE INDEX IF NOT EXISTS idx_messages_thread ON messages(account_id, gm_thrid, date_ts);
CREATE INDEX IF NOT EXISTS idx_messages_folder_uid ON messages(folder_id, uid);
CREATE TABLE IF NOT EXISTS message_labels (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    -- v13: 1 = exists only in StormBox, so a sync does not remove it.
    local INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (message_id, label)
);
-- v13: folders (Gmail: labels) of the account, so empty ones are shown too.
CREATE TABLE IF NOT EXISTS known_folders (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    local INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, label)
);
CREATE INDEX IF NOT EXISTS idx_labels_label ON message_labels(label);
CREATE TABLE IF NOT EXISTS message_recipients (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('to','cc','bcc')),
    name TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL,
    domain TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_recipients_message ON message_recipients(message_id);
CREATE TABLE IF NOT EXISTS message_attachments (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    content BLOB,
    content_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_attachments_message ON message_attachments(message_id);
-- v20: one book per account, and shared ones (`account_id` NULL) seen by every account.
CREATE TABLE IF NOT EXISTS address_books (
    id INTEGER PRIMARY KEY,
    account_id INTEGER UNIQUE REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS contacts (
    id INTEGER PRIMARY KEY,
    book_id INTEGER NOT NULL REFERENCES address_books(id) ON DELETE CASCADE,
    email TEXT NOT NULL COLLATE NOCASE,
    name TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    UNIQUE (book_id, email)
);
-- v10: groups of contacts (mailing lists in The Bat!). `hidden`: members go to Bcc when used.
CREATE TABLE IF NOT EXISTS contact_groups (
    id INTEGER PRIMARY KEY,
    book_id INTEGER NOT NULL REFERENCES address_books(id) ON DELETE CASCADE,
    name TEXT NOT NULL COLLATE NOCASE,
    note TEXT NOT NULL DEFAULT '',
    hidden INTEGER NOT NULL DEFAULT 1,
    UNIQUE (book_id, name)
);
CREATE TABLE IF NOT EXISTS contact_group_members (
    group_id INTEGER NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    contact_id INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, contact_id)
);
CREATE TABLE IF NOT EXISTS outbox_mutations (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_ts INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
-- Small app flags kept with the mail (so a backup carries them), e.g. that the demo was removed.
CREATE TABLE IF NOT EXISTS app_flags (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- v8: changes made here that still have to reach the server (read/star flags, deleting).
-- Addressed by server folder + UIDVALIDITY + UID, so a change survives the local copy's removal.
CREATE TABLE IF NOT EXISTS server_changes (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder TEXT NOT NULL,
    uidvalidity INTEGER NOT NULL,
    uid INTEGER NOT NULL,
    gm_msgid INTEGER NOT NULL,
    action TEXT NOT NULL,
    arg TEXT NOT NULL DEFAULT '',
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT NOT NULL DEFAULT '',
    created_ts INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE INDEX IF NOT EXISTS idx_server_changes_folder ON server_changes(account_id, folder);
-- v8: messages deleted here; a sync does not download them again.
CREATE TABLE IF NOT EXISTS deleted_messages (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    gm_msgid INTEGER NOT NULL,
    deleted_ts INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    PRIMARY KEY (account_id, gm_msgid)
);
-- v8: POP3 has no flags or folders; every UIDL ever downloaded is remembered so mail left on
-- the server is not downloaded twice.
CREATE TABLE IF NOT EXISTS pop3_uidls (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    uidl TEXT NOT NULL,
    gm_msgid INTEGER NOT NULL,
    PRIMARY KEY (account_id, uidl)
);
-- v9: OpenPGP keys and S/MIME certificates (private parts only passphrase-protected).
CREATE TABLE IF NOT EXISTS crypto_keys (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('pgp','smime')),
    fingerprint TEXT NOT NULL,
    emails TEXT NOT NULL DEFAULT '',
    label TEXT NOT NULL DEFAULT '',
    algorithm TEXT NOT NULL DEFAULT '',
    created_ts INTEGER NOT NULL DEFAULT 0,
    expires_ts INTEGER,
    can_sign INTEGER NOT NULL DEFAULT 0,
    can_encrypt INTEGER NOT NULL DEFAULT 0,
    revoked INTEGER NOT NULL DEFAULT 0,
    public_data BLOB NOT NULL,
    secret_data BLOB,
    source TEXT NOT NULL DEFAULT 'import',
    added_ts INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    UNIQUE (kind, fingerprint)
);
-- v9: raw form of signed/encrypted messages, needed to check or decrypt them later.
CREATE TABLE IF NOT EXISTS message_security (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    raw BLOB NOT NULL
);
-- Text is folded in Rust (`fold`) before insert: unicode61 strips accents but does not map ł to l.
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    subject, sender, body,
    tokenize='unicode61 remove_diacritics 2'
);
"#;

pub(crate) const SCHEMA_VERSION: i64 = 22;

pub struct Store {
    pub(crate) conn: Connection,
    /// The file is encrypted with the registered key (see [`crate::dbcrypt`]).
    encrypted: bool,
    /// Keeps the file counted as open, so it is not rewritten under this connection.
    _file: Option<crate::dbcrypt::OpenGuard>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThreadSummary {
    pub gm_thrid: i64,
    pub subject: String,
    pub snippet: String,
    pub last_date_ts: i64,
    pub message_count: i64,
    pub unread: bool,
    pub starred: bool,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MessageRow {
    pub id: i64,
    #[serde(default)]
    pub account_id: i64,
    pub gm_thrid: i64,
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub date_ts: i64,
    pub snippet: String,
    pub has_attachments: bool,
    pub seen: bool,
    pub starred: bool,
    pub color: Option<String>,
    pub parked: bool,
    /// In the local Trash ("Delete locally"); it can be restored from there.
    #[serde(default)]
    pub trashed: bool,
    /// 1 high, 0 normal, -1 low.
    #[serde(default)]
    pub priority: i64,
    /// Approximate size in bytes (text and HTML bodies).
    pub size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountInfo {
    pub id: i64,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LabelInfo {
    pub label: String,
    pub total: i64,
    pub unread: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredMessage {
    pub id: i64,
    #[serde(default)]
    pub account_id: i64,
    pub gm_thrid: i64,
    pub rfc_message_id: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from_name: String,
    pub from_email: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub date_ts: i64,
    pub body_text: String,
    /// The text/html part, if the message has one (shown by the HTML reader).
    #[serde(default)]
    pub body_html: Option<String>,
    pub has_attachments: bool,
    pub seen: bool,
    pub starred: bool,
    /// `Name <address>` of everyone in Reply-To; empty: reply to From.
    #[serde(default)]
    pub reply_to: Vec<String>,
    #[serde(default)]
    pub priority: i64,
    /// Who asked for a read receipt; empty once it was sent or declined.
    #[serde(default)]
    pub receipt_to: String,
}

#[derive(Debug, Serialize)]
pub struct AttachmentInfo {
    pub id: i64,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub available: bool,
    /// Content-ID (without `<>`), for `cid:` images of the HTML body.
    pub content_id: Option<String>,
    /// Opening it could run code; the UI asks before opening.
    pub risky: bool,
}

#[derive(Debug, Serialize)]
pub struct AttachmentList {
    pub state: String,
    pub items: Vec<AttachmentInfo>,
}

pub struct AttachmentSource {
    pub folder: String,
    pub uidvalidity: u32,
    pub uid: u32,
    pub gm_msgid: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WaitingDelivery {
    pub id: i64,
    pub subject: String,
    /// Everyone who gets it, Bcc included.
    pub to: Vec<String>,
    pub status: String,
    pub error: String,
    /// Goes out by itself at this time.
    pub send_at: Option<i64>,
    /// Its draft is kept, so it can be opened and changed.
    pub editable: bool,
}

pub struct OutboxRecord {
    pub id: i64,
    pub kind: String,
    pub payload_json: String,
    pub status: String,
    pub error: String,
}

/// Replaces stored `winmail.dat` attachments with the files in them.
fn unpack_stored_tnef(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.message_id, a.filename, a.content_type, a.content, trim(m.body_text) = ''
         FROM message_attachments a JOIN messages m ON m.id = a.message_id
         WHERE a.content IS NOT NULL
           AND (lower(filename) = 'winmail.dat' OR lower(content_type) LIKE 'application/%ms-tnef')",
    )?;
    let stored = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                crate::parse::ParsedAttachment {
                    filename: r.get(2)?,
                    content_type: r.get(3)?,
                    content_id: None,
                    size: 0,
                    content: r.get(4)?,
                },
                r.get::<_, bool>(5)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for (id, message_id, packed, no_text) in stored {
        let mut files = vec![packed.clone()];
        let inside = crate::parse::unpack_tnef(&mut files);
        // Without files in it there is nothing to replace it with.
        let Some(inside) = inside.filter(|_| !files.is_empty()) else {
            continue;
        };
        if no_text && (inside.rtf || !inside.text.trim().is_empty()) {
            files.push(packed);
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM message_attachments WHERE id = ?1", [id])?;
        for file in &files {
            insert_attachment(&tx, message_id, file)?;
        }
        tx.commit()?;
    }
    Ok(())
}

fn insert_attachment(
    conn: &Connection,
    message_id: i64,
    attachment: &crate::parse::ParsedAttachment,
) -> Result<()> {
    conn.execute(
        "INSERT INTO message_attachments(message_id, filename, content_type, size, content, content_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![message_id, attachment.filename, attachment.content_type, attachment.size as i64, attachment.content, attachment.content_id],
    )?;
    Ok(())
}

fn save_parsed_attachments(
    tx: &rusqlite::Transaction<'_>,
    id: i64,
    msg: &ParsedMessage,
) -> Result<()> {
    tx.execute(
        "UPDATE messages SET attachments_state = ?2, has_attachments = ?3 WHERE id = ?1",
        params![id, msg.attachments_state, msg.has_attachments],
    )?;
    for attachment in &msg.attachments {
        insert_attachment(tx, id, attachment)?;
    }
    Ok(())
}

/// Gmail attributes fetched next to the raw message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GmailMeta {
    pub uid: u32,
    pub gm_msgid: u64,
    pub gm_thrid: u64,
    pub labels: Vec<String>,
    pub seen: bool,
    pub starred: bool,
}

/// Outcome of `Store::upsert_message`.
#[derive(Debug, PartialEq, Eq)]
pub enum Upserted {
    Inserted(i64),
    Updated(i64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListSort {
    #[default]
    Date,
    From,
    Subject,
}

/// Tab under the message list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListOnly {
    #[default]
    All,
    Unread,
    Flagged,
    Parked,
}

/// Order and tab of the message list; the default is newest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub struct ListView {
    pub sort: ListSort,
    pub desc: bool,
    pub only: ListOnly,
    /// Messages of one thread together, oldest first; threads in the order of the list.
    #[serde(default)]
    pub threads: bool,
}

impl Default for ListView {
    fn default() -> Self {
        Self {
            sort: ListSort::Date,
            desc: true,
            only: ListOnly::All,
            threads: false,
        }
    }
}

/// Deletes one local message with its search index and remembers it as deleted.
fn delete_local(conn: &Connection, account_id: i64, message_id: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO deleted_messages(account_id, gm_msgid)
         SELECT account_id, gm_msgid FROM messages WHERE account_id = ?1 AND id = ?2",
        params![account_id, message_id],
    )?;
    let deleted = conn.execute(
        "DELETE FROM messages WHERE account_id = ?1 AND id = ?2",
        params![account_id, message_id],
    )?;
    if deleted != 1 {
        return Err(crate::Error::Invalid("nie znaleziono wiadomości".into()));
    }
    conn.execute("DELETE FROM messages_fts WHERE rowid = ?1", [message_id])?;
    Ok(())
}

impl Store {
    /// Opens (or creates) the database; an encrypted file is unlocked with the key registered
    /// by [`crate::dbcrypt::set_key`].
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_inner(path.as_ref(), false)
    }

    /// Reopen done by [`crate::dbcrypt::convert`] while other opens are held off.
    pub(crate) fn open_for_convert(path: &Path) -> Result<Self> {
        Self::open_inner(path, true)
    }

    fn open_inner(path: &Path, during_convert: bool) -> Result<Self> {
        let (conn, encrypted, guard) = crate::dbcrypt::open_connection(path, during_convert)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // A second connection (background sync) may hold the write lock briefly.
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let mut store = Self::init(conn, encrypted)?;
        store._file = Some(guard);
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, false)
    }

    /// Whether the database file is encrypted on disk.
    pub fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    pub(crate) fn init(conn: Connection, encrypted: bool) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        // v2: colour groups. Databases created by v1 lack the column.
        let has_color = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'color'")?
            .exists([])?;
        if !has_color {
            conn.execute_batch("ALTER TABLE messages ADD COLUMN color TEXT")?;
        }
        // v4: parked messages ("P" in The Bat!).
        let has_parked = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'parked'")?
            .exists([])?;
        if !has_parked {
            conn.execute_batch(
                "ALTER TABLE messages ADD COLUMN parked INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        let has_outbox_status = conn
            .prepare("SELECT 1 FROM pragma_table_info('outbox_mutations') WHERE name = 'status'")?
            .exists([])?;
        if !has_outbox_status {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE outbox_mutations ADD COLUMN status TEXT NOT NULL DEFAULT 'legacy';
                 ALTER TABLE outbox_mutations ADD COLUMN last_error TEXT NOT NULL DEFAULT '';
                 COMMIT;",
            )?;
        }
        let has_attachment_state = conn
            .prepare(
                "SELECT 1 FROM pragma_table_info('messages') WHERE name = 'attachments_state'",
            )?
            .exists([])?;
        if !has_attachment_state {
            conn.execute_batch(
                "ALTER TABLE messages ADD COLUMN attachments_state TEXT NOT NULL DEFAULT 'unknown'",
            )?;
        }
        // v7: last read state seen on the server. A server change is copied to `seen`; when only
        // the local state differs (read here, or marked read on Gmail by StormBox) it is kept.
        let has_remote_seen = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'remote_seen'")?
            .exists([])?;
        if !has_remote_seen {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE messages ADD COLUMN remote_seen INTEGER;
                 UPDATE messages SET remote_seen = seen;
                 COMMIT;",
            )?;
        }
        // v10: extended contact fields (JSON of `ContactDetails`) and a photo (`data:` URL).
        let has_details = conn
            .prepare("SELECT 1 FROM pragma_table_info('contacts') WHERE name = 'details_json'")?
            .exists([])?;
        if !has_details {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE contacts ADD COLUMN details_json TEXT NOT NULL DEFAULT '{}';
                 ALTER TABLE contacts ADD COLUMN photo TEXT NOT NULL DEFAULT '';
                 COMMIT;",
            )?;
        }
        // v11: Content-ID of attachments, for `cid:` images in HTML messages.
        let has_content_id = conn
            .prepare(
                "SELECT 1 FROM pragma_table_info('message_attachments') WHERE name = 'content_id'",
            )?
            .exists([])?;
        if !has_content_id {
            conn.execute_batch("ALTER TABLE message_attachments ADD COLUMN content_id TEXT")?;
        }
        // v12: local Trash. "Delete locally" only sets this; the message leaves every other
        // view and is removed for good from Trash.
        let has_trashed = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'trashed'")?
            .exists([])?;
        if !has_trashed {
            conn.execute_batch(
                "ALTER TABLE messages ADD COLUMN trashed INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        // v13: labels kept only here, and queued label changes and moves. The old queue table
        // allowed only the old actions (CHECK), so it is rebuilt with its contents.
        let has_local = conn
            .prepare("SELECT 1 FROM pragma_table_info('message_labels') WHERE name = 'local'")?
            .exists([])?;
        if !has_local {
            conn.execute_batch(
                "ALTER TABLE message_labels ADD COLUMN local INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        let has_arg = conn
            .prepare("SELECT 1 FROM pragma_table_info('server_changes') WHERE name = 'arg'")?
            .exists([])?;
        if !has_arg {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE server_changes RENAME TO server_changes_v12;
                 DROP INDEX IF EXISTS idx_server_changes_folder;
                 CREATE TABLE server_changes (
                     id INTEGER PRIMARY KEY,
                     account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                     folder TEXT NOT NULL,
                     uidvalidity INTEGER NOT NULL,
                     uid INTEGER NOT NULL,
                     gm_msgid INTEGER NOT NULL,
                     action TEXT NOT NULL,
                     arg TEXT NOT NULL DEFAULT '',
                     attempts INTEGER NOT NULL DEFAULT 0,
                     last_error TEXT NOT NULL DEFAULT '',
                     created_ts INTEGER NOT NULL DEFAULT (strftime('%s','now'))
                 );
                 INSERT INTO server_changes(id, account_id, folder, uidvalidity, uid, gm_msgid,
                     action, attempts, last_error, created_ts)
                   SELECT id, account_id, folder, uidvalidity, uid, gm_msgid,
                     action, attempts, last_error, created_ts FROM server_changes_v12;
                 DROP TABLE server_changes_v12;
                 CREATE INDEX idx_server_changes_folder ON server_changes(account_id, folder);
                 COMMIT;",
            )?;
        }
        // v15: Reply-To, priority and read receipts. Mail stored earlier keeps the defaults.
        let has_reply_to = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'reply_to_json'")?
            .exists([])?;
        if !has_reply_to {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE messages ADD COLUMN reply_to_json TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE messages ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE messages ADD COLUMN receipt_to TEXT NOT NULL DEFAULT '';
                 COMMIT;",
            )?;
        }
        crate::sorting::init_schema(&conn)?;
        conn.execute_batch(crate::drafts::SCHEMA)?;
        // v16: messages sent later, reminders.
        let has_send_at = conn
            .prepare("SELECT 1 FROM pragma_table_info('outbox_mutations') WHERE name = 'send_at'")?
            .exists([])?;
        if !has_send_at {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE outbox_mutations ADD COLUMN send_at INTEGER;
                 ALTER TABLE drafts ADD COLUMN outbox_id INTEGER;
                 COMMIT;",
            )?;
        }
        conn.execute_batch(crate::schedule::SCHEMA)?;
        crate::books::init_schema(&conn)?;
        // v19: SmartBat notes.
        conn.execute_batch(crate::notes::SCHEMA)?;
        // v17: headers for filters. Mail stored earlier has none.
        let has_headers = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'headers'")?
            .exists([])?;
        if !has_headers {
            conn.execute_batch("ALTER TABLE messages ADD COLUMN headers TEXT NOT NULL DEFAULT ''")?;
        }
        // v21: which messages belong to a folder's first download (see `first_download_end`).
        // A folder added next to the first one means that download was finished; otherwise it may
        // have been cut short, and the next sync decides (NULL).
        let has_backlog = conn
            .prepare("SELECT 1 FROM pragma_table_info('folders') WHERE name = 'backlog_uid'")?
            .exists([])?;
        if !has_backlog {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE folders ADD COLUMN backlog_uid INTEGER;
                 UPDATE folders SET backlog_uid = 0 WHERE last_uid > 0 AND account_id IN
                     (SELECT account_id FROM folders GROUP BY account_id HAVING count(*) > 1);
                 COMMIT;",
            )?;
        }
        // v22: older mail still to be downloaded (see `gap`).
        let has_gap = conn
            .prepare("SELECT 1 FROM pragma_table_info('folders') WHERE name = 'gap_high'")?
            .exists([])?;
        if !has_gap {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE folders ADD COLUMN gap_low INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE folders ADD COLUMN gap_high INTEGER NOT NULL DEFAULT 0;
                 COMMIT;",
            )?;
        }
        // v18: files packed in winmail.dat by mail stored earlier.
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 18 {
            unpack_stored_tnef(&conn)?;
        }
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self {
            conn,
            encrypted,
            _file: None,
        })
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, email, display_name FROM accounts ORDER BY id")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(AccountInfo {
                    id: r.get(0)?,
                    email: r.get(1)?,
                    display_name: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn ensure_account(&self, email: &str, display_name: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO accounts(email, display_name) VALUES (?1, ?2)
             ON CONFLICT(email) DO UPDATE SET display_name = excluded.display_name",
            params![email, display_name],
        )?;
        Ok(self
            .conn
            .query_row("SELECT id FROM accounts WHERE email = ?1", [email], |r| {
                r.get(0)
            })?)
    }

    pub fn ensure_folder(&self, account_id: i64, name: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT OR IGNORE INTO folders(account_id, name) VALUES (?1, ?2)",
            params![account_id, name],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM folders WHERE account_id = ?1 AND name = ?2",
            params![account_id, name],
            |r| r.get(0),
        )?)
    }

    /// `(uidvalidity, last_uid)` of a folder.
    pub fn folder_state(&self, folder_id: i64) -> Result<(u32, u32)> {
        Ok(self.conn.query_row(
            "SELECT uidvalidity, last_uid FROM folders WHERE id = ?1",
            [folder_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    pub fn set_folder_state(&self, folder_id: i64, uidvalidity: u32, last_uid: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET uidvalidity = ?2, last_uid = ?3 WHERE id = ?1",
            params![folder_id, uidvalidity, last_uid],
        )?;
        Ok(())
    }

    /// UIDNEXT when the folder's first download began: messages below it were in the mailbox
    /// before StormBox, also when that download takes several attempts. `None`: not known yet.
    pub fn first_download_end(&self, folder_id: i64) -> Result<Option<u32>> {
        Ok(self.conn.query_row(
            "SELECT backlog_uid FROM folders WHERE id = ?1",
            [folder_id],
            |r| r.get(0),
        )?)
    }

    pub fn set_first_download_end(&self, folder_id: i64, uid_next: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET backlog_uid = ?2 WHERE id = ?1",
            params![folder_id, uid_next],
        )?;
        Ok(())
    }

    /// Older messages a first download has not brought yet: `low < uid <= high`. It goes from the
    /// newest down, so `high` falls to `low`. `None`: nothing is missing.
    pub fn gap(&self, folder_id: i64) -> Result<Option<(u32, u32)>> {
        let (low, high): (u32, u32) = self.conn.query_row(
            "SELECT gap_low, gap_high FROM folders WHERE id = ?1",
            [folder_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((high > low).then_some((low, high)))
    }

    pub fn set_gap(&self, folder_id: i64, low: u32, high: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET gap_low = ?2, gap_high = ?3 WHERE id = ?1",
            params![folder_id, low, high],
        )?;
        Ok(())
    }

    pub fn folder_message_count(&self, folder_id: i64) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT count(*) FROM messages WHERE folder_id = ?1",
            [folder_id],
            |r| r.get(0),
        )?)
    }

    /// UIDVALIDITY changed: every cached UID is meaningless, so drop the folder's messages.
    /// In plain IMAP the ids of messages deleted here are made of UIDs too: kept, they would hide
    /// new messages that got the same UIDs.
    pub fn reset_folder(&mut self, folder_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE folder_id = ?1)",
            [folder_id],
        )?;
        tx.execute("DELETE FROM messages WHERE folder_id = ?1", [folder_id])?;
        let (account_id, name): (i64, String) = tx.query_row(
            "SELECT account_id, name FROM folders WHERE id = ?1",
            [folder_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        tx.execute(
            "DELETE FROM deleted_messages WHERE account_id = ?1 AND gm_msgid BETWEEN ?2 AND ?3",
            params![
                account_id,
                crate::imap::synthetic_msgid(&name, 0) as i64,
                crate::imap::synthetic_msgid(&name, u32::MAX) as i64
            ],
        )?;
        tx.execute(
            "UPDATE folders SET last_uid = 0, gap_low = 0, gap_high = 0 WHERE id = ?1",
            [folder_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// "Delete locally": moves the message to the local Trash. Nothing changes on the server;
    /// the message can be restored with [`Store::restore_from_trash`].
    pub fn trash_local_message(&self, account_id: i64, message_id: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE messages SET trashed = 1 WHERE account_id = ?1 AND id = ?2",
            params![account_id, message_id],
        )?;
        if n != 1 {
            return Err(crate::Error::Invalid("nie znaleziono wiadomości".into()));
        }
        Ok(())
    }

    /// Takes a message out of the local Trash, back to its folders.
    pub fn restore_from_trash(&self, account_id: i64, message_id: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE messages SET trashed = 0 WHERE account_id = ?1 AND id = ?2",
            params![account_id, message_id],
        )?;
        if n != 1 {
            return Err(crate::Error::Invalid("nie znaleziono wiadomości".into()));
        }
        Ok(())
    }

    /// Deletes for good the local copies of everything shown in Trash: messages deleted here and
    /// those in the server's Trash. The server is not changed. Returns how many.
    pub fn empty_trash(&mut self, account_id: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let ids = {
            let mut stmt = tx.prepare(
                "SELECT id FROM messages m WHERE account_id = ?1 AND (trashed = 1 OR EXISTS
                 (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = 'TRASH'))",
            )?;
            let v = stmt
                .query_map([account_id], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            v
        };
        for id in &ids {
            delete_local(&tx, account_id, *id)?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    /// Removes only the local copy, including its search index and dependent records. The
    /// message is remembered as deleted, so a later sync does not download it again.
    pub fn delete_local_message(&mut self, account_id: i64, message_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        delete_local(&tx, account_id, message_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Inserts a message, or refreshes only its mutable state (labels, flags, UID) when
    /// the same `X-GM-MSGID` is already cached.
    pub fn upsert_message(
        &mut self,
        account_id: i64,
        folder_id: i64,
        meta: &GmailMeta,
        msg: &ParsedMessage,
    ) -> Result<Upserted> {
        let tx = self.conn.transaction()?;
        let existing: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, attachments_state FROM messages WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, meta.gm_msgid as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, inserted, save_attachments) = match existing {
            Some((id, attachment_state)) => {
                tx.execute(
                    "UPDATE messages SET uid = ?2, folder_id = ?3, starred = ?5,
                        seen = CASE WHEN remote_seen IS ?4 THEN seen ELSE ?4 END, remote_seen = ?4
                     WHERE id = ?1",
                    params![id, meta.uid, folder_id, meta.seen, meta.starred],
                )?;
                (id, false, attachment_state == "unknown")
            }
            None => {
                tx.execute(
                    "INSERT INTO messages(account_id, folder_id, uid, gm_msgid, gm_thrid, rfc_message_id,
                        in_reply_to, references_json, subject, from_name, from_email, date_ts, snippet,
                        body_text, body_html, has_attachments, seen, starred, remote_seen, headers)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?17,?19)",
                    params![
                        account_id,
                        folder_id,
                        meta.uid,
                        meta.gm_msgid as i64,
                        meta.gm_thrid as i64,
                        msg.message_id,
                        msg.in_reply_to,
                        serde_json::to_string(&msg.references).unwrap_or_else(|_| "[]".into()),
                        msg.subject,
                        msg.from_name,
                        msg.from_email,
                        msg.date_ts,
                        msg.snippet(),
                        msg.body_text,
                        msg.body_html,
                        msg.has_attachments,
                        meta.seen,
                        meta.starred,
                        msg.headers,
                    ],
                )?;
                let id = tx.last_insert_rowid();
                if msg.automated {
                    tx.execute("UPDATE messages SET automated = 1 WHERE id = ?1", [id])?;
                }
                if !msg.reply_to.is_empty() || msg.priority != 0 || !msg.receipt_to.is_empty() {
                    let reply_to: Vec<String> = msg
                        .reply_to
                        .iter()
                        .map(|a| crate::sorting::mailbox(&a.name, &a.email))
                        .collect();
                    tx.execute(
                        "UPDATE messages SET reply_to_json = ?2, priority = ?3, receipt_to = ?4 WHERE id = ?1",
                        params![
                            id,
                            serde_json::to_string(&reply_to).unwrap_or_else(|_| "[]".into()),
                            msg.priority,
                            msg.receipt_to
                        ],
                    )?;
                }
                tx.execute(
                    "INSERT INTO messages_fts(rowid, subject, sender, body) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        id,
                        fold(&msg.subject),
                        fold(&format!("{} {}", msg.from_name, msg.from_email)),
                        fold(&msg.body_text)
                    ],
                )?;
                for (kind, list) in [("to", &msg.to), ("cc", &msg.cc)] {
                    for a in list {
                        tx.execute(
                            "INSERT INTO message_recipients(message_id, kind, name, email, domain)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![id, kind, a.name, a.email, a.domain()],
                        )?;
                    }
                }
                (id, true, true)
            }
        };
        if save_attachments {
            save_parsed_attachments(&tx, id, msg)?;
        }
        if let Some((kind, raw)) = &msg.security {
            tx.execute(
                "INSERT OR IGNORE INTO message_security(message_id, kind, raw) VALUES (?1, ?2, ?3)",
                params![id, kind, raw],
            )?;
        }
        tx.execute(
            "DELETE FROM message_labels WHERE message_id = ?1 AND local = 0",
            [id],
        )?;
        for label in &meta.labels {
            tx.execute(
                "INSERT INTO message_labels(message_id, label) VALUES (?1, ?2)
                 ON CONFLICT(message_id, label) DO UPDATE SET local = 0",
                params![id, label],
            )?;
        }
        tx.commit()?;
        Ok(if inserted {
            Upserted::Inserted(id)
        } else {
            Upserted::Updated(id)
        })
    }

    /// Threads carrying `label`, newest first. `query` is a plain user string matched via FTS5.
    pub fn list_threads(
        &self,
        account_id: i64,
        label: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ThreadSummary>> {
        let fts = query.and_then(fts_query);
        let mut stmt = self.conn.prepare(
            "SELECT m.gm_thrid,
                    (SELECT subject FROM messages f WHERE f.account_id = m.account_id AND f.gm_thrid = m.gm_thrid ORDER BY f.date_ts ASC LIMIT 1),
                    (SELECT snippet FROM messages l WHERE l.account_id = m.account_id AND l.gm_thrid = m.gm_thrid ORDER BY l.date_ts DESC LIMIT 1),
                    MAX(m.date_ts), COUNT(*), MIN(m.seen) = 0, MAX(m.starred)
             FROM messages m
             WHERE m.account_id = ?1
               AND (?2 = 'STARRED' OR EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = ?2))
               AND (?2 <> 'STARRED' OR m.starred = 1)
               AND (?3 IS NULL OR m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?3))
             GROUP BY m.gm_thrid
             ORDER BY MAX(m.date_ts) DESC
             LIMIT ?4",
        )?;
        let rows = stmt
            .query_map(params![account_id, label, fts, limit], |r| {
                Ok(ThreadSummary {
                    gm_thrid: r.get(0)?,
                    subject: r.get(1)?,
                    snippet: r.get(2)?,
                    last_date_ts: r.get(3)?,
                    message_count: r.get(4)?,
                    unread: r.get(5)?,
                    starred: r.get(6)?,
                    labels: Vec::new(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut t in rows {
            t.labels = self.thread_labels(account_id, t.gm_thrid)?;
            out.push(t);
        }
        Ok(out)
    }

    fn thread_labels(&self, account_id: i64, gm_thrid: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT ml.label FROM message_labels ml JOIN messages m ON m.id = ml.message_id
             WHERE m.account_id = ?1 AND m.gm_thrid = ?2 ORDER BY ml.label",
        )?;
        let v = stmt
            .query_map(params![account_id, gm_thrid], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(v)
    }

    pub fn thread_messages(&self, account_id: i64, gm_thrid: i64) -> Result<Vec<StoredMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, gm_thrid, rfc_message_id, references_json, subject, from_name, from_email,
                    date_ts, body_text, has_attachments, seen, starred, reply_to_json, priority,
                    receipt_to
             FROM messages WHERE account_id = ?1 AND gm_thrid = ?2 ORDER BY date_ts ASC, id ASC",
        )?;
        let rows = stmt
            .query_map(params![account_id, gm_thrid], |r| {
                let refs: String = r.get(3)?;
                Ok(StoredMessage {
                    id: r.get(0)?,
                    account_id,
                    gm_thrid: r.get(1)?,
                    rfc_message_id: r.get(2)?,
                    references: serde_json::from_str(&refs).unwrap_or_default(),
                    subject: r.get(4)?,
                    from_name: r.get(5)?,
                    from_email: r.get(6)?,
                    to: Vec::new(),
                    cc: Vec::new(),
                    date_ts: r.get(7)?,
                    body_text: r.get(8)?,
                    body_html: None,
                    has_attachments: r.get(9)?,
                    seen: r.get(10)?,
                    starred: r.get(11)?,
                    reply_to: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
                    priority: r.get(13)?,
                    receipt_to: r.get(14)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut m in rows {
            let mut stmt = self.conn.prepare(
                "SELECT kind, email FROM message_recipients WHERE message_id = ?1 ORDER BY rowid",
            )?;
            let rcpts = stmt
                .query_map([m.id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            for (kind, email) in rcpts {
                if kind == "cc" {
                    m.cc.push(email)
                } else {
                    m.to.push(email)
                }
            }
            out.push(m);
        }
        Ok(out)
    }

    /// Unread thread counts per label, for the sidebar.
    pub fn unread_counts(&self, account_id: i64) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT ml.label, COUNT(DISTINCT m.gm_thrid) FROM message_labels ml
             JOIN messages m ON m.id = ml.message_id
             WHERE m.account_id = ?1 AND m.seen = 0 AND m.trashed = 0 GROUP BY ml.label ORDER BY ml.label",
        )?;
        let v = stmt
            .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(v)
    }

    /// Messages carrying `label` (or starred ones for `STARRED`), newest first, one row per message.
    /// `query` is plain user text matched via FTS5.
    pub fn list_messages(
        &self,
        account_id: i64,
        label: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<MessageRow>> {
        self.list_messages_view(account_id, label, query, ListView::default(), limit)
    }

    /// Like `list_messages`, in the order and under the tab chosen in the list. Both apply
    /// before `limit`, so a long folder can be read part by part.
    pub fn list_messages_view(
        &self,
        account_id: i64,
        label: &str,
        query: Option<&str>,
        view: ListView,
        limit: u32,
    ) -> Result<Vec<MessageRow>> {
        let fts = query.and_then(fts_query);
        let condition = "WHERE m.account_id = ?1
               AND (CASE WHEN ?2 = 'TRASH' THEN m.trashed = 1
                         OR EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = 'TRASH')
                    ELSE m.trashed = 0 END)
               AND (CASE ?2 WHEN 'TRASH' THEN 1 WHEN 'STARRED' THEN m.starred = 1
                    WHEN 'ALL' THEN NOT EXISTS (SELECT 1 FROM message_labels ml
                         WHERE ml.message_id = m.id AND ml.label IN ('SPAM', 'TRASH'))
                    WHEN 'UNREAD' THEN m.seen = 0 AND NOT EXISTS (SELECT 1
                         FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = 'SPAM')
                    WHEN 'PARKED' THEN m.parked = 1
                    WHEN 'ATTACHMENTS' THEN m.has_attachments = 1
                    ELSE EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = ?2) END)
               AND (?3 IS NULL OR m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?3))";
        self.select_rows(condition, params![account_id, label, fts], view, limit)
    }

    /// Rows of the messages `m` that meet `condition` (a WHERE clause with `params`), under the
    /// tab and in the order of `view`.
    pub(crate) fn select_rows(
        &self,
        condition: &str,
        params: &[&dyn rusqlite::ToSql],
        view: ListView,
        limit: u32,
    ) -> Result<Vec<MessageRow>> {
        use crate::finder::SIZE;
        let key = match view.sort {
            ListSort::Date => "m.date_ts",
            ListSort::From => "COALESCE(NULLIF(m.from_name, ''), m.from_email)",
            ListSort::Subject => "m.subject",
        };
        let dir = if view.desc { "DESC" } else { "ASC" };
        // A message without a thread (0) is a thread of its own.
        const THREAD: &str = "CASE m.gm_thrid WHEN 0 THEN -m.id ELSE m.gm_thrid END";
        let key = match (view.threads, view.sort) {
            (false, _) => key.to_string(),
            // A thread stands where its newest message would, or by who started it and its subject.
            (true, ListSort::Date) => format!("MAX({key}) OVER (PARTITION BY {THREAD})"),
            (true, _) => {
                format!("FIRST_VALUE({key}) OVER (PARTITION BY {THREAD} ORDER BY m.date_ts, m.id)")
            }
        };
        let order = if view.threads {
            format!("sort_key COLLATE NOCASE {dir}, thread, sent, message_id")
        } else {
            format!("sort_key COLLATE NOCASE {dir}, message_id DESC")
        };
        let only = match view.only {
            ListOnly::All => "1",
            ListOnly::Unread => "m.seen = 0",
            ListOnly::Flagged => "m.starred = 1",
            ListOnly::Parked => "m.parked = 1",
        };
        // The rows are chosen first: only those shown need their size, which reads the whole text.
        let mut stmt = self.conn.prepare(&format!(
            "WITH shown AS (
             SELECT m.id AS message_id, {THREAD} AS thread, m.date_ts AS sent, {key} AS sort_key
             FROM messages m
             {condition} AND {only}
             ORDER BY {order} LIMIT {limit})
             SELECT m.id, m.gm_thrid, m.from_name, m.from_email, m.subject, m.date_ts, m.snippet,
                    m.has_attachments, m.seen, m.starred, m.color, m.parked,
                    {SIZE},
                    m.trashed, m.priority, m.account_id
             FROM shown JOIN messages m ON m.id = message_id ORDER BY {order}",
        ))?;
        let rows = stmt
            .query_map(params, |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    gm_thrid: r.get(1)?,
                    from_name: r.get(2)?,
                    from_email: r.get(3)?,
                    subject: r.get(4)?,
                    date_ts: r.get(5)?,
                    snippet: r.get(6)?,
                    has_attachments: r.get(7)?,
                    seen: r.get(8)?,
                    starred: r.get(9)?,
                    color: r.get(10)?,
                    parked: r.get(11)?,
                    size: r.get(12)?,
                    trashed: r.get(13)?,
                    priority: r.get(14)?,
                    account_id: r.get(15)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every label with message and unread counts, plus the virtual folders
    /// `STARRED`, `UNREAD`, `PARKED` and `ATTACHMENTS`. Messages in the local Trash count only
    /// in `TRASH` (together with the server's Trash).
    pub fn list_labels(&self, account_id: i64) -> Result<Vec<LabelInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT ml.label, COUNT(*), SUM(m.seen = 0) FROM message_labels ml
             JOIN messages m ON m.id = ml.message_id
             WHERE m.account_id = ?1 AND m.trashed = 0 AND ml.label <> 'TRASH'
             GROUP BY ml.label ORDER BY ml.label",
        )?;
        let mut out = stmt
            .query_map([account_id], |r| {
                Ok(LabelInfo {
                    label: r.get(0)?,
                    total: r.get(1)?,
                    unread: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // Folders that exist but hold no messages.
        let mut empty = self.conn.prepare(
            "SELECT label FROM known_folders WHERE account_id = ?1 AND label NOT IN
                ('TRASH', 'ALL', 'STARRED', 'UNREAD', 'PARKED', 'ATTACHMENTS') ORDER BY label",
        )?;
        for label in empty.query_map([account_id], |r| r.get::<_, String>(0))? {
            let label = label?;
            if !out.iter().any(|l| l.label == label) {
                out.push(LabelInfo {
                    label,
                    total: 0,
                    unread: 0,
                });
            }
        }
        // Virtual folders: computed from message state, not stored as labels.
        for (label, cond) in [
            (
                "ALL",
                "NOT EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = messages.id AND ml.label IN ('SPAM', 'TRASH'))",
            ),
            ("STARRED", "starred = 1"),
            ("UNREAD", "seen = 0 AND NOT EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = messages.id AND ml.label = 'SPAM')"),
            ("PARKED", "parked = 1"),
            ("ATTACHMENTS", "has_attachments = 1"),
            (
                "TRASH",
                "(trashed = 1 OR EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = messages.id AND ml.label = 'TRASH'))",
            ),
        ] {
            let cond = if label == "TRASH" {
                cond.to_string()
            } else {
                format!("trashed = 0 AND {cond}")
            };
            let (total, unread): (i64, i64) = self.conn.query_row(
                &format!("SELECT COUNT(*), COALESCE(SUM(seen = 0), 0) FROM messages WHERE account_id = ?1 AND {cond}"),
                [account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            out.push(LabelInfo {
                label: label.into(),
                total,
                unread,
            });
        }
        Ok(out)
    }

    pub fn get_message(&self, account_id: i64, message_id: i64) -> Result<Option<StoredMessage>> {
        let thrid: Option<i64> = self
            .conn
            .query_row(
                "SELECT gm_thrid FROM messages WHERE account_id = ?1 AND id = ?2",
                params![account_id, message_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(thrid) = thrid else { return Ok(None) };
        let Some(mut m) = self
            .thread_messages(account_id, thrid)?
            .into_iter()
            .find(|m| m.id == message_id)
        else {
            return Ok(None);
        };
        let html: Option<String> = self.conn.query_row(
            "SELECT body_html FROM messages WHERE id = ?1",
            [message_id],
            |r| r.get(0),
        )?;
        // Messages stored before v11 kept plain text converted to HTML by mail-parser; that is
        // not an HTML message and is shown as text.
        m.body_html = html.filter(|h| {
            !h.trim().is_empty() && *h != mail_parser::decoders::html::text_to_html(&m.body_text)
        });
        Ok(Some(m))
    }

    pub fn attachments(&self, account_id: i64, message_id: i64) -> Result<Option<AttachmentList>> {
        let state: Option<String> = self
            .conn
            .query_row(
                "SELECT attachments_state FROM messages WHERE id = ?1 AND account_id = ?2",
                params![message_id, account_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(state) = state else { return Ok(None) };
        let mut stmt = self.conn.prepare(
            "SELECT id, filename, content_type, size, content IS NOT NULL, content_id
             FROM message_attachments WHERE message_id = ?1 ORDER BY id",
        )?;
        let items = stmt
            .query_map([message_id], |r| {
                Ok(AttachmentInfo {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    content_type: r.get(2)?,
                    size: r.get(3)?,
                    available: r.get(4)?,
                    content_id: r.get(5)?,
                    risky: false,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(|mut a| {
                a.risky = crate::attachments::is_risky(&a.filename, &a.content_type);
                a
            })
            .collect();
        Ok(Some(AttachmentList { state, items }))
    }

    pub fn attachment_content(
        &self,
        account_id: i64,
        attachment_id: i64,
    ) -> Result<Option<(String, Vec<u8>)>> {
        Ok(self.conn.query_row(
            "SELECT a.filename, a.content FROM message_attachments a JOIN messages m ON m.id = a.message_id
             WHERE a.id = ?1 AND m.account_id = ?2 AND a.content IS NOT NULL",
            params![attachment_id, account_id], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?)
    }

    /// Filename, MIME type and bytes of one attachment, for preview and opening.
    pub fn attachment_file(
        &self,
        account_id: i64,
        attachment_id: i64,
    ) -> Result<Option<(String, String, Vec<u8>)>> {
        Ok(self.conn.query_row(
            "SELECT a.filename, a.content_type, a.content FROM message_attachments a JOIN messages m ON m.id = a.message_id
             WHERE a.id = ?1 AND m.account_id = ?2 AND a.content IS NOT NULL",
            params![attachment_id, account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional()?)
    }

    /// All stored attachments of one message (filename, bytes), for "Save all".
    pub fn message_attachment_files(
        &self,
        account_id: i64,
        message_id: i64,
    ) -> Result<Vec<(String, Vec<u8>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.filename, a.content FROM message_attachments a JOIN messages m ON m.id = a.message_id
             WHERE a.message_id = ?1 AND m.account_id = ?2 AND a.content IS NOT NULL ORDER BY a.id",
        )?;
        let rows = stmt
            .query_map(params![message_id, account_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Drops the local copy of an attachment (The Bat!'s "Delete attachment"). The entry stays in
    /// the list as unavailable; the message on the server is not changed. Returns false when the
    /// attachment does not belong to the account.
    pub fn delete_attachment_content(&self, account_id: i64, attachment_id: i64) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE message_attachments SET content = NULL
             WHERE id = ?1 AND message_id IN (SELECT id FROM messages WHERE account_id = ?2)",
            params![attachment_id, account_id],
        )?;
        Ok(n > 0)
    }

    pub fn attachment_source(
        &self,
        account_id: i64,
        message_id: i64,
    ) -> Result<Option<AttachmentSource>> {
        Ok(self.conn.query_row(
            "SELECT f.name, f.uidvalidity, m.uid, m.gm_msgid FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.id = ?1 AND m.account_id = ?2 AND m.attachments_state = 'unknown' AND m.has_attachments = 1",
            params![message_id, account_id],
            |r| Ok(AttachmentSource { folder: r.get(0)?, uidvalidity: r.get(1)?, uid: r.get(2)?, gm_msgid: r.get::<_, i64>(3)? as u64 }),
        ).optional()?)
    }

    pub fn recover_attachments(
        &mut self,
        account_id: i64,
        message_id: i64,
        gm_msgid: u64,
        msg: &ParsedMessage,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let valid = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1 AND account_id = ?2 AND gm_msgid = ?3 AND attachments_state = 'unknown')",
            params![message_id, account_id, gm_msgid as i64], |r| r.get::<_, bool>(0),
        )?;
        if !valid {
            return Err(crate::Error::Invalid(
                "wiadomość uległa zmianie; wybierz ją ponownie".into(),
            ));
        }
        // Entries whose content was dropped to save space give way to the downloaded ones.
        tx.execute(
            "DELETE FROM message_attachments WHERE message_id = ?1",
            [message_id],
        )?;
        save_parsed_attachments(&tx, message_id, msg)?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_message_starred(&self, message_id: i64, starred: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET starred = ?2 WHERE id = ?1",
            params![message_id, starred],
        )?;
        Ok(())
    }

    pub fn set_message_parked(&self, message_id: i64, parked: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET parked = ?2 WHERE id = ?1",
            params![message_id, parked],
        )?;
        Ok(())
    }

    pub fn set_seen(&self, message_id: i64, seen: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET seen = ?2 WHERE id = ?1",
            params![message_id, seen],
        )?;
        Ok(())
    }

    /// Marks every message of a thread read or unread.
    pub fn set_thread_seen(&self, account_id: i64, gm_thrid: i64, seen: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET seen = ?3 WHERE account_id = ?1 AND gm_thrid = ?2",
            params![account_id, gm_thrid, seen],
        )?;
        Ok(())
    }

    pub fn set_thread_starred(&self, account_id: i64, gm_thrid: i64, starred: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET starred = ?3 WHERE account_id = ?1 AND gm_thrid = ?2",
            params![account_id, gm_thrid, starred],
        )?;
        Ok(())
    }

    /// Queues a local change to be pushed to the server (send, flag, move).
    pub fn queue_outbox(&self, account_id: i64, kind: &str, payload_json: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO outbox_mutations(account_id, kind, payload_json) VALUES (?1, ?2, ?3)",
            params![account_id, kind, payload_json],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Pending local changes, oldest first: `(id, kind, payload_json)`.
    pub fn outbox(&self) -> Result<Vec<(i64, String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, kind, payload_json FROM outbox_mutations ORDER BY id")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Old simulated entries are deliberately not eligible for delivery.
    pub fn queue_delivery(&self, account_id: i64, payload_json: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO outbox_mutations(account_id, kind, payload_json, status)
             VALUES (?1, 'smtp_send', ?2, 'pending')",
            params![account_id, payload_json],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delivery(&self, account_id: i64, id: i64) -> Result<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT payload_json, status FROM outbox_mutations
             WHERE id = ?1 AND account_id = ?2 AND kind = 'smtp_send'",
                params![id, account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Atomically claims a queued delivery so two callers cannot send it at once.
    pub fn claim_delivery(&self, account_id: i64, id: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE outbox_mutations SET status = 'sending', last_error = ''
             WHERE id = ?1 AND account_id = ?2 AND kind = 'smtp_send' AND status = 'pending'",
            params![id, account_id],
        )? == 1)
    }

    pub fn pending_delivery_error(&self, account_id: i64, id: i64, error: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE outbox_mutations SET last_error = ?3
             WHERE id = ?1 AND account_id = ?2 AND kind = 'smtp_send' AND status = 'pending'",
            params![id, account_id, error],
        )? == 1)
    }

    pub fn finish_delivery(
        &self,
        account_id: i64,
        id: i64,
        status: &str,
        error: &str,
    ) -> Result<()> {
        if !matches!(status, "sent" | "failed" | "uncertain") {
            return Err(crate::Error::Invalid("nieprawidłowy stan wysyłki".into()));
        }
        if self.conn.execute(
            "UPDATE outbox_mutations SET status = ?3, last_error = ?4
             WHERE id = ?1 AND account_id = ?2 AND status = 'sending'",
            params![id, account_id, status, error],
        )? != 1
        {
            return Err(crate::Error::Invalid(
                "nie znaleziono wysyłanej wiadomości".into(),
            ));
        }
        if status == "sent" {
            self.conn
                .execute("DELETE FROM drafts WHERE outbox_id = ?1", [id])?;
        }
        Ok(())
    }

    /// The receipt was sent or declined: the message does not ask again.
    pub fn receipt_answered(&self, account_id: i64, message_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET receipt_to = '' WHERE account_id = ?1 AND id = ?2",
            params![account_id, message_id],
        )?;
        Ok(())
    }

    pub fn retry_rejected_delivery(&self, account_id: i64, id: i64) -> Result<()> {
        if self.conn.execute(
            "UPDATE outbox_mutations SET status = 'pending', last_error = ''
             WHERE id = ?1 AND account_id = ?2 AND kind = 'smtp_send' AND status = 'failed'",
            params![id, account_id],
        )? != 1
        {
            return Err(crate::Error::Invalid(
                "tej wiadomości nie można bezpiecznie ponowić".into(),
            ));
        }
        Ok(())
    }

    /// Messages in the outbox: everything not known to be sent, oldest first. The message itself
    /// stays in the database, so the list is cheap however big the attachments are.
    pub fn waiting_deliveries(&self, account_id: i64) -> Result<Vec<WaitingDelivery>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, payload_json ->> '$.subject', payload_json -> '$.to', payload_json -> '$.bcc',
                    status, last_error, send_at,
                    EXISTS (SELECT 1 FROM drafts WHERE outbox_id = outbox_mutations.id)
             FROM outbox_mutations
             WHERE account_id = ?1 AND kind = 'smtp_send' AND status <> 'sent' ORDER BY id",
        )?;
        let list = |json: Option<String>| -> Vec<String> {
            json.and_then(|j| serde_json::from_str(&j).ok())
                .unwrap_or_default()
        };
        let rows = stmt
            .query_map([account_id], |r| {
                let mut to = list(r.get(2)?);
                for bcc in list(r.get(3)?) {
                    if !to.contains(&bcc) {
                        to.push(bcc);
                    }
                }
                Ok(WaitingDelivery {
                    id: r.get(0)?,
                    subject: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    to,
                    status: r.get(4)?,
                    error: r.get(5)?,
                    send_at: r.get(6)?,
                    editable: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Takes a message out of the outbox for good. One being sent right now has to finish first.
    pub fn delete_delivery(&self, account_id: i64, id: i64) -> Result<()> {
        if self.conn.execute(
            "DELETE FROM outbox_mutations WHERE id = ?1 AND account_id = ?2 AND kind = 'smtp_send'
             AND status IN ('pending', 'failed', 'uncertain')",
            params![id, account_id],
        )? != 1
        {
            return Err(crate::Error::Invalid(
                "tej wiadomości nie można teraz usunąć z kolejki".into(),
            ));
        }
        self.conn
            .execute("DELETE FROM drafts WHERE outbox_id = ?1", [id])?;
        Ok(())
    }

    /// At start nothing can be in the middle of sending: what the app left that way when it was
    /// closed has an unknown result.
    pub fn settle_interrupted_deliveries(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE outbox_mutations SET status = 'uncertain'
             WHERE kind = 'smtp_send' AND status = 'sending'",
            [],
        )?)
    }

    pub fn delivery_states(&self, account_id: i64) -> Result<Vec<OutboxRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, payload_json, status, last_error FROM outbox_mutations
             WHERE account_id = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([account_id], |r| {
                Ok(OutboxRecord {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    payload_json: r.get(2)?,
                    status: r.get(3)?,
                    error: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Deletes an account with everything kept for it locally: folders, messages (and their
    /// search index), attachments, contacts and the outbox. Returns false for an unknown id.
    pub fn delete_account(&mut self, account_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE account_id = ?1)",
            [account_id],
        )?;
        let deleted = tx.execute("DELETE FROM accounts WHERE id = ?1", [account_id])? > 0;
        tx.commit()?;
        Ok(deleted)
    }

    pub fn flag(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM app_flags WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_flag(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_flags(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn message_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))?)
    }
}

/// Turns user input into a safe FTS5 query: each word becomes a quoted prefix term.
/// Returns `None` for blank input.
pub fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|w| fold(&w.replace('"', "")))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

impl Store {
    /// Refreshes labels/flags of an already cached message. Returns whether it exists.
    /// Records that StormBox marked these messages read on the server, leaving the local
    /// read state alone (new mail stays unread here).
    pub fn set_remote_seen(&mut self, account_id: i64, gm_msgids: &[u64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in gm_msgids {
            tx.execute(
                "UPDATE messages SET remote_seen = 1 WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, *id as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn update_state(&mut self, account_id: i64, meta: &GmailMeta) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let id: Option<i64> = tx
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND gm_msgid = ?2",
                params![account_id, meta.gm_msgid as i64],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { return Ok(false) };
        tx.execute(
            "UPDATE messages SET uid = ?2, starred = ?4,
                seen = CASE WHEN remote_seen IS ?3 THEN seen ELSE ?3 END, remote_seen = ?3
             WHERE id = ?1",
            params![id, meta.uid, meta.seen, meta.starred],
        )?;
        tx.execute(
            "DELETE FROM message_labels WHERE message_id = ?1 AND local = 0",
            [id],
        )?;
        for label in &meta.labels {
            tx.execute(
                "INSERT INTO message_labels(message_id, label) VALUES (?1, ?2)
                 ON CONFLICT(message_id, label) DO UPDATE SET local = 0",
                params![id, label],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }
}

/// Lower-cases and maps the Polish ł/Ł, which Unicode decomposition leaves alone, to plain l.
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'ł' | 'Ł' => 'l',
            c => c,
        })
        .collect::<String>()
        .to_lowercase()
}

/// What `Store::run_filters` did.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterReport {
    pub processed: u32,
    pub changed: u32,
    /// Effects (forward, auto-reply, export…) left out: a manual run only changes local state.
    #[serde(default)]
    pub skipped_effects: u32,
    /// Messages to delete on the server, which the caller does.
    #[serde(default)]
    pub to_delete: Vec<i64>,
}

impl Store {
    /// Runs Sorting Office filters over every message of the account and stores the result
    /// ("Apply filters" in The Bat!). Incoming filters see mail from others, outgoing filters mail
    /// from the account, read and replied filters the messages already read or answered.
    /// Idempotent: a second run changes nothing. Only local actions run (labels, flags, colour,
    /// address book); forwarding, auto-replies, exports and programs run only on new events.
    pub fn run_filters(&mut self, account_id: i64, filters: &[Filter]) -> Result<FilterReport> {
        self.run_filters_on(account_id, filters, crate::changes::ServerMode::Local)
    }

    /// [`Store::run_filters`] for an account with a server: labels, moves and flags are queued
    /// for it as well.
    pub fn run_filters_on(
        &mut self,
        account_id: i64,
        filters: &[Filter],
        mode: crate::changes::ServerMode,
    ) -> Result<FilterReport> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        crate::sorting::run_manual(self, account_id, filters, mode, now)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Contact {
    pub name: String,
    pub email: String,
    /// How many messages mention this address as sender or recipient.
    pub count: i64,
    /// Kept in the address book by the user (as opposed to only seen in mail).
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedContact {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub note: String,
    #[serde(default)]
    pub details: ContactDetails,
    /// `data:image/…;base64,…` or empty.
    #[serde(default)]
    pub photo: String,
    /// Ids of the groups the contact belongs to.
    #[serde(default)]
    pub groups: Vec<i64>,
}

/// What the contact form sends when saving.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ContactInput {
    pub name: String,
    pub email: String,
    pub note: String,
    pub details: ContactDetails,
    pub photo: String,
    pub groups: Vec<i64>,
}

impl Store {
    /// Address book collected from mail: senders and recipients, most frequent first.
    /// `prefix` matches the start of any word of name or address (accent-insensitive via `fold`).
    pub fn suggest_contacts(
        &self,
        account_id: i64,
        prefix: &str,
        exclude: &[String],
        limit: usize,
    ) -> Result<Vec<Contact>> {
        let mut stmt = self.conn.prepare(
            "SELECT MAX(CASE WHEN name <> '' THEN name END), email, COUNT(*) FROM (
                 SELECT from_email AS email, from_name AS name FROM messages WHERE account_id = ?1
                 UNION ALL
                 SELECT r.email, r.name FROM message_recipients r JOIN messages m ON m.id = r.message_id WHERE m.account_id = ?1
             ) WHERE email <> '' GROUP BY lower(email) ORDER BY COUNT(*) DESC, email",
        )?;
        let mut all = stmt
            .query_map([account_id], |r| {
                Ok(Contact {
                    name: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    email: r.get(1)?,
                    count: r.get(2)?,
                    saved: false,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // Saved contacts win over what mail says (their name is the user's choice) and rank first.
        // Every address of a saved contact (primary and extra ones) is suggested.
        let mut saved = Vec::new();
        for book in self.visible_books(account_id)? {
            for (_, name, emails) in self.contact_addresses(book.id)? {
                saved.extend(emails.into_iter().map(|e| (name.clone(), e)));
            }
        }
        for (name, email) in saved {
            match all
                .iter_mut()
                .find(|m| m.email.eq_ignore_ascii_case(&email))
            {
                Some(m) => {
                    m.saved = true;
                    if !name.is_empty() {
                        m.name = name;
                    }
                }
                None => all.push(Contact {
                    name,
                    email,
                    count: 0,
                    saved: true,
                }),
            }
        }
        all.sort_by_key(|c| {
            (
                std::cmp::Reverse(c.saved),
                std::cmp::Reverse(c.count),
                c.email.to_lowercase(),
            )
        });
        let needle = norm(prefix.trim());
        let skip: Vec<String> = exclude.iter().map(|e| e.to_lowercase()).collect();
        Ok(all
            .into_iter()
            .filter(|c| !skip.contains(&c.email.to_lowercase()))
            .filter(|c| {
                needle.is_empty()
                    || norm(&format!("{} {}", c.name, c.email))
                        .split(|ch: char| !ch.is_alphanumeric())
                        .any(|w| w.starts_with(&needle))
                    || norm(&c.email).starts_with(&needle)
                    || norm(&c.email).contains(&format!("@{needle}"))
            })
            .take(limit)
            .collect())
    }
}

impl Store {
    pub fn list_contacts(&self, book_id: i64) -> Result<Vec<SavedContact>> {
        let mut members: std::collections::HashMap<i64, Vec<i64>> =
            std::collections::HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT gm.contact_id, gm.group_id FROM contact_group_members gm
                 JOIN contact_groups g ON g.id = gm.group_id WHERE g.book_id = ?1 ORDER BY g.name COLLATE NOCASE",
            )?;
            let rows = stmt.query_map([book_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (c, g) = row?;
                members.entry(c).or_default().push(g);
            }
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, name, email, note, details_json, photo FROM contacts WHERE book_id = ?1
             ORDER BY name COLLATE NOCASE, email",
        )?;
        let v = stmt
            .query_map([book_id], |r| {
                let id: i64 = r.get(0)?;
                let details: String = r.get(4)?;
                Ok(SavedContact {
                    id,
                    name: r.get(1)?,
                    email: r.get(2)?,
                    note: r.get(3)?,
                    details: serde_json::from_str(&details).unwrap_or_default(),
                    photo: r.get(5)?,
                    groups: members.get(&id).cloned().unwrap_or_default(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(v)
    }

    /// Adds a contact (`id` None) or edits name, address and note only, keeping other fields.
    pub fn save_contact(
        &self,
        book_id: i64,
        id: Option<i64>,
        name: &str,
        email: &str,
        note: &str,
    ) -> Result<SavedContact> {
        let existing = match id {
            Some(id) => self
                .list_contacts(book_id)?
                .into_iter()
                .find(|c| c.id == id),
            None => None,
        };
        let input = ContactInput {
            name: name.into(),
            email: email.into(),
            note: note.into(),
            details: existing
                .as_ref()
                .map(|c| c.details.clone())
                .unwrap_or_default(),
            photo: existing
                .as_ref()
                .map(|c| c.photo.clone())
                .unwrap_or_default(),
            groups: existing.map(|c| c.groups).unwrap_or_default(),
        };
        self.save_contact_full(book_id, id, &input)
    }

    /// Runs `f` in a transaction, or inside the caller's one when already in a transaction.
    pub(crate) fn atomic<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f();
        }
        let tx = self.conn.unchecked_transaction()?;
        let value = f()?;
        tx.commit()?;
        Ok(value)
    }

    /// Adds a contact (`id` None) or replaces all of its fields and group memberships.
    /// The address must look like one and be unique in the book.
    pub fn save_contact_full(
        &self,
        book_id: i64,
        id: Option<i64>,
        input: &ContactInput,
    ) -> Result<SavedContact> {
        self.atomic(|| self.save_contact_inner(book_id, id, input))
    }

    fn save_contact_inner(
        &self,
        book_id: i64,
        id: Option<i64>,
        input: &ContactInput,
    ) -> Result<SavedContact> {
        let email = input.email.trim();
        if !valid_email(email) {
            return Err(crate::Error::Invalid(format!(
                "niepoprawny adres e-mail: „{email}”"
            )));
        }
        let mut details = input.details.clone();
        details.normalize(email);
        if let Some(bad) = details.emails.iter().find(|e| !valid_email(e)) {
            return Err(crate::Error::Invalid(format!(
                "niepoprawny adres e-mail: „{bad}”"
            )));
        }
        let photo = input.photo.trim();
        if !photo.is_empty() && !crate::addressbook::valid_photo(photo) {
            return Err(crate::Error::Invalid(
                "zdjęcie jest zbyt duże lub ma zły format".into(),
            ));
        }
        // Every address belongs to one contact only, or suggestions and imports would not know
        // whose it is.
        for e in std::iter::once(email).chain(details.emails.iter().map(String::as_str)) {
            if let Some(other) = self.contact_owning(book_id, e)? {
                if Some(other) != id {
                    return Err(crate::Error::Invalid(format!(
                        "adres {e} ma już inny kontakt"
                    )));
                }
            }
        }
        let details_json =
            serde_json::to_string(&details).map_err(|e| crate::Error::Invalid(e.to_string()))?;
        let (name, note) = (input.name.trim(), input.note.trim());
        let id = match id {
            Some(id) => {
                let n = self.conn.execute(
                    "UPDATE contacts SET name = ?3, email = ?4, note = ?5, details_json = ?6, photo = ?7
                     WHERE id = ?1 AND book_id = ?2",
                    params![id, book_id, name, email, note, details_json, photo],
                )?;
                if n == 0 {
                    return Err(crate::Error::Invalid("nie ma takiego kontaktu".into()));
                }
                id
            }
            None => {
                self.conn.execute(
                    "INSERT INTO contacts(book_id, email, name, note, details_json, photo)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![book_id, email, name, note, details_json, photo],
                )?;
                self.conn.last_insert_rowid()
            }
        };
        self.conn.execute(
            "DELETE FROM contact_group_members WHERE contact_id = ?1",
            [id],
        )?;
        let mut groups = Vec::new();
        for g in &input.groups {
            // Only groups of the same book.
            let n = self.conn.execute(
                "INSERT OR IGNORE INTO contact_group_members(group_id, contact_id)
                 SELECT id, ?2 FROM contact_groups WHERE id = ?1 AND book_id = ?3",
                params![g, id, book_id],
            )?;
            if n > 0 {
                groups.push(*g);
            }
        }
        Ok(SavedContact {
            id,
            name: name.to_string(),
            email: email.to_string(),
            note: note.to_string(),
            details,
            photo: photo.to_string(),
            groups,
        })
    }

    pub fn delete_contact(&self, book_id: i64, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM contacts WHERE id = ?1 AND book_id = ?2",
            params![id, book_id],
        )?;
        Ok(())
    }
}

impl Store {
    /// Id of the contact that has `email` as its primary or extra address.
    pub(crate) fn contact_owning(&self, book_id: i64, email: &str) -> Result<Option<i64>> {
        let primary: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM contacts WHERE book_id = ?1 AND email = ?2",
                params![book_id, email],
                |r| r.get(0),
            )
            .optional()?;
        if primary.is_some() {
            return Ok(primary);
        }
        Ok(self
            .contact_addresses(book_id)?
            .into_iter()
            .find(|(_, _, emails)| emails.iter().any(|e| e.eq_ignore_ascii_case(email)))
            .map(|(id, _, _)| id))
    }

    /// `(id, name, every address)` of each contact, without photos (cheap enough per keystroke).
    pub(crate) fn contact_addresses(
        &self,
        book_id: i64,
    ) -> Result<Vec<(i64, String, Vec<String>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, email, details_json FROM contacts WHERE book_id = ?1 ORDER BY name COLLATE NOCASE, email",
        )?;
        let rows = stmt
            .query_map([book_id], |r| {
                let details: String = r.get(3)?;
                let details: ContactDetails = serde_json::from_str(&details).unwrap_or_default();
                let mut emails = vec![r.get::<_, String>(2)?];
                emails.extend(details.emails);
                Ok((r.get(0)?, r.get(1)?, emails))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

pub(crate) fn valid_email(email: &str) -> bool {
    email.split_once('@').is_some_and(|(l, d)| {
        !l.is_empty() && d.contains('.') && !email.contains(char::is_whitespace)
    })
}

#[cfg(test)]
mod outbox_delivery_tests {
    use super::*;

    #[test]
    fn migration_preserves_legacy_entries_and_delivery_claims_are_account_scoped() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE outbox_mutations (
                id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, kind TEXT NOT NULL,
                payload_json TEXT NOT NULL, created_ts INTEGER NOT NULL DEFAULT 0
            ); INSERT INTO outbox_mutations(account_id, kind, payload_json) VALUES (1, 'send_message', '{}');").unwrap();
        let store = Store::init(conn, false).unwrap();
        let a = store.ensure_account("a@example.org", "").unwrap();
        let b = store.ensure_account("b@example.org", "").unwrap();
        assert_eq!(store.delivery_states(a).unwrap()[0].status, "legacy");
        let id = store.queue_delivery(a, "{}").unwrap();
        assert!(!store.claim_delivery(b, id).unwrap());
        assert!(store.claim_delivery(a, id).unwrap());
        assert!(!store.claim_delivery(a, id).unwrap());
        store
            .finish_delivery(a, id, "uncertain", "connection lost")
            .unwrap();
        assert!(store.retry_rejected_delivery(a, id).is_err());
        let rejected = store.queue_delivery(a, "{}").unwrap();
        assert!(store.claim_delivery(a, rejected).unwrap());
        store.finish_delivery(a, rejected, "failed", "550").unwrap();
        store.retry_rejected_delivery(a, rejected).unwrap();
        assert!(store.claim_delivery(a, rejected).unwrap());
        store.finish_delivery(a, rejected, "sent", "").unwrap();
        assert!(store.retry_rejected_delivery(a, rejected).is_err());
    }

    #[test]
    fn the_outbox_lists_what_was_not_sent_and_lets_it_be_removed() {
        let store = Store::open_in_memory().unwrap();
        let a = store.ensure_account("a@example.org", "").unwrap();
        let b = store.ensure_account("b@example.org", "").unwrap();
        let payload = r#"{"from":"a@example.org","to":["x@y.pl","z@y.pl"],"bcc":["z@y.pl","u@y.pl"],"subject":"Oferta","mime_base64":"QQ=="}"#;
        let id = store.queue_delivery(a, payload).unwrap();
        let sent = store.queue_delivery(a, "{}").unwrap();
        assert!(store.claim_delivery(a, sent).unwrap());
        store.finish_delivery(a, sent, "sent", "").unwrap();
        store.queue_outbox(a, "send_message", "{}").unwrap();

        let waiting = store.waiting_deliveries(a).unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].subject, "Oferta");
        assert_eq!(waiting[0].to, ["x@y.pl", "z@y.pl", "u@y.pl"]);
        assert!(store.waiting_deliveries(b).unwrap().is_empty());

        // While it is being sent it cannot be removed; after a crash the result is unknown.
        assert!(store.claim_delivery(a, id).unwrap());
        assert!(store.delete_delivery(a, id).is_err());
        assert_eq!(store.settle_interrupted_deliveries().unwrap(), 1);
        assert_eq!(store.waiting_deliveries(a).unwrap()[0].status, "uncertain");
        assert!(store.delete_delivery(b, id).is_err());
        assert!(store.delete_delivery(a, sent).is_err());
        store.delete_delivery(a, id).unwrap();
        assert!(store.waiting_deliveries(a).unwrap().is_empty());
    }

    #[test]
    fn html_body_and_content_ids_reach_the_reader() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("owner@example.org", "").unwrap();
        let folder = store.ensure_folder(account, "All Mail").unwrap();
        let html = b"From: a@example.org\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: text/html\r\n\r\n<p>Hi <img src=\"cid:logo@x\"></p>\r\n--r\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n--r--\r\n";
        let text = b"From: a@example.org\r\nContent-Type: text/plain\r\n\r\nJust text\r\n";
        let mut ids = Vec::new();
        for (n, raw) in [&html[..], &text[..]].into_iter().enumerate() {
            let parsed = crate::parse::parse_message(raw).unwrap();
            let meta = GmailMeta {
                uid: n as u32 + 1,
                gm_msgid: n as u64 + 1,
                ..Default::default()
            };
            let (Upserted::Inserted(id) | Upserted::Updated(id)) = store
                .upsert_message(account, folder, &meta, &parsed)
                .unwrap();
            ids.push(id);
        }
        let m = store.get_message(account, ids[0]).unwrap().unwrap();
        assert!(m.body_html.unwrap().contains("cid:logo@x"));
        let list = store.attachments(account, ids[0]).unwrap().unwrap();
        assert_eq!(list.items[0].content_id.as_deref(), Some("logo@x"));
        assert_eq!(
            store
                .get_message(account, ids[1])
                .unwrap()
                .unwrap()
                .body_html,
            None
        );
        // A text message stored before v11 has text converted to HTML; it stays a text message.
        let fake = mail_parser::decoders::html::text_to_html("Just text");
        store
            .conn
            .execute(
                "UPDATE messages SET body_html = ?2, body_text = 'Just text' WHERE id = ?1",
                params![ids[1], fake],
            )
            .unwrap();
        assert_eq!(
            store
                .get_message(account, ids[1])
                .unwrap()
                .unwrap()
                .body_html,
            None
        );
    }

    #[test]
    fn legacy_attachment_recovery_checks_account_and_message_identity() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("owner@example.org", "").unwrap();
        let other = store.ensure_account("other@example.org", "").unwrap();
        let folder = store.ensure_folder(account, "All Mail").unwrap();
        store.set_folder_state(folder, 12, 4).unwrap();
        let raw = b"From: a@example.org\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"file.bin\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAQID\r\n--x--\r\n";
        let parsed = crate::parse::parse_message(raw).unwrap();
        let meta = GmailMeta {
            uid: 4,
            gm_msgid: 55,
            ..Default::default()
        };
        let Upserted::Inserted(id) = store
            .upsert_message(account, folder, &meta, &parsed)
            .unwrap()
        else {
            panic!("expected insert")
        };
        store
            .conn
            .execute(
                "DELETE FROM message_attachments WHERE message_id = ?1",
                [id],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE messages SET attachments_state = 'unknown' WHERE id = ?1",
                [id],
            )
            .unwrap();
        let source = store.attachment_source(account, id).unwrap().unwrap();
        assert_eq!(
            (source.uidvalidity, source.uid, source.gm_msgid),
            (12, 4, 55)
        );
        assert!(store.attachment_source(other, id).unwrap().is_none());
        assert!(store.recover_attachments(account, id, 56, &parsed).is_err());
        store.recover_attachments(account, id, 55, &parsed).unwrap();
        let list = store.attachments(account, id).unwrap().unwrap();
        assert_eq!(list.state, "ready");
        assert_eq!(
            store
                .attachment_content(account, list.items[0].id)
                .unwrap()
                .unwrap()
                .1,
            [1, 2, 3]
        );
        assert!(store.recover_attachments(account, id, 55, &parsed).is_err());
    }

    #[test]
    fn migrating_old_messages_preserves_them_and_allows_reimport_to_fill_attachments() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("owner@example.org", "").unwrap();
        let folder = store.ensure_folder(account, "Import").unwrap();
        let raw = b"From: a@example.org\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"file.bin\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAQID\r\n--x--\r\n";
        let parsed = crate::parse::parse_message(raw).unwrap();
        let meta = GmailMeta {
            uid: 4,
            gm_msgid: 55,
            ..Default::default()
        };
        let Upserted::Inserted(id) = store
            .upsert_message(account, folder, &meta, &parsed)
            .unwrap()
        else {
            panic!("expected insert")
        };
        let conn = store.conn;
        conn.execute_batch("DROP TABLE message_attachments; ALTER TABLE messages DROP COLUMN attachments_state; PRAGMA user_version=5;").unwrap();
        let mut migrated = Store::init(conn, false).unwrap();
        let original = migrated.get_message(account, id).unwrap().unwrap();
        assert!(original.has_attachments);
        assert_eq!(
            migrated.attachments(account, id).unwrap().unwrap().state,
            "unknown"
        );
        assert!(matches!(
            migrated
                .upsert_message(account, folder, &meta, &parsed)
                .unwrap(),
            Upserted::Updated(_)
        ));
        let restored = migrated.attachments(account, id).unwrap().unwrap();
        assert_eq!(restored.state, "ready");
        assert_eq!(
            migrated
                .attachment_content(account, restored.items[0].id)
                .unwrap()
                .unwrap()
                .1,
            [1, 2, 3]
        );
    }
}
