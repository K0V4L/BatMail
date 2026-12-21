//! Where the key of the encrypted database is kept: the macOS Keychain (a file readable only by
//! the user on other systems, which BatMail supports for development and tests only).

use batmail_core::dbcrypt::{key_from_hex, key_to_hex, Key};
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

pub fn load(dir: &Path) -> Result<Option<Key>, String> {
    match place::load(dir)? {
        None => Ok(None),
        Some(hex) => key_from_hex(&hex)
            .map(Some)
            .ok_or_else(|| "Klucz bazy w Pęku kluczy jest uszkodzony".to_string()),
    }
}

pub fn delete(dir: &Path) {
    place::delete(dir)
}
