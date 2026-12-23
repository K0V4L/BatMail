//! Optional encryption of the local database on disk (SQLCipher, AES-256 with HMAC per page).
//!
//! The whole SQLite file is encrypted: mail, attachments, contacts, the outbox and the WAL. The
//! 256-bit key is random and lives outside the file (the app keeps it in the macOS Keychain);
//! the process registers it once with [`set_key`] and every [`Store::open`] of an encrypted file
//! then uses it. A plain file is still opened as it is, so a database without encryption keeps
//! working and switching it on or off is a conversion of the file ([`convert`]).

use crate::{
    store::{Store, SCHEMA_VERSION},
    Error, Result,
};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, RwLock};

/// Length of the database key in bytes (AES-256).
pub const KEY_LEN: usize = 32;
pub type Key = [u8; KEY_LEN];

/// The first 16 bytes of every unencrypted SQLite file. An encrypted file starts with its salt.
const PLAIN_HEADER: &[u8; 16] = b"SQLite format 3\0";

static KEY: RwLock<Option<Key>> = RwLock::new(None);

/// Which database files are open in this process (the app's own connection, background sync,
/// sending) and which are being rewritten by [`convert`].
#[derive(Default)]
struct Files {
    open: HashMap<PathBuf, usize>,
    converting: HashSet<PathBuf>,
}

static FILES: LazyLock<Mutex<Files>> = LazyLock::new(Default::default);

fn files() -> std::sync::MutexGuard<'static, Files> {
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The same file always gives the same name, however the path was spelled.
fn file_id(path: &Path) -> PathBuf {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    dir.join(path.file_name().unwrap_or_default())
}

/// Counts one open database file for as long as the [`Store`] lives.
pub(crate) struct OpenGuard(PathBuf);

impl OpenGuard {
    /// `during_convert`: the reopen done by [`convert`] itself.
    fn acquire(path: &Path, during_convert: bool) -> Result<Self> {
        let id = file_id(path);
        let mut f = files();
        if !during_convert && f.converting.contains(&id) {
            return Err(busy());
        }
        *f.open.entry(id.clone()).or_default() += 1;
        Ok(OpenGuard(id))
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        let mut f = files();
        if let Some(n) = f.open.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                f.open.remove(&self.0);
            }
        }
    }
}

fn busy() -> Error {
    Error::Invalid("Baza jest właśnie szyfrowana lub odszyfrowywana; spróbuj za chwilę".into())
}

/// Registers the key used to open encrypted databases (`None`: encryption off).
pub fn set_key(key: Option<Key>) {
    *KEY.write().unwrap_or_else(|e| e.into_inner()) = key;
}

pub fn current_key() -> Option<Key> {
    *KEY.read().unwrap_or_else(|e| e.into_inner())
}

/// A new random key from the operating system's generator.
pub fn new_key() -> Result<Key> {
    let mut key = [0u8; KEY_LEN];
    getrandom::fill(&mut key).map_err(|e| Error::Invalid(format!("random: {e}")))?;
    Ok(key)
}

pub fn key_to_hex(key: &Key) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn key_from_hex(hex: &str) -> Option<Key> {
    let hex = hex.trim();
    if hex.len() != KEY_LEN * 2 || !hex.is_ascii() {
        return None;
    }
    let mut key = [0u8; KEY_LEN];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(key)
}

/// SQLCipher's syntax for a raw key: the hex string inside `x'…'` (no key derivation needed).
fn raw_key_literal(key: &Key) -> String {
    format!("x'{}'", key_to_hex(key))
}

/// Whether the file at `path` is an encrypted database. A missing or empty file is not.
pub fn is_encrypted_file(path: &Path) -> Result<bool> {
    let mut head = [0u8; 16];
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(Error::Invalid(format!("{}: {e}", path.display()))),
    };
    let mut read = 0;
    while read < head.len() {
        match f.read(&mut head[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) => return Err(Error::Invalid(format!("{}: {e}", path.display()))),
        }
    }
    Ok(read > 0 && head[..read] != PLAIN_HEADER[..read])
}

/// Unlocks `conn` with `key`. Must run before any other statement on the connection.
pub(crate) fn unlock(conn: &Connection, key: &Key) -> Result<()> {
    // The literal holds hex digits only, so it is safe to put in the statement.
    conn.execute_batch(&format!("PRAGMA key = \"{}\";", raw_key_literal(key)))?;
    // A wrong key shows up on the first read ("file is not a database").
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(|_| {
            Error::Invalid(
                "Nie można odszyfrować bazy StormBOX: klucz w Pęku kluczy nie pasuje".into(),
            )
        })
}

/// Opens `path` for [`Store::open`]: plain files as they are, encrypted ones with the key.
pub(crate) fn open_connection(
    path: &Path,
    during_convert: bool,
) -> Result<(Connection, bool, OpenGuard)> {
    let guard = OpenGuard::acquire(path, during_convert)?;
    let encrypted = is_encrypted_file(path)?;
    let conn = Connection::open(path)?;
    if encrypted {
        let key = current_key().ok_or_else(|| {
            Error::Invalid(
                "Baza StormBOX jest zaszyfrowana, a klucza nie ma w Pęku kluczy. Przywróć kopię zapasową.".into(),
            )
        })?;
        unlock(&conn, &key)?;
    }
    Ok((conn, encrypted, guard))
}

/// Copies the open database into a new file at `dest`, encrypted with `key` or plain (`None`).
/// The copy has the same schema version, so it opens without migrations.
pub(crate) fn export(conn: &Connection, dest: &Path, key: Option<&Key>) -> Result<()> {
    export_keyed(conn, dest, &key.map(raw_key_literal).unwrap_or_default())
}

/// Like [`export`], but encrypted with a password the user typed. SQLCipher derives the key from
/// it (PBKDF2-HMAC-SHA512 with a random salt kept in the file), so the copy opens on any computer
/// that knows the password, unlike the device key in the Keychain.
pub(crate) fn export_with_password(conn: &Connection, dest: &Path, password: &str) -> Result<()> {
    if password.is_empty() {
        return Err(Error::Invalid("Hasło nie może być puste".into()));
    }
    export_keyed(conn, dest, password)
}

/// `key` is SQLCipher's KEY text: empty for a plain copy, `x'…'` for a raw key, else a password.
fn export_keyed(conn: &Connection, dest: &Path, key: &str) -> Result<()> {
    let target = dest
        .to_str()
        .ok_or_else(|| Error::Invalid("nieobsługiwana ścieżka pliku".into()))?;
    conn.execute(
        "ATTACH DATABASE ?1 AS bm_export KEY ?2",
        params![target, key],
    )?;
    let result = (|| {
        conn.query_row("SELECT sqlcipher_export('bm_export')", [], |_| Ok(()))?;
        let version: i64 = conn.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
        conn.execute_batch(&format!("PRAGMA bm_export.user_version = {version};"))?;
        Ok(())
    })();
    conn.execute_batch("DETACH DATABASE bm_export;")?;
    result
}

/// Unlocks a connection to a file encrypted with [`export_with_password`].
pub(crate) fn unlock_with_password(conn: &Connection, password: &str) -> Result<()> {
    // Bound as a value by rusqlite (quoted), so any character is safe.
    conn.pragma_update(None, "key", password)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(|_| Error::Invalid(WRONG_PASSWORD.into()))
}

/// Writes a plain copy of the password-protected file `src` to the new file `dest`. The source
/// is only read (it is attached to the new database, not opened for writing).
pub(crate) fn decrypt_copy(src: &Path, dest: &Path, password: &str) -> Result<()> {
    let source = src
        .to_str()
        .ok_or_else(|| Error::Invalid("nieobsługiwana ścieżka pliku".into()))?;
    let conn = Connection::open(dest)?;
    conn.execute(
        "ATTACH DATABASE ?1 AS bm_source KEY ?2",
        params![source, password],
    )?;
    let result = (|| {
        conn.query_row("SELECT count(*) FROM bm_source.sqlite_master", [], |_| {
            Ok(())
        })
        .map_err(|_| Error::Invalid(WRONG_PASSWORD.into()))?;
        conn.query_row("SELECT sqlcipher_export('main', 'bm_source')", [], |_| {
            Ok(())
        })?;
        let version: i64 = conn.query_row("PRAGMA bm_source.user_version", [], |r| r.get(0))?;
        conn.execute_batch(&format!("PRAGMA main.user_version = {version};"))?;
        Ok(())
    })();
    conn.execute_batch("DETACH DATABASE bm_source;")?;
    result
}

/// Error text for a wrong backup password (the interface matches on it).
pub const WRONG_PASSWORD: &str = "Nieprawidłowe hasło kopii zapasowej";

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
    for suffix in ["", "-wal", "-shm", "-journal"] {
        remove_if_exists(&with_suffix(path, suffix))?;
    }
    Ok(())
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    std::fs::rename(from, to)
        .map_err(|e| Error::Invalid(format!("{} -> {}: {e}", from.display(), to.display())))
}

/// Moves the database files at `from` (with `-wal`/`-shm`) to `to`.
fn move_db_files(from: &Path, to: &Path) -> Result<()> {
    remove_db_files(to)?;
    for suffix in ["-wal", "-shm"] {
        let f = with_suffix(from, suffix);
        if f.exists() {
            rename(&f, &with_suffix(to, suffix))?;
        }
    }
    rename(from, to)
}

/// Re-writes the database at `path`, which `store` has open, encrypted with `key` (`Some`) or
/// plain (`None`), and reopens `store` on the result. The registered key is updated. On failure
/// the original file is put back and `store` reopened on it. No other connection to `path` may
/// be open (the app holds its sync lock).
pub fn convert(store: &mut Store, path: &Path, key: Option<Key>) -> Result<()> {
    if !store.is_encrypted() && key.is_none() {
        return Ok(());
    }
    let id = file_id(path);
    {
        let mut f = files();
        if f.converting.contains(&id) {
            return Err(busy());
        }
        // Another connection would keep writing to the old file after the swap.
        if f.open.get(&id).copied().unwrap_or(0) > 1 {
            return Err(Error::Invalid(
                "Trwa pobieranie lub wysyłanie poczty; spróbuj ponownie, gdy się skończy".into(),
            ));
        }
        f.converting.insert(id.clone());
    }
    struct Done(PathBuf);
    impl Drop for Done {
        fn drop(&mut self) {
            files().converting.remove(&self.0);
        }
    }
    let _done = Done(id);
    convert_now(store, path, key)
}

fn convert_now(store: &mut Store, path: &Path, key: Option<Key>) -> Result<()> {
    let fresh = with_suffix(path, ".converting");
    let old = with_suffix(path, ".before-convert");
    remove_db_files(&fresh)?;
    if let Err(e) = export(&store.conn, &fresh, key.as_ref()).and_then(|_| check(&fresh, key)) {
        let _ = remove_db_files(&fresh);
        return Err(e);
    }
    let previous_key = current_key();
    // Close the live connection so its files can be moved.
    drop(std::mem::replace(store, Store::open_in_memory()?));
    let swapped = move_db_files(path, &old).and_then(|_| rename(&fresh, path));
    if let Err(e) = swapped {
        let _ = remove_db_files(&fresh);
        if !path.exists() && old.exists() {
            let _ = move_db_files(&old, path);
        }
        *store = Store::open_for_convert(path)?;
        return Err(e);
    }
    set_key(key.or(previous_key));
    match Store::open_for_convert(path) {
        Ok(s) => {
            *store = s;
            if key.is_none() {
                set_key(None);
            }
            // The old copy is no longer needed. (Deleting a file does not wipe the disk blocks.)
            // The conversion is done either way: a leftover file must not report a failure, or
            // the caller would throw away the key of a database that is already encrypted.
            let _ = remove_db_files(&old);
            Ok(())
        }
        Err(e) => {
            set_key(previous_key);
            let _ = remove_db_files(path);
            move_db_files(&old, path)?;
            *store = Store::open_for_convert(path)?;
            Err(e)
        }
    }
}

/// Opens the converted copy on its own to make sure it is readable before it replaces the live one.
fn check(path: &Path, key: Option<Key>) -> Result<()> {
    let conn = Connection::open(path)?;
    if let Some(key) = key {
        unlock(&conn, &key)?;
    }
    let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if ok != "ok" || version != SCHEMA_VERSION {
        return Err(Error::Invalid(
            "kopia bazy po konwersji jest niepoprawna".into(),
        ));
    }
    Ok(())
}

/// Serialises tests that change the process-wide key.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{DemoServer, ALL_MAIL, DEMO_ACCOUNT};
    use crate::sync::sync_folder;

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "batmail-crypt-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn demo_store(path: &Path) -> Store {
        let mut store = Store::open(path).unwrap();
        let account = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, account, ALL_MAIL).unwrap();
        store
    }

    fn count(store: &Store) -> i64 {
        store
            .conn
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn key_hex_round_trip() {
        let key = new_key().unwrap();
        assert_eq!(key_from_hex(&key_to_hex(&key)), Some(key));
        assert_eq!(key_from_hex("zz"), None);
        assert_eq!(key_from_hex(&"g".repeat(64)), None);
    }

    #[test]
    fn encrypts_and_decrypts_in_place() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_key(None);
        let dir = tmp_dir("roundtrip");
        let path = dir.join("batmail.sqlite");
        let mut store = demo_store(&path);
        let messages = count(&store);
        assert!(messages > 0);
        assert!(!store.is_encrypted());
        assert!(!is_encrypted_file(&path).unwrap());

        let key = new_key().unwrap();
        convert(&mut store, &path, Some(key)).unwrap();
        assert!(store.is_encrypted());
        assert!(is_encrypted_file(&path).unwrap());
        assert_eq!(count(&store), messages);
        // Full-text search (FTS5 tables) came along.
        let account = store.list_accounts().unwrap()[0].id;
        assert_eq!(
            store
                .list_messages(account, "INBOX", Some("wycen"), 50)
                .unwrap()
                .len(),
            1
        );
        // Neither the subject nor the SQLite header can be read from the file.
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.starts_with(PLAIN_HEADER));
        assert!(!raw.windows(7).any(|w| w == b"Faktura"));
        assert!(!dir.join("batmail.sqlite.before-convert").exists());

        // A second connection (background sync) opens it with the registered key.
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(count(&store), messages);
        // Without the key it cannot be opened.
        set_key(None);
        assert!(Store::open(&path).is_err());
        // With a wrong key neither.
        set_key(Some(new_key().unwrap()));
        assert!(Store::open(&path).is_err());
        set_key(Some(key));

        convert(&mut store, &path, None).unwrap();
        assert!(!store.is_encrypted());
        assert!(!is_encrypted_file(&path).unwrap());
        assert_eq!(current_key(), None);
        assert_eq!(count(&store), messages);
        drop(store);
        assert_eq!(count(&Store::open(&path).unwrap()), messages);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_to_convert_while_another_connection_is_open() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_key(None);
        let dir = tmp_dir("busy");
        let path = dir.join("batmail.sqlite");
        let mut store = demo_store(&path);
        let sync = Store::open(&path).unwrap();
        assert!(convert(&mut store, &path, Some(new_key().unwrap())).is_err());
        assert!(!is_encrypted_file(&path).unwrap());
        drop(sync);
        convert(&mut store, &path, Some(new_key().unwrap())).unwrap();
        convert(&mut store, &path, None).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_empty_files_are_not_encrypted() {
        let dir = tmp_dir("empty");
        assert!(!is_encrypted_file(&dir.join("none.sqlite")).unwrap());
        std::fs::write(dir.join("empty.sqlite"), b"").unwrap();
        assert!(!is_encrypted_file(&dir.join("empty.sqlite")).unwrap());
        std::fs::write(dir.join("junk.sqlite"), b"0123456789abcdef0123").unwrap();
        assert!(is_encrypted_file(&dir.join("junk.sqlite")).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
