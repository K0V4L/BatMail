//! Export of messages (EML, MBOX, CSV) and import/export of the address book (vCard, CSV, LDIF),
//! plus contact groups. File choice goes through the system dialogs; nothing is written without it.

use super::{acc, err, AppState, CmdResult};
use batmail_core::{
    addressbook::{self, ContactGroup, ContactImportReport, Format},
    attachments::{safe_filename, unique_name},
    export::{self, MessageFormat, Scope},
    store::{ContactInput, SavedContact},
};
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;

/// Contact files bigger than this are refused (a whole Google export is a few MB).
const MAX_CONTACT_FILE: u64 = 64 * 1024 * 1024;

#[derive(Serialize)]
pub struct Exported {
    pub count: usize,
    pub path: String,
}

/// Writes through a temporary file next to the target and renames it, so a failed export never
/// leaves half a file in place of an older one.
fn write_atomically(
    path: &Path,
    fill: impl FnOnce(&mut std::fs::File) -> CmdResult<()>,
) -> CmdResult<()> {
    let tmp = path.with_extension("batmail-tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(err)?;
    let result = fill(&mut file).and_then(|_| file.sync_all().map_err(err));
    drop(file);
    match result {
        Ok(()) => std::fs::rename(&tmp, path).map_err(err),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn with_extension(mut path: PathBuf, ext: &str) -> PathBuf {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
        != Some(ext)
    {
        let name = format!(
            "{}.{ext}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("export")
        );
        path.set_file_name(name);
    }
    path
}

/// Exports messages. EML of more than one message asks for a folder and writes one file per
/// message (never overwriting); everything else asks for one file. `None` when cancelled.
#[tauri::command]
pub async fn export_messages(
    app: tauri::AppHandle,
    scope: Scope,
    format: MessageFormat,
    lang: String,
    file_name: String,
) -> CmdResult<Option<Exported>> {
    let account_id = match &scope {
        // Chosen messages may come from a search over all accounts; one export is one account.
        Scope::Messages { ids } if !ids.is_empty() => {
            crate::message_acc(&app.state::<AppState>(), ids[0])?
        }
        _ => acc(&app.state::<AppState>())?,
    };
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ids = state
            .store
            .lock()
            .map_err(err)?
            .export_ids(account_id, &scope)
            .map_err(err)?;
        if ids.is_empty() {
            return Err("Brak wiadomości do eksportu".to_string());
        }
        // One message at a time, so the database is not held for the whole export.
        let load = |id: i64| {
            state
                .store
                .lock()
                .map_err(|e| batmail_core::Error::Invalid(e.to_string()))?
                .export_message(account_id, id)
        };
        if format == MessageFormat::Eml && ids.len() > 1 {
            let Some(folder) = app.dialog().file().blocking_pick_folder() else {
                return Ok(None);
            };
            let folder = folder.into_path().map_err(err)?;
            let mut taken = std::collections::HashSet::new();
            if let Ok(entries) = std::fs::read_dir(&folder) {
                for e in entries.flatten() {
                    taken.insert(e.file_name().to_string_lossy().to_lowercase());
                }
            }
            let mut count = 0;
            for id in ids {
                let Some(m) = load(id).map_err(err)? else {
                    continue;
                };
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                // Never overwrite: a name taken in the meantime (or differing only in Unicode
                // form on macOS) moves on to the next free one.
                let base = export::eml_file_name(&m);
                let mut f = loop {
                    let name = unique_name(&base, &mut taken);
                    match options.open(folder.join(&name)) {
                        Ok(f) => break f,
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(e.to_string()),
                    }
                };
                f.write_all(&export::to_eml(&m)).map_err(err)?;
                count += 1;
            }
            return Ok(Some(Exported {
                count,
                path: folder.display().to_string(),
            }));
        }
        let ext = match format {
            MessageFormat::Eml => "eml",
            MessageFormat::Mbox => "mbox",
            MessageFormat::Csv => "csv",
        };
        let suggested = if format == MessageFormat::Eml {
            load(ids[0])
                .map_err(err)?
                .map(|m| export::eml_file_name(&m))
                .unwrap_or_else(|| "wiadomosc.eml".into())
        } else {
            safe_filename(&format!("{file_name}.{ext}"))
        };
        let Some(path) = app
            .dialog()
            .file()
            .add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(suggested)
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = with_extension(path.into_path().map_err(err)?, ext);
        let mut count = 0;
        write_atomically(&path, |f| {
            let mut w = std::io::BufWriter::new(f);
            count = export::write_stream(&load, &ids, format, &lang, &mut w).map_err(err)?;
            w.flush().map_err(err)
        })?;
        Ok(Some(Exported {
            count,
            path: path.display().to_string(),
        }))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn save_contact(
    state: State<AppState>,
    id: Option<i64>,
    contact: ContactInput,
) -> CmdResult<SavedContact> {
    state
        .store
        .lock()
        .map_err(err)?
        .save_contact_full(acc(&state)?, id, &contact)
        .map_err(err)
}

#[tauri::command]
pub fn list_contact_groups(state: State<AppState>) -> CmdResult<Vec<ContactGroup>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_groups(acc(&state)?)
        .map_err(err)
}

#[tauri::command]
pub fn save_contact_group(
    state: State<AppState>,
    id: Option<i64>,
    name: String,
    note: String,
    hidden: bool,
    members: Option<Vec<i64>>,
) -> CmdResult<ContactGroup> {
    state
        .store
        .lock()
        .map_err(err)?
        .save_group(acc(&state)?, id, &name, &note, hidden, members.as_deref())
        .map_err(err)
}

#[tauri::command]
pub fn delete_contact_group(state: State<AppState>, id: i64) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .delete_group(acc(&state)?, id)
        .map_err(err)
}

/// Asks for a vCard, CSV or LDIF file and merges it into the address book. `None` when cancelled.
#[tauri::command]
pub async fn import_contacts(app: tauri::AppHandle) -> CmdResult<Option<ContactImportReport>> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter(
                "vCard, CSV, LDIF",
                &["vcf", "vcard", "csv", "tsv", "ldif", "ldi", "txt"],
            )
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = path.into_path().map_err(err)?;
        if std::fs::metadata(&path).map_err(err)?.len() > MAX_CONTACT_FILE {
            return Err("Plik jest zbyt duży (ponad 64 MB)".into());
        }
        let text = addressbook::decode_text(&std::fs::read(&path).map_err(err)?);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let format = Format::detect(name, &text)
            .ok_or("Nie rozpoznano formatu pliku (oczekiwano vCard, CSV lub LDIF)")?;
        let book = addressbook::parse(format, &text);
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(err)?;
        store.import_book(account_id, &book).map(Some).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Asks where to save and writes the address book (or one group). `None` when cancelled.
#[tauri::command]
pub async fn export_contacts(
    app: tauri::AppHandle,
    format: Format,
    group_id: Option<i64>,
    file_name: String,
) -> CmdResult<Option<Exported>> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let book = app
            .state::<AppState>()
            .store
            .lock()
            .map_err(err)?
            .export_book(account_id, group_id)
            .map_err(err)?;
        if book.cards.is_empty() {
            return Err("Brak kontaktów do eksportu".to_string());
        }
        let ext = format.extension();
        let Some(path) = app
            .dialog()
            .file()
            .add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(safe_filename(&format!("{file_name}.{ext}")))
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = with_extension(path.into_path().map_err(err)?, ext);
        let data = addressbook::write(format, &book);
        write_atomically(&path, |f| f.write_all(&data).map_err(err))?;
        Ok(Some(Exported {
            count: book.cards.len(),
            path: path.display().to_string(),
        }))
    })
    .await
    .map_err(err)?
}
