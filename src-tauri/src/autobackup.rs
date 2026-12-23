//! Backups made by themselves every few days into a folder the user chose.
//!
//! The settings are kept outside the database and outside backups: a restored file must not
//! decide where copies of the mail are written.

use std::path::{Path, PathBuf};

use batmail_core::backup::{self, Extras};
use serde::{Deserialize, Serialize};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

use crate::{
    access,
    accounts::secret,
    err,
    gmail::{self, write_private},
    unix_now, AppState, CmdResult,
};

/// Name the password is kept under next to the mail account passwords; not an address.
const PASSWORD: &str = "auto-backup";

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Settings {
    folder: Option<PathBuf>,
    /// Days between backups; 0 turns them off.
    days: u32,
    /// Copies kept in the folder.
    keep: usize,
    last_ts: i64,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("auto-backup.json")
}

fn load(dir: &Path) -> Settings {
    std::fs::read(file(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, s: &Settings) -> CmdResult<()> {
    write_private(&file(dir), &serde_json::to_vec(s).map_err(err)?)
}

#[derive(Serialize)]
pub struct Status {
    folder: Option<String>,
    days: u32,
    keep: usize,
    last_ts: i64,
    has_password: bool,
    due: bool,
}

fn is_due(s: &Settings, now: i64) -> bool {
    s.days > 0 && s.folder.is_some() && now - s.last_ts >= i64::from(s.days) * 86_400
}

#[tauri::command]
pub fn auto_backup_status(state: tauri::State<AppState>) -> CmdResult<Status> {
    let s = load(&state.data_dir);
    Ok(Status {
        due: is_due(&s, unix_now()?),
        folder: s.folder.map(|f| f.display().to_string()),
        days: s.days,
        keep: s.keep,
        last_ts: s.last_ts,
        has_password: secret::load(&state.data_dir, PASSWORD).is_some(),
    })
}

/// Asks for the folder; only one chosen in the system dialog is ever written to.
#[tauri::command]
pub async fn auto_backup_folder(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(folder) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let folder = folder.into_path().map_err(err)?;
        let state = app.state::<AppState>();
        let mut s = load(&state.data_dir);
        access::remember(&state.data_dir, &folder.to_string_lossy())?;
        s.folder = Some(folder.clone());
        s.last_ts = 0;
        save(&state.data_dir, &s)?;
        Ok(Some(folder.display().to_string()))
    })
    .await
    .map_err(err)?
}

/// `password`: None keeps the stored one, an empty one removes it.
#[tauri::command]
pub fn auto_backup_save(
    state: tauri::State<AppState>,
    days: u32,
    keep: usize,
    password: Option<String>,
) -> CmdResult<()> {
    let mut s = load(&state.data_dir);
    s.days = days;
    s.keep = keep.clamp(1, 365);
    match password.as_deref() {
        None => {}
        Some("") => secret::delete(&state.data_dir, PASSWORD),
        Some(p) => secret::store(&state.data_dir, PASSWORD, p)?,
    }
    save(&state.data_dir, &s)
}

/// Makes a backup when one is due. `stamp` is the local time for the file name.
#[tauri::command]
pub async fn auto_backup_run(
    app: tauri::AppHandle,
    stamp: String,
    ui_settings: String,
) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = &state.data_dir;
        let mut s = load(dir);
        let now = unix_now()?;
        let Some(folder) = s.folder.clone().filter(|_| is_due(&s, now)) else {
            return Ok(None);
        };
        let _access = access::open(dir, &folder.to_string_lossy())?;
        // A disk that is not connected: creating the folder would hide that.
        if !folder.is_dir() {
            return Err(format!("nie ma folderu {}", folder.display()));
        }
        let path = folder.join(backup::auto_name(&stamp).map_err(err)?);
        let extras = Extras {
            ui_settings,
            account_settings: gmail::backup_settings(dir),
        };
        let version = app.package_info().version.to_string();
        let password = secret::load(dir, PASSWORD);
        {
            let store = state.store.lock().map_err(err)?;
            backup::create(&store, &path, &extras, &version, password.as_deref()).map_err(err)?;
        }
        s.last_ts = now;
        save(dir, &s)?;
        backup::prune_auto(&folder, s.keep).map_err(err)?;
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_after_the_set_number_of_days() {
        let mut s = Settings {
            folder: Some("/x".into()),
            days: 7,
            keep: 3,
            last_ts: 1000,
        };
        assert!(!is_due(&s, 1000 + 7 * 86_400 - 1));
        assert!(is_due(&s, 1000 + 7 * 86_400));
        s.days = 0;
        assert!(!is_due(&s, i64::MAX));
        s.days = 1;
        s.folder = None;
        assert!(!is_due(&s, i64::MAX));
    }
}
