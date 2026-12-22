//! Maintenance of the local database (Tools menu); the work is `batmail_core::maintenance`.

use crate::{err, gmail, AppState, CmdResult};
use batmail_core::{
    maintenance::{Check, Freed, Stats},
    store::Store,
};
use tauri::Manager;

/// Runs `f` on the database while no mail is being downloaded.
async fn with_store<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&mut Store) -> batmail_core::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let _sync = gmail::lock_sync()?;
        let mut store = state.store.lock().map_err(err)?;
        f(&mut store).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn maintenance_stats(app: tauri::AppHandle) -> CmdResult<Stats> {
    with_store(app, |s| s.stats()).await
}

#[tauri::command]
pub async fn maintenance_check(app: tauri::AppHandle) -> CmdResult<Check> {
    with_store(app, |s| s.check()).await
}

/// Bytes given back to the disk.
#[tauri::command]
pub async fn maintenance_compact(app: tauri::AppHandle) -> CmdResult<i64> {
    with_store(app, |s| s.compact()).await
}

#[tauri::command]
pub async fn maintenance_duplicates(app: tauri::AppHandle) -> CmdResult<usize> {
    with_store(app, |s| s.trash_duplicates()).await
}

/// Local copies of attachments older than `before`; `run` false only counts them.
#[tauri::command]
pub async fn maintenance_attachments(
    app: tauri::AppHandle,
    before: i64,
    min_bytes: i64,
    run: bool,
) -> CmdResult<Freed> {
    with_store(app, move |s| {
        if run {
            s.free_attachments(before, min_bytes)
        } else {
            s.freeable_attachments(before, min_bytes)
        }
    })
    .await
}
