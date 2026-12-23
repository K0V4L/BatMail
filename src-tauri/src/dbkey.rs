//! Where the key of the encrypted database is kept: the macOS Keychain (a file readable only by
//! the user on other systems, which StormBox supports for development and tests only).

use batmail_core::{
    applock,
    dbcrypt::{key_from_hex, key_to_hex, Key},
};
use std::path::Path;

#[cfg(target_os = "macos")]
mod place {
    use std::path::Path;

    const SERVICE: &str = "pl.batmail.app";
    const ACCOUNT: &str = "database-key";

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| format!("Pęk kluczy: {e}"))
    }
    pub fn store(_dir: &Path, hex: &str) -> Result<(), String> {
        entry()?
            .set_password(hex)
            .map_err(|e| format!("Pęk kluczy: {e}"))
    }
    pub fn load(_dir: &Path) -> Result<Option<String>, String> {
        match entry()?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Pęk kluczy: {e}")),
        }
    }
    pub fn delete(_dir: &Path) {
        if let Ok(e) = entry() {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod place {
    use std::path::{Path, PathBuf};

    fn file(dir: &Path) -> PathBuf {
        dir.join("database.key")
    }
    pub fn store(dir: &Path, hex: &str) -> Result<(), String> {
        crate::gmail::write_private(&file(dir), hex.as_bytes())
    }
    pub fn load(dir: &Path) -> Result<Option<String>, String> {
        match std::fs::read_to_string(file(dir)) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn delete(dir: &Path) {
        let _ = std::fs::remove_file(file(dir));
    }
}

/// Where the key lives, for the settings screen.
pub const KEYCHAIN: bool = cfg!(target_os = "macos");

pub fn store(dir: &Path, key: &Key) -> Result<(), String> {
    place::store(dir, &key_to_hex(key))?;
    // Read it back: the database must never be encrypted with a key that was not saved.
    match load(dir)? {
        Some(saved) if saved == *key => Ok(()),
        _ => Err("Nie udało się zapisać klucza bazy w Pęku kluczy".into()),
    }
}

/// The record as it is kept: the key itself, or the key wrapped with the application password.
pub fn stored(dir: &Path) -> Result<Option<String>, String> {
    place::load(dir)
}

/// Keeps the key wrapped with the application password in place of the plain one.
pub fn store_wrapped(dir: &Path, key: &Key, password: &str) -> Result<(), String> {
    let before = place::load(dir)?;
    let wrapped = applock::wrap(key, password).map_err(|e| e.to_string())?;
    let saved = place::store(dir, &wrapped).and_then(|()| place::load(dir));
    // Checked before the only other record of the key is given up.
    let good = saved.as_ref().is_ok_and(|s| {
        s.as_deref()
            .is_some_and(|s| matches!(applock::unwrap(s, password), Ok(Some(k)) if k == *key))
    });
    if good {
        return Ok(());
    }
    if let Some(before) = before {
        place::store(dir, &before)?;
    }
    Err(saved
        .err()
        .unwrap_or_else(|| "Nie udało się zapisać klucza bazy w Pęku kluczy".into()))
}

pub fn load(dir: &Path) -> Result<Option<Key>, String> {
    match place::load(dir)? {
        None => Ok(None),
        Some(s) if applock::is_wrapped(&s) => Err("Baza jest chroniona hasłem aplikacji".into()),
        Some(hex) => key_from_hex(&hex)
            .map(Some)
            .ok_or_else(|| "Klucz bazy w Pęku kluczy jest uszkodzony".to_string()),
    }
}

pub fn delete(dir: &Path) {
    place::delete(dir)
}
