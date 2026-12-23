//! Runs Sorting Office events and carries out their effects: mail (through the account's own
//! SMTP path), files and programs.
//!
//! Files are written only into folders, and only programs are started, that the user picked in a
//! native dialog of this Mac (`sorting-office-approved.json` in the data folder). The list is not
//! part of the filters' JSON or of backups, so a filter set copied or restored from elsewhere
//! cannot write to new places or start anything until the user approves the folder or program.

use crate::{access, err, gmail, AppState, CmdResult};
use base64::{engine::general_purpose::STANDARD, Engine};
use batmail_core::{
    attachments::{safe_filename, unique_name, MAX_ATTACHMENT_BYTES},
    filters::{Action, Category, Filter},
    sorting::{self, PendingEffect, Sender},
    store::Store,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Approved {
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub programs: Vec<String>,
    /// Files that templates may insert (`%Put`, `%Cookie`) or attach (`%AttachFile`).
    #[serde(default)]
    pub files: Vec<String>,
}

fn approved_path(dir: &Path) -> PathBuf {
    dir.join("sorting-office-approved.json")
}

pub fn load_approved(dir: &Path) -> Approved {
    std::fs::read(approved_path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn approve(dir: &Path, list: fn(&mut Approved) -> &mut Vec<String>, item: String) -> CmdResult<()> {
    let mut a = load_approved(dir);
    access::remember(dir, &item)?;
    let items = list(&mut a);
    if !items.contains(&item) {
        items.push(item);
    }
    let json = serde_json::to_vec_pretty(&a).map_err(err)?;
    gmail::write_private(&approved_path(dir), &json)
}

/// Folders and programs the filters may use.
#[tauri::command]
pub fn sorting_approved(state: tauri::State<AppState>) -> Approved {
    load_approved(&state.data_dir)
}

/// Whether "Run program" works. The App Sandbox lets an app start only what is inside it.
#[tauri::command]
pub fn sorting_can_run_programs() -> bool {
    !access::sandboxed()
}

/// Asks for a folder for "Export" or "Save attachments" and approves it.
#[tauri::command]
pub async fn sorting_pick_folder(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(folder) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let folder = folder
            .into_path()
            .map_err(err)?
            .to_string_lossy()
            .into_owned();
        approve(
            &app.state::<AppState>().data_dir,
            |a| &mut a.folders,
            folder.clone(),
        )?;
        Ok(Some(folder))
    })
    .await
    .map_err(err)?
}

/// Asks for a program for "Run program", warns, and approves it only after a second yes.
#[tauri::command]
pub async fn sorting_pick_program(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(file) = app.dialog().file().blocking_pick_file() else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(err)?
            .to_string_lossy()
            .into_owned();
        let yes = app
            .dialog()
            .message(format!(
                "Filtr Sorting Office będzie uruchamiał ten program dla pasujących wiadomości, \
                 przekazując mu ścieżkę pliku .eml z wiadomością:\n\n{path}\n\n\
                 Zezwalaj tylko na programy, którym ufasz."
            ))
            .title("Zezwolić na uruchamianie programu?")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Zezwól".into(),
                "Anuluj".into(),
            ))
            .blocking_show();
        if !yes {
            return Ok(None);
        }
        approve(
            &app.state::<AppState>().data_dir,
            |a| &mut a.programs,
            path.clone(),
        )?;
        Ok(Some(path))
    })
    .await
    .map_err(err)?
}

/// Asks for a file that templates may insert or attach. Templates come with backups and pasted
/// JSON, so without this list one of them could put any file of this Mac into a message.
#[tauri::command]
pub async fn template_pick_file(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(file) = app.dialog().file().blocking_pick_file() else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(err)?
            .to_string_lossy()
            .into_owned();
        approve(
            &app.state::<AppState>().data_dir,
            |a| &mut a.files,
            path.clone(),
        )?;
        Ok(Some(path))
    })
    .await
    .map_err(err)?
}

/// A file for the composer, in the form in which it sends attachments.
#[derive(Debug, Serialize)]
pub struct TemplateFile {
    filename: String,
    content_type: String,
    content_base64: String,
}

/// An approved file, for `%AttachFile`.
#[tauri::command]
pub async fn template_read_file(app: tauri::AppHandle, path: String) -> CmdResult<TemplateFile> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if !load_approved(&state.data_dir).files.contains(&path) {
            return Err("Plik nie jest zatwierdzony".into());
        }
        let _access = access::open(&state.data_dir, &path)?;
        let file = Path::new(&path);
        if file.metadata().map_err(err)?.len() > MAX_ATTACHMENT_BYTES as u64 {
            return Err("Plik jest za duży".into());
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        Ok(TemplateFile {
            filename: name.into_owned(),
            content_type: "application/octet-stream".into(),
            content_base64: STANDARD.encode(std::fs::read(file).map_err(err)?),
        })
    })
    .await
    .map_err(err)?
}

/// Longest text file that a template may insert.
const MAX_TEMPLATE_TEXT: u64 = 256 * 1024;

/// Texts of the approved files that `texts` (a template and the Quick Templates) name.
pub fn template_files<'a>(
    dir: &Path,
    texts: impl Iterator<Item = &'a String> + Clone,
) -> std::collections::BTreeMap<String, String> {
    load_approved(dir)
        .files
        .into_iter()
        .filter(|path| texts.clone().any(|t| t.contains(path.as_str())))
        .filter_map(|path| {
            let _access = access::open(dir, &path).ok()?;
            let meta = Path::new(&path).metadata().ok()?;
            if !meta.is_file() || meta.len() > MAX_TEMPLATE_TEXT {
                return None;
            }
            let text = String::from_utf8(std::fs::read(&path).ok()?).ok()?;
            Some((path, text))
        })
        .collect()
}

/// What an event did, for the status line.
#[derive(Debug, Default, Serialize)]
pub struct EventReport {
    pub processed: u32,
    pub changed: u32,
    pub captured: u32,
    pub sent: u32,
    pub files: u32,
    pub programs: u32,
    pub skipped: u32,
    pub deleted: u32,
    /// Messages for the window to print.
    pub print: Vec<i64>,
    pub errors: Vec<String>,
}

/// Runs the filters of `event` (see `batmail_core::sorting::apply_event`) and their effects.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn filter_event(
    app: tauri::AppHandle,
    filters: Vec<Filter>,
    event: Category,
    ids: Vec<i64>,
    own: Vec<String>,
    forward_template: String,
    tz_offset_minutes: i32,
) -> CmdResult<EventReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        // An opened or answered message may belong to an account other than the one shown.
        let account_id = match ids.first() {
            Some(&id) => crate::message_acc(&state, id)?,
            None => *state.account_id.lock().map_err(err)?,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let run = {
            let mut store = state.store.lock().map_err(err)?;
            let mode = crate::server_mode(&state.data_dir, &store, account_id);
            let run = sorting::apply_event_on(
                &mut store, account_id, &filters, event, &ids, &own, now, mode,
            )
            .map_err(err)?;
            crate::push_in_background(&state.data_dir, &store, account_id);
            run
        };
        let mut report = EventReport {
            processed: run.processed,
            changed: run.changed,
            captured: run.captured,
            skipped: run.skipped,
            ..EventReport::default()
        };
        if run.effects.is_empty() {
            return Ok(report);
        }
        let dir = state.data_dir.clone();
        let store = Store::open(dir.join("batmail.sqlite")).map_err(err)?;
        let account = store
            .list_accounts()
            .map_err(err)?
            .into_iter()
            .find(|a| a.id == account_id)
            .ok_or("Nie znaleziono konta")?;
        let sender = Sender {
            name: &account.display_name,
            email: &account.email,
            offset_minutes: tz_offset_minutes,
            now,
        };
        let approved = load_approved(&dir);
        let mut failed = std::collections::HashSet::new();
        let mut to_delete: Vec<i64> = Vec::new();
        for effect in &run.effects {
            if effect.action == Action::DeleteFromServer {
                // Not when an earlier step (say, saving its attachments) failed.
                if failed.contains(&effect.message_id) {
                    report.skipped += 1;
                } else if !to_delete.contains(&effect.message_id) {
                    to_delete.push(effect.message_id);
                }
                continue;
            }
            let outcome = run_effect(
                &dir,
                &store,
                account_id,
                effect,
                &sender,
                &forward_template,
                &approved,
                &mut report,
            );
            if let Err(e) = outcome {
                failed.insert(effect.message_id);
                report
                    .errors
                    .push(format!("filtr „{}”: {e}", effect.filter_id));
            }
        }
        drop(store);
        match crate::delete_filtered(&state, &to_delete) {
            Ok(n) => report.deleted = n,
            Err(e) => report.errors.push(e),
        }
        Ok(report)
    })
    .await
    .map_err(err)?
}

#[allow(clippy::too_many_arguments)]
fn run_effect(
    dir: &Path,
    store: &Store,
    account_id: i64,
    effect: &PendingEffect,
    sender: &Sender,
    forward_template: &str,
    approved: &Approved,
    report: &mut EventReport,
) -> CmdResult<()> {
    let folder_ok = |folder: &str| -> CmdResult<(PathBuf, access::Access)> {
        if !approved.folders.iter().any(|f| f == folder) {
            return Err(format!(
                "folder „{folder}” nie został zatwierdzony; wybierz go ponownie w edytorze filtrów"
            ));
        }
        let access = access::open(dir, folder)?;
        let path = PathBuf::from(folder);
        if !path.is_dir() {
            return Err(format!("folder „{folder}” nie istnieje"));
        }
        Ok((path, access))
    };
    match &effect.action {
        Action::Forward { .. } | Action::Redirect { .. } | Action::AutoReply { .. } => {
            let draft = sorting::effect_draft(store, account_id, effect, sender, forward_template)
                .map_err(err)?;
            // Filter mail is never signed or encrypted, so no passphrases are needed.
            let no_passphrases = Default::default();
            let result = if crate::accounts::owns(dir, account_id) {
                crate::accounts::send(dir, account_id, draft, &no_passphrases)
            } else {
                gmail::send(dir, account_id, draft, &no_passphrases)
            }?;
            if result.status == "sent" {
                report.sent += 1;
            } else {
                return Err(format!(
                    "wiadomość #{} ma stan {}: {}",
                    result.id, result.status, result.error
                ));
            }
        }
        Action::Export { folder } => {
            let (folder, _access) = folder_ok(folder)?;
            let eml = sorting::message_eml(store, account_id, effect.message_id).map_err(err)?;
            let name = sorting::eml_file_name(store, account_id, effect.message_id).map_err(err)?;
            write_unique(&folder, &name, &eml)?;
            report.files += 1;
        }
        Action::SaveAttachments { folder } => {
            let (folder, _access) = folder_ok(folder)?;
            let files = store
                .message_attachment_files(account_id, effect.message_id)
                .map_err(err)?;
            for (name, data) in files {
                // Marked as downloaded by write_attachment, like every file from mail.
                write_unique(&folder, &safe_filename(&name), &data)?;
                report.files += 1;
            }
        }
        Action::RunProgram { path } => {
            if access::sandboxed() {
                return Err(
                    "ta wersja StormBox (z App Store) nie może uruchamiać programów".into(),
                );
            }
            if !approved.programs.iter().any(|p| p == path) {
                return Err(format!(
                    "program „{path}” nie został zatwierdzony; wybierz go ponownie w edytorze filtrów"
                ));
            }
            if !is_executable(Path::new(path)) {
                return Err(format!(
                    "„{path}” nie jest plikiem wykonywalnym (wybierz program lub skrypt z prawem do uruchamiania, nie pakiet .app)"
                ));
            }
            let tmp = dir.join("sorting-office-messages");
            clean_old(&tmp);
            std::fs::create_dir_all(&tmp).map_err(err)?;
            let eml = sorting::message_eml(store, account_id, effect.message_id).map_err(err)?;
            let file = write_unique(&tmp, &format!("{}.eml", effect.message_id), &eml)?;
            // No shell: the program gets exactly one argument, the path of the message.
            let mut child = std::process::Command::new(path)
                .arg(&file)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(err)?;
            std::thread::spawn(move || child.wait());
            report.programs += 1;
        }
        Action::Print => report.print.push(effect.message_id),
        _ => {}
    }
    Ok(())
}

/// An absolute path to a regular file that may be executed (not a folder such as an .app bundle).
fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !path.is_absolute() || !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

/// Writes a new file, never replacing one: a taken name gets " (2)", " (3)"…
fn write_unique(folder: &Path, name: &str, data: &[u8]) -> CmdResult<PathBuf> {
    let mut taken = std::collections::HashSet::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        for e in entries.flatten() {
            taken.insert(e.file_name().to_string_lossy().to_lowercase());
        }
    }
    let path = folder.join(unique_name(name, &mut taken));
    crate::write_attachment(&path, data)?;
    Ok(path)
}

/// Message files handed to programs are kept for a day.
fn clean_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() > 86_400);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_are_kept_and_files_are_never_replaced() {
        let dir = std::env::temp_dir().join(format!("batmail-so-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_approved(&dir), Approved::default());
        for _ in 0..2 {
            approve(&dir, |a| &mut a.folders, "/tmp/a".into()).unwrap();
        }
        approve(&dir, |a| &mut a.programs, "/usr/bin/true".into()).unwrap();
        let a = load_approved(&dir);
        assert_eq!(a.folders, vec!["/tmp/a"]);
        assert_eq!(a.programs, vec!["/usr/bin/true"]);
        let first = write_unique(&dir, "x.eml", b"1").unwrap();
        let second = write_unique(&dir, "x.eml", b"2").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"1");
        #[cfg(unix)]
        {
            assert!(!is_executable(&first), "a plain file is not a program");
            assert!(!is_executable(&dir), "a folder (.app) is not a program");
            assert!(is_executable(Path::new("/bin/sh")));
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
