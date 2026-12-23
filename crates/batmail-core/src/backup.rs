//! Backup and restore of the whole mailbox to one file, like Tools > Backup in The Bat!.
//!
//! A backup is a plain SQLite snapshot of the local database (`VACUUM INTO`) with one extra
//! table, `batmail_backup`, holding the format marker, the creation time and the settings that
//! live outside the database (the interface's settings and the account's OAuth client id).
//! Secrets are never written: refresh tokens stay in the Keychain and the client secret is left
//! out. The Bat!'s own `.tbk` files use an undocumented format and cannot be read here.
//! With a password the whole file is encrypted (SQLCipher, key derived from the password), so the
//! mail in it cannot be read without it; the password is not stored anywhere. Without one the
//! backup is plain, also for an encrypted database (the device key stays in this Mac's Keychain).

use crate::{
    store::{Store, SCHEMA_VERSION},
    Error, Result,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File extension of StormBox backups (`.tbk` belongs to The Bat!).
pub const EXTENSION: &str = "bmbk";
const FORMAT: &str = "batmail-backup";
const FORMAT_VERSION: i64 = 1;
const META_TABLE: &str = "batmail_backup";

/// Settings stored next to the database snapshot, as JSON text chosen by the caller.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Extras {
    /// Interface settings (templates, filters, colours, language...).
    #[serde(default)]
    pub ui_settings: String,
    /// Account settings without secrets.
    #[serde(default)]
    pub account_settings: String,
}

/// What a backup holds, shown before it is restored.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BackupInfo {
    pub created_at: i64,
    pub app_version: String,
    pub accounts: i64,
    pub messages: i64,
    pub contacts: i64,
    /// The file is protected with a password.
    #[serde(default)]
    pub encrypted: bool,
}

fn invalid(msg: &str) -> Error {
    Error::Invalid(msg.to_string())
}

fn not_a_backup() -> Error {
    invalid("To nie jest kopia zapasowa StormBOX (pliki .tbk nie są obsługiwane)")
}

/// `path` with a suffix appended to the file name (`x.sqlite` -> `x.sqlite-wal`).
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::Invalid(format!("{}: {e}", path.display()))),
    }
}

fn remove_db_files(path: &Path) -> Result<()> {
    remove_if_exists(path)?;
    remove_if_exists(&with_suffix(path, "-wal"))?;
    remove_if_exists(&with_suffix(path, "-shm"))?;
    remove_if_exists(&with_suffix(path, "-journal"))
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    std::fs::rename(from, to)
        .map_err(|e| Error::Invalid(format!("{} -> {}: {e}", from.display(), to.display())))
}

/// Puts the finished file `from` in place of `to`. A plain move when it can be done; else (another
/// disk, or a sandbox that allows only `to`) the content is copied and `from` removed.
pub fn place(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::File::open(to)?.sync_all()?;
    std::fs::remove_file(from)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn count(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}

fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            &format!("SELECT value FROM {META_TABLE} WHERE key = ?1"),
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

/// Error text when a protected backup is opened without its password (the interface matches on it).
pub const PASSWORD_NEEDED: &str = "Ta kopia zapasowa jest chroniona hasłem";

/// A password that was actually given (an empty field means none).
fn given(password: Option<&str>) -> Option<&str> {
    password.filter(|p| !p.is_empty())
}

/// Whether the backup at `path` is protected with a password. An encrypted file looks like
/// random bytes, so only a `.bmbk` file counts; anything else that is not SQLite (a `.tbk` of
/// The Bat!, say) is simply not a backup.
pub fn needs_password(path: &Path) -> Result<bool> {
    if !crate::dbcrypt::is_encrypted_file(path)? {
        return Ok(false);
    }
    let ours = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
    if ours {
        Ok(true)
    } else {
        Err(not_a_backup())
    }
}

fn info(conn: &Connection) -> Result<BackupInfo> {
    Ok(BackupInfo {
        created_at: meta(conn, "created_at")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        app_version: meta(conn, "app_version")?.unwrap_or_default(),
        accounts: count(conn, "accounts")?,
        messages: count(conn, "messages")?,
        contacts: count(conn, "contacts")?,
        encrypted: false,
    })
}

/// Writes a backup of `store` to `dest`, replacing a file the user chose to overwrite. With a
/// `password` the file is encrypted from the first byte (no plain copy is ever written).
pub fn create(
    store: &Store,
    dest: &Path,
    extras: &Extras,
    app_version: &str,
    password: Option<&str>,
) -> Result<BackupInfo> {
    let part = with_suffix(dest, ".part");
    create_via(store, &part, dest, extras, app_version, password)
}

/// Like [`create`], with the unfinished file at `part`: in the App Sandbox nothing may be written
/// next to `dest`.
pub fn create_via(
    store: &Store,
    part: &Path,
    dest: &Path,
    extras: &Extras,
    app_version: &str,
    password: Option<&str>,
) -> Result<BackupInfo> {
    let password = given(password);
    remove_db_files(part)?;
    let result = (|| {
        let target = part
            .to_str()
            .ok_or_else(|| invalid("nieobsługiwana ścieżka pliku"))?;
        if let Some(password) = password {
            crate::dbcrypt::export_with_password(&store.conn, part, password)?;
        } else if store.is_encrypted() {
            // VACUUM INTO would keep the device key, which another Mac does not have: the backup
            // is a plain copy, like a backup of an unencrypted database.
            crate::dbcrypt::export(&store.conn, part, None)?;
        } else {
            store.conn.execute("VACUUM INTO ?1", [target])?;
        }
        let conn = Connection::open(part)?;
        if let Some(password) = password {
            crate::dbcrypt::unlock_with_password(&conn, password)?;
        }
        conn.pragma_update(None, "journal_mode", "DELETE")?;
        conn.execute_batch(&format!(
            "CREATE TABLE {META_TABLE} (key TEXT PRIMARY KEY, value TEXT NOT NULL)"
        ))?;
        let rows = [
            ("format", FORMAT.to_string()),
            ("format_version", FORMAT_VERSION.to_string()),
            ("schema_version", SCHEMA_VERSION.to_string()),
            ("created_at", now().to_string()),
            ("app_version", app_version.to_string()),
            ("ui_settings", extras.ui_settings.clone()),
            ("account_settings", extras.account_settings.clone()),
        ];
        for (k, v) in rows {
            conn.execute(
                &format!("INSERT INTO {META_TABLE} (key, value) VALUES (?1, ?2)"),
                params![k, v],
            )?;
        }
        let info = BackupInfo {
            encrypted: password.is_some(),
            ..info(&conn)?
        };
        drop(conn);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The backup holds the whole mailbox: readable only by the user.
            std::fs::set_permissions(part, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| Error::Invalid(e.to_string()))?;
        }
        place(part, dest).map_err(|e| Error::Invalid(format!("{}: {e}", dest.display())))?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = remove_db_files(part);
    }
    result
}

fn open_checked(path: &Path, flags: OpenFlags, password: Option<&str>) -> Result<Connection> {
    let encrypted = needs_password(path)?;
    let conn = Connection::open_with_flags(path, flags)?;
    if encrypted {
        let password = given(password).ok_or_else(|| invalid(PASSWORD_NEEDED))?;
        crate::dbcrypt::unlock_with_password(&conn, password)?;
    }
    let has_meta = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
        .and_then(|mut s| s.exists([META_TABLE]))
        .map_err(|_| not_a_backup())?;
    if !has_meta || meta(&conn, "format")?.as_deref() != Some(FORMAT) {
        return Err(not_a_backup());
    }
    let newer = |key: &str, mine: i64| -> Result<bool> {
        Ok(meta(&conn, key)?
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(i64::MAX)
            > mine)
    };
    if newer("format_version", FORMAT_VERSION)? || newer("schema_version", SCHEMA_VERSION)? {
        return Err(invalid(
            "Kopia pochodzi z nowszej wersji StormBOX; zaktualizuj aplikację",
        ));
    }
    let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(invalid("Plik kopii jest uszkodzony"));
    }
    Ok(conn)
}

/// Checks that `path` is a StormBox backup this version can restore, and says what it holds.
/// A protected backup needs its `password` (else the error is [`PASSWORD_NEEDED`]).
pub fn inspect(path: &Path, password: Option<&str>) -> Result<BackupInfo> {
    let conn = open_checked(path, OpenFlags::SQLITE_OPEN_READ_ONLY, password)?;
    Ok(BackupInfo {
        encrypted: needs_password(path)?,
        ..info(&conn)?
    })
}

/// Copies the backup to `staging` and turns it into a regular database (migrated to the current
/// schema). Nothing live is touched; [`swap_in`] then puts it in place.
pub fn prepare_restore(
    src: &Path,
    staging: &Path,
    password: Option<&str>,
) -> Result<(BackupInfo, Extras)> {
    let encrypted = inspect(src, password)?.encrypted;
    remove_db_files(staging)?;
    let result = (|| {
        if encrypted {
            // Decrypted straight into the staging copy, which then is a plain database like a
            // backup without a password (the live database is encrypted again by the caller).
            drop(open_checked(
                src,
                OpenFlags::SQLITE_OPEN_READ_ONLY,
                password,
            )?);
            crate::dbcrypt::decrypt_copy(src, staging, given(password).unwrap_or_default())?;
        } else {
            std::fs::copy(src, staging).map_err(|e| Error::Invalid(e.to_string()))?;
        }
        let conn = open_checked(staging, OpenFlags::SQLITE_OPEN_READ_WRITE, None)?;
        let info = BackupInfo {
            encrypted,
            ..info(&conn)?
        };
        let extras = Extras {
            ui_settings: meta(&conn, "ui_settings")?.unwrap_or_default(),
            account_settings: meta(&conn, "account_settings")?.unwrap_or_default(),
        };
        conn.execute_batch(&format!("DROP TABLE {META_TABLE}"))?;
        drop(conn);
        // Runs the migrations; closing it checkpoints the WAL back into the file.
        Store::open(staging)?.unschedule_all()?;
        Ok((info, extras))
    })();
    if result.is_err() {
        let _ = remove_db_files(staging);
    }
    result
}

/// Start of the names of backups made by themselves; the rest is `YYYY-MM-DD-HHMMSS`.
const AUTO_PREFIX: &str = "StormBOX-auto-";
/// The same under the app's earlier names; those files still count and get pruned.
const OLD_AUTO_PREFIXES: [&str; 2] = ["StormBox-auto-", "BatMail-auto-"];

/// File name for an automatic backup made at `stamp` (local time, `YYYY-MM-DD-HHMMSS`).
pub fn auto_name(stamp: &str) -> Result<String> {
    if !is_stamp(stamp) {
        return Err(invalid("nieprawidłowa data kopii"));
    }
    Ok(format!("{AUTO_PREFIX}{stamp}.{EXTENSION}"))
}

fn is_stamp(s: &str) -> bool {
    s.len() == 17
        && s.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 | 10 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// The part of an automatic backup's file name after the prefix.
fn auto_stamp(name: &str) -> Option<&str> {
    std::iter::once(AUTO_PREFIX)
        .chain(OLD_AUTO_PREFIXES)
        .find_map(|prefix| name.strip_prefix(prefix))
}

/// Deletes the oldest automatic backups in `folder` beyond the newest `keep`. Other files,
/// backups made by hand included, are never touched.
pub fn prune_auto(folder: &Path, keep: usize) -> Result<usize> {
    let io = |e: std::io::Error| Error::Invalid(e.to_string());
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map_err(io)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| {
            auto_stamp(n)
                .and_then(|n| n.strip_suffix(EXTENSION)?.strip_suffix('.'))
                .is_some_and(is_stamp)
        })
        .collect();
    // By date, whichever name the app had then.
    names.sort_by(|a, b| auto_stamp(a).cmp(&auto_stamp(b)));
    let extra = names.len().saturating_sub(keep.max(1));
    for name in &names[..extra] {
        std::fs::remove_file(folder.join(name)).map_err(io)?;
    }
    Ok(extra)
}

/// Replaces the database at `live` with `staging`. The previous database is kept next to it as
/// `<name>.before-restore`, whose path is returned when there was one. Every connection to
/// `live` must be closed first.
pub fn swap_in(staging: &Path, live: &Path) -> Result<Option<PathBuf>> {
    let previous = with_suffix(live, ".before-restore");
    let kept = if live.exists() {
        remove_db_files(&previous)?;
        for sidecar in ["-wal", "-shm"] {
            let from = with_suffix(live, sidecar);
            if from.exists() {
                rename(&from, &with_suffix(&previous, sidecar))?;
            }
        }
        rename(live, &previous)?;
        Some(previous)
    } else {
        None
    };
    rename(staging, live)?;
    remove_if_exists(&with_suffix(staging, "-wal"))?;
    remove_if_exists(&with_suffix(staging, "-shm"))?;
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{DemoServer, ALL_MAIL, DEMO_ACCOUNT};
    use crate::sync::sync_folder;

    fn tmp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "batmail-backup-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn demo_store(path: &Path) -> Store {
        let mut store = Store::open(path).unwrap();
        let account = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, account, ALL_MAIL).unwrap();
        store
            .save_contact(
                store.main_book(account).unwrap(),
                None,
                "Ala",
                "ala@example.com",
                "",
            )
            .unwrap();
        store
    }

    #[test]
    fn automatic_backups_from_before_the_rename_are_pruned_by_date() {
        let dir = std::env::temp_dir().join(format!("batmail-prune-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = [
            format!("BatMail-auto-2026-01-01-080000.{EXTENSION}"),
            format!("StormBox-auto-2026-01-02-080000.{EXTENSION}"),
        ];
        let new = auto_name("2026-01-03-080000").unwrap();
        for n in old.iter().chain([&new]) {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        assert_eq!(prune_auto(&dir, 2).unwrap(), 1);
        assert!(!dir.join(&old[0]).exists());
        assert!(dir.join(&old[1]).exists() && dir.join(&new).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_old_automatic_backups_are_deleted() {
        let dir = std::env::temp_dir().join(format!("batmail-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = [
            "StormBOX-2026-01-01.bmbk",
            "StormBOX-auto-notatki.bmbk",
            "StormBOX-auto-2026-01-01-080000.txt",
        ];
        let auto: Vec<String> = [
            "2026-01-01-080000",
            "2026-01-02-080000",
            "2026-01-03-080000",
        ]
        .iter()
        .map(|s| auto_name(s).unwrap())
        .collect();
        for n in mine.iter().copied().chain(auto.iter().map(String::as_str)) {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        assert_eq!(prune_auto(&dir, 2).unwrap(), 1);
        assert!(!dir.join(&auto[0]).exists());
        assert!(dir.join(&auto[1]).exists() && dir.join(&auto[2]).exists());
        assert!(mine.iter().all(|n| dir.join(n).exists()));
        // The newest one stays whatever the setting says.
        assert_eq!(prune_auto(&dir, 0).unwrap(), 1);
        assert!(dir.join(&auto[2]).exists());
        assert!(auto_name("../../x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn backup_of_an_encrypted_database_is_readable_without_the_key() {
        let _g = crate::dbcrypt::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::dbcrypt::set_key(None);
        let dir = tmp_dir("encrypted");
        let live = dir.join("batmail.sqlite");
        let mut store = demo_store(&live);
        let messages = store.message_count().unwrap();
        let key = crate::dbcrypt::new_key().unwrap();
        crate::dbcrypt::convert(&mut store, &live, Some(key)).unwrap();
        let file = dir.join("kopia.bmbk");
        let made = create(&store, &file, &Extras::default(), "0.1.0", None).unwrap();
        assert_eq!(made.messages, messages);
        drop(store);
        crate::dbcrypt::set_key(None);
        assert!(!crate::dbcrypt::is_encrypted_file(&file).unwrap());
        assert_eq!(inspect(&file, None).unwrap(), made);
        let staging = dir.join("restore.sqlite");
        prepare_restore(&file, &staging, None).unwrap();
        assert_eq!(
            Store::open(&staging).unwrap().message_count().unwrap(),
            messages
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backup_round_trip_restores_mail_contacts_and_settings() {
        let dir = tmp_dir("roundtrip");
        let live = dir.join("batmail.sqlite");
        let store = demo_store(&live);
        let messages = store.message_count().unwrap();
        assert!(messages > 0);
        let extras = Extras {
            ui_settings: r#"{"batmail.lang":"en"}"#.into(),
            account_settings: r#"{"client_id":"abc"}"#.into(),
        };
        let file = dir.join("kopia.bmbk");
        std::fs::write(&file, b"old file the user chose to overwrite").unwrap();
        let made = create(&store, &file, &extras, "0.1.0", None).unwrap();
        assert_eq!(made.messages, messages);
        assert_eq!(made.contacts, 1);
        assert_eq!(made.accounts, 1);
        assert!(!with_suffix(&file, ".part").exists());
        assert_eq!(inspect(&file, None).unwrap(), made);

        // Mail arriving after the backup is dropped by the restore.
        let account = store.list_accounts().unwrap()[0].id;
        store
            .delete_contact(
                store.main_book(account).unwrap(),
                store
                    .list_contacts(store.main_book(account).unwrap())
                    .unwrap()[0]
                    .id,
            )
            .unwrap();
        drop(store);

        let staging = dir.join("restore.sqlite");
        let (info, got) = prepare_restore(&file, &staging, None).unwrap();
        assert_eq!(info, made);
        assert_eq!(got, extras);
        let previous = swap_in(&staging, &live).unwrap().unwrap();
        assert!(previous.exists());
        assert!(!staging.exists());

        let restored = Store::open(&live).unwrap();
        assert_eq!(restored.message_count().unwrap(), messages);
        assert_eq!(
            restored
                .list_contacts(restored.main_book(account).unwrap())
                .unwrap()
                .len(),
            1
        );
        let has_meta: bool = restored
            .conn
            .prepare("SELECT 1 FROM sqlite_master WHERE name = 'batmail_backup'")
            .unwrap()
            .exists([])
            .unwrap();
        assert!(
            !has_meta,
            "the marker table must not stay in the live database"
        );
        assert_eq!(
            Store::open(&previous)
                .unwrap()
                .list_contacts(account)
                .unwrap()
                .len(),
            0
        );
        drop(restored);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_files_that_are_not_batmail_backups() {
        let dir = tmp_dir("reject");
        let tbk = dir.join("TheBat.tbk");
        std::fs::write(&tbk, b"TBK\x00 proprietary archive of The Bat!").unwrap();
        assert!(inspect(&tbk, None)
            .unwrap_err()
            .to_string()
            .contains(".tbk"));

        // A StormBox database itself (without the marker) is not a backup either.
        let db = dir.join("plain.sqlite");
        drop(demo_store(&db));
        assert!(inspect(&db, None).is_err());

        let staging = dir.join("staging.sqlite");
        assert!(prepare_restore(&tbk, &staging, None).is_err());
        assert!(!staging.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_backups_from_a_newer_version() {
        let dir = tmp_dir("newer");
        let store = demo_store(&dir.join("live.sqlite"));
        let file = dir.join("new.bmbk");
        create(&store, &file, &Extras::default(), "9.9.9", None).unwrap();
        Connection::open(&file)
            .unwrap()
            .execute(
                "UPDATE batmail_backup SET value = ?1 WHERE key = 'schema_version'",
                [(SCHEMA_VERSION + 1).to_string()],
            )
            .unwrap();
        assert!(inspect(&file, None)
            .unwrap_err()
            .to_string()
            .contains("nowszej"));
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_password_protects_the_whole_backup() {
        let _g = crate::dbcrypt::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::dbcrypt::set_key(None);
        let dir = tmp_dir("password");
        let live = dir.join("batmail.sqlite");
        let mut store = demo_store(&live);
        let messages = store.message_count().unwrap();
        let extras = Extras {
            ui_settings: r#"{"batmail.lang":"pl"}"#.into(),
            account_settings: String::new(),
        };
        let file = dir.join("kopia.bmbk");
        let password = "zażółć 'gęślą' \"jaźń\" x'00";
        let made = create(&store, &file, &extras, "0.1.0", Some(password)).unwrap();
        assert!(made.encrypted);
        assert_eq!(made.messages, messages);
        // Nothing of the mail or the settings is readable in the file.
        let bytes = std::fs::read(&file).unwrap();
        assert!(needs_password(&file).unwrap());
        assert!(!bytes.starts_with(b"SQLite format 3"));
        for needle in [&b"ala@example.com"[..], b"batmail.lang", b"batmail_backup"] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle));
        }
        assert!(!dir.join("kopia.bmbk.part").exists());
        assert_eq!(
            inspect(&file, None).unwrap_err().to_string(),
            PASSWORD_NEEDED
        );
        assert_eq!(
            inspect(&file, Some("")).unwrap_err().to_string(),
            PASSWORD_NEEDED
        );
        assert!(inspect(&file, Some("złe hasło"))
            .unwrap_err()
            .to_string()
            .contains(crate::dbcrypt::WRONG_PASSWORD));
        assert_eq!(inspect(&file, Some(password)).unwrap(), made);
        let staging = dir.join("restore.sqlite");
        assert!(prepare_restore(&file, &staging, Some("złe")).is_err());
        assert!(
            !staging.exists(),
            "nothing is left behind after a wrong password"
        );
        let (info, got) = prepare_restore(&file, &staging, Some(password)).unwrap();
        assert!(info.encrypted);
        assert_eq!(got, extras);
        // The staging copy is a regular plain database, ready to be swapped in.
        assert!(!crate::dbcrypt::is_encrypted_file(&staging).unwrap());
        assert_eq!(
            Store::open(&staging).unwrap().message_count().unwrap(),
            messages
        );
        // An encrypted mailbox gives a password-protected backup too (not a plain one).
        let key = crate::dbcrypt::new_key().unwrap();
        crate::dbcrypt::convert(&mut store, &live, Some(key)).unwrap();
        let second = dir.join("druga.bmbk");
        create(&store, &second, &extras, "0.1.0", Some("inne")).unwrap();
        drop(store);
        crate::dbcrypt::set_key(None);
        assert_eq!(inspect(&second, Some("inne")).unwrap().messages, messages);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// In the App Sandbox the unfinished file is elsewhere and only the chosen file may be written.
    #[cfg(unix)]
    #[test]
    fn a_backup_is_made_without_touching_the_folder_around_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("batmail-via-{}", std::process::id()));
        let chosen = dir.join("chosen");
        std::fs::create_dir_all(&chosen).unwrap();
        let dest = chosen.join("kopia.bmbk");
        std::fs::write(&dest, b"older file").unwrap();
        // No new names and no renames in this folder (root ignores this and takes the other way).
        std::fs::set_permissions(&chosen, std::fs::Permissions::from_mode(0o500)).unwrap();
        let store = Store::open_in_memory().unwrap();
        let part = dir.join("backup.part");
        let made = create_via(&store, &part, &dest, &Extras::default(), "0", None);
        std::fs::set_permissions(&chosen, std::fs::Permissions::from_mode(0o700)).unwrap();
        made.unwrap();
        assert!(!part.exists());
        inspect(&dest, None).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
