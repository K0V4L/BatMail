//! Application password: asked at start and after locking. Until it is given the database stays
//! closed and its key is not in memory (see `batmail_core::applock`).

use crate::{db_path, dbkey, encrypt_store, err, gmail, idle, open_mailbox, AppState, CmdResult};
use batmail_core::{applock, dbcrypt, store::Store};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};
use tauri::Manager;

const WRONG: &str = "Hasło jest nieprawidłowe";

#[derive(Serialize)]
pub struct LockStatus {
    locked: bool,
    has_password: bool,
}

pub fn has_password(dir: &Path) -> CmdResult<bool> {
    Ok(dbkey::stored(dir)?.is_some_and(|s| applock::is_wrapped(&s)))
}

/// Whether the app starts locked.
pub fn must_ask(dir: &Path) -> CmdResult<bool> {
    Ok(dbcrypt::is_encrypted_file(&db_path(dir)).map_err(err)? && has_password(dir)?)
}

/// Refuses work that would touch the database or its key while the app is locked.
pub fn ensure_open(state: &AppState) -> CmdResult<()> {
    if state.locked.load(Ordering::SeqCst) {
        return Err("StormBOX jest zablokowany".into());
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&AppState) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<AppState>()))
        .await
        .map_err(err)?
}

fn key_for(dir: &Path, password: &str) -> CmdResult<dbcrypt::Key> {
    let stored = dbkey::stored(dir)?.ok_or("Hasło aplikacji nie jest ustawione")?;
    applock::unwrap(&stored, password)
        .map_err(err)?
        .ok_or_else(|| WRONG.into())
}

#[tauri::command]
pub fn app_lock_status(state: tauri::State<AppState>) -> CmdResult<LockStatus> {
    Ok(LockStatus {
        locked: state.locked.load(Ordering::SeqCst),
        has_password: has_password(&state.data_dir)?,
    })
}

#[tauri::command]
pub async fn app_unlock(app: tauri::AppHandle, password: String) -> CmdResult<()> {
    blocking(app, move |state| {
        let mut store = state.store.lock().map_err(err)?;
        if !state.locked.load(Ordering::SeqCst) {
            return Ok(());
        }
        dbcrypt::set_key(Some(key_for(&state.data_dir, &password)?));
        let (opened, account) = open_mailbox(&state.data_dir).map_err(|e| {
            dbcrypt::set_key(None);
            err(e)
        })?;
        *store = opened;
        *state.account_id.lock().map_err(err)? = account;
        state.locked.store(false, Ordering::SeqCst);
        Ok(())
    })
    .await
}

/// Forgotten password: puts the locked database aside, with its wrapped key, and starts with an
/// empty one, in which a backup can be restored. Nothing is deleted.
#[tauri::command]
pub async fn app_start_over(app: tauri::AppHandle) -> CmdResult<String> {
    blocking(app, move |state| {
        let mut store = state.store.lock().map_err(err)?;
        if !state.locked.load(Ordering::SeqCst) {
            return Err("StormBOX nie jest zablokowany".into());
        }
        let dir = &state.data_dir;
        let aside = put_aside(dir)?;
        let (opened, account) = open_mailbox(dir).map_err(err)?;
        *store = opened;
        *state.account_id.lock().map_err(err)? = account;
        state.locked.store(false, Ordering::SeqCst);
        Ok(aside.display().to_string())
    })
    .await
}

fn put_aside(dir: &Path) -> CmdResult<PathBuf> {
    let wrapped = dbkey::stored(dir)?.ok_or("Hasło aplikacji nie jest ustawione")?;
    let live = db_path(dir);
    let named = |base: &Path, end: &str| {
        let mut name = base.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let aside = (1..)
        .map(|n| named(&live, &format!(".locked-{n}")))
        .find(|p| !p.exists())
        .ok_or("Brak wolnej nazwy pliku")?;
    gmail::write_private(&named(&aside, ".key"), wrapped.as_bytes())?;
    // The database file goes last: until then the next start finds it in its place.
    for end in ["-wal", "-shm", ""] {
        let from = named(&live, end);
        if from.exists() {
            std::fs::rename(&from, named(&aside, end)).map_err(err)?;
        }
    }
    dbkey::delete(dir);
    Ok(aside)
}

/// Closes the database and forgets its key. The window reloads into the password screen.
#[tauri::command]
pub async fn app_lock(app: tauri::AppHandle) -> CmdResult<()> {
    if crate::count_composers(app.clone()) > 0 {
        return Err("Najpierw zamknij okna z pisanymi wiadomościami".into());
    }
    blocking(app, |state| {
        if !has_password(&state.data_dir)? {
            return Err("Hasło aplikacji nie jest ustawione".into());
        }
        // Work under way finishes first; it would fail halfway without the key.
        let _gmail = gmail::lock_sync()?;
        let _accounts = crate::accounts::lock_sync();
        let mut store = state.store.lock().map_err(err)?;
        if !store.is_encrypted() {
            return Err("Baza nie jest szyfrowana".into());
        }
        *store = Store::open_in_memory().map_err(err)?;
        dbcrypt::set_key(None);
        state.locked.store(true, Ordering::SeqCst);
        state.secrets.forget_all();
        idle::set_instant_mail(false);
        let _ = std::fs::remove_dir_all(crate::opened_dir(&state.data_dir));
        Ok(())
    })
    .await
}

/// Sets the password (encrypting the database first when it is not) or changes it.
#[tauri::command]
pub async fn app_password_set(
    app: tauri::AppHandle,
    current: String,
    password: String,
) -> CmdResult<()> {
    blocking(app, move |state| {
        ensure_open(state)?;
        let _sync = gmail::lock_sync()?;
        let dir = &state.data_dir;
        let mut store = state.store.lock().map_err(err)?;
        if password.chars().count() < applock::MIN_PASSWORD {
            return Err(format!(
                "Hasło musi mieć co najmniej {} znaków",
                applock::MIN_PASSWORD
            ));
        }
        let key = if has_password(dir)? {
            key_for(dir, &current)?
        } else {
            encrypt_store(dir, &mut store, true)?;
            dbkey::load(dir)?.ok_or("Brak klucza bazy w Pęku kluczy")?
        };
        // The record must hold the key the open database really uses.
        if dbcrypt::current_key() != Some(key) {
            return Err("Klucz w Pęku kluczy nie pasuje do bazy".into());
        }
        dbkey::store_wrapped(dir, &key, &password)
    })
    .await
}

#[tauri::command]
pub async fn app_password_remove(app: tauri::AppHandle, password: String) -> CmdResult<()> {
    blocking(app, move |state| {
        ensure_open(state)?;
        let key = key_for(&state.data_dir, &password)?;
        dbkey::store(&state.data_dir, &key)
    })
    .await
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn a_forgotten_password_deletes_nothing() {
        let dir = std::env::temp_dir().join(format!("batmail-applock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(db_path(&dir), b"database").unwrap();
        let key = [9u8; 32];
        dbkey::store(&dir, &key).unwrap();
        dbkey::store_wrapped(&dir, &key, "bardzo tajne").unwrap();
        assert!(has_password(&dir).unwrap());
        assert!(dbkey::load(&dir).is_err());
        assert_eq!(key_for(&dir, "inne haslo").unwrap_err(), WRONG);

        let aside = put_aside(&dir).unwrap();
        assert_eq!(std::fs::read(&aside).unwrap(), b"database");
        assert!(!db_path(&dir).exists() && dbkey::stored(&dir).unwrap().is_none());
        let mut saved = aside.into_os_string();
        saved.push(".key");
        let wrapped = std::fs::read_to_string(saved).unwrap();
        assert_eq!(
            applock::unwrap(&wrapped, "bardzo tajne").unwrap(),
            Some(key)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
