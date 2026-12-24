use batmail_core::{
    backup::{self, BackupInfo, Extras},
    changes::{check_folder_name, ServerMode},
    dbcrypt,
    demo::{self, DEMO_ACCOUNT},
    filters::Filter,
    finder::{Finder, Found},
    import::{import_into, ImportReport},
    signatures::{self, ComposeContext, ResolvedSignature, SignatureConfig},
    sorting,
    store::{
        AccountInfo, AttachmentList, Contact, FilterReport, LabelInfo, MessageRow, Store,
        StoredMessage, WaitingDelivery,
    },
    templates::{self, Expanded, MacroContext},
};
mod access;
mod accounts;
mod applock;
mod autobackup;
mod books;
mod dbkey;
mod dispatcher;
mod exchange;
mod gmail;
mod idle;
mod maintenance;
mod print;
mod security;
mod sorting_office;
mod system;

use serde::Serialize;
use std::sync::Mutex;
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;

struct AppState {
    store: Mutex<Store>,
    /// Account whose mail is shown; switched from the folder tree.
    account_id: Mutex<i64>,
    data_dir: std::path::PathBuf,
    secrets: security::Secrets,
    /// The backup file the user last chose in the open dialog. Only that file can be inspected
    /// or restored, so the web view cannot point a restore at any other path on the disk.
    picked_backup: Mutex<Option<std::path::PathBuf>>,
    /// Waiting for the application password; `store` is then an empty one in memory.
    locked: std::sync::atomic::AtomicBool,
}

fn acc(state: &State<AppState>) -> CmdResult<i64> {
    state.account_id.lock().map(|g| *g).map_err(err)
}

/// The account a message (or attachment) belongs to. Search results and virtual folders show
/// messages of every account, not only of the one selected in the tree.
fn message_acc(state: &State<AppState>, id: i64) -> CmdResult<i64> {
    let store = state.store.lock().map_err(err)?;
    store.message_account(id).map_err(err)
}

fn attachment_acc(state: &State<AppState>, id: i64) -> CmdResult<i64> {
    let store = state.store.lock().map_err(err)?;
    store.attachment_account(id).map_err(err)
}

/// The account that sends as `email`; when there is none, the one shown, which then refuses.
fn sending_acc(state: &State<AppState>, email: &str) -> CmdResult<i64> {
    let accounts = state
        .store
        .lock()
        .map_err(err)?
        .list_accounts()
        .map_err(err)?;
    match accounts
        .iter()
        .find(|a| a.email.eq_ignore_ascii_case(email))
    {
        Some(a) => Ok(a.id),
        None => acc(state),
    }
}

/// Header values must be ASCII, so the frontend sends the label percent-encoded.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |h: u8| (h as char).to_digit(16);
        let pair = if b[i] == b'%' && i + 2 < b.len() {
            hex(b[i + 1]).zip(hex(b[i + 2]))
        } else {
            None
        };
        match pair {
            Some((h, l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Picks and renders the signature for the message being composed.
#[tauri::command]
fn resolve_signature(
    config: SignatureConfig,
    context: ComposeContext,
) -> CmdResult<ResolvedSignature> {
    signatures::resolve(&config, &context).map_err(err)
}

/// Runs Sorting Office filters over the whole mailbox.
#[tauri::command]
async fn run_filters(app: tauri::AppHandle, filters: Vec<Filter>) -> CmdResult<FilterReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let account_id = acc(&state)?;
        let report = {
            let mut store = state.store.lock().map_err(err)?;
            let mode = server_mode(&state.data_dir, &store, account_id);
            let report = store
                .run_filters_on(account_id, &filters, mode)
                .map_err(err)?;
            push_in_background(&state.data_dir, &store, account_id);
            report
        };
        delete_filtered(&state, &report.to_delete)?;
        Ok(report)
    })
    .await
    .map_err(err)?
}

/// What is wrong with a regular expression of a filter; `None` when it can be used.
#[tauri::command]
fn check_pattern(pattern: String) -> Option<String> {
    batmail_core::filters::pattern(&pattern)
        .err()
        .map(|e| e.to_string())
}

/// Imports an .mbox or .eml file sent as the raw request body (the label comes in the `label` header).
#[tauri::command]
fn import_mail(
    state: State<AppState>,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<ImportReport> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected the file contents as a raw body".into());
    };
    let label = request
        .headers()
        .get("label")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| "Import".to_string());
    let mut store = state.store.lock().map_err(err)?;
    import_into(&mut store, acc(&state)?, data, &label).map_err(err)
}

/// Address-book suggestions for the recipient fields.
#[tauri::command]
fn suggest_contacts(
    state: State<AppState>,
    prefix: String,
    exclude: Vec<String>,
) -> CmdResult<Vec<Contact>> {
    let store = state.store.lock().map_err(err)?;
    store
        .suggest_contacts(acc(&state)?, &prefix, &exclude, 6)
        .map_err(err)
}

#[tauri::command]
fn expand_template(
    state: State<AppState>,
    template: String,
    mut context: MacroContext,
) -> Expanded {
    context.files = sorting_office::template_files(
        &state.data_dir,
        std::iter::once(&template).chain(context.quick_templates.values()),
    );
    templates::expand(&template, &context)
}

#[tauri::command]
fn list_messages(
    state: State<AppState>,
    label: String,
    query: Option<String>,
    view: batmail_core::store::ListView,
    limit: u32,
) -> CmdResult<Vec<MessageRow>> {
    let store = state.store.lock().map_err(err)?;
    store
        .list_messages_view(acc(&state)?, &label, query.as_deref(), view, limit)
        .map_err(err)
}

/// Message Finder, virtual folders and the unified Inbox: messages of every account.
#[tauri::command]
fn find_messages(
    state: State<AppState>,
    finder: Finder,
    query: String,
    view: batmail_core::store::ListView,
    limit: u32,
) -> CmdResult<Vec<MessageRow>> {
    let store = state.store.lock().map_err(err)?;
    store
        .find_messages(&finder, &query, view, limit)
        .map_err(err)
}

#[tauri::command]
fn count_found(state: State<AppState>, finders: Vec<Finder>) -> CmdResult<Vec<Found>> {
    let store = state.store.lock().map_err(err)?;
    finders
        .iter()
        .map(|f| store.count_found(f).map_err(err))
        .collect()
}

/// New mail of every account since the last call, for a notification.
#[tauri::command]
fn take_arrivals(state: State<AppState>) -> CmdResult<batmail_core::arrivals::Arrivals> {
    let mut store = state.store.lock().map_err(err)?;
    store.take_arrivals(unix_now()?).map_err(err)
}

#[tauri::command]
fn show_notification(
    app: tauri::AppHandle,
    title: String,
    body: String,
    sound: bool,
) -> CmdResult<()> {
    system::notify(&app, &title, &body, sound)
}

/// Unread Inbox messages of every account on the Dock icon; `on` false removes the number.
#[tauri::command]
fn update_badge(window: tauri::WebviewWindow, state: State<AppState>, on: bool) -> CmdResult<()> {
    let n = if on {
        state
            .store
            .lock()
            .map_err(err)?
            .inbox_unread()
            .map_err(err)?
    } else {
        0
    };
    window.set_badge_count((n > 0).then_some(n)).map_err(err)
}

#[tauri::command]
fn list_labels(state: State<AppState>) -> CmdResult<Vec<LabelInfo>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_labels(acc(&state)?)
        .map_err(err)
}

#[tauri::command]
fn get_message(state: State<AppState>, id: i64) -> CmdResult<Option<StoredMessage>> {
    let store = state.store.lock().map_err(err)?;
    // A message deleted in the meantime is not an error.
    let Ok(account_id) = store.message_account(id) else {
        return Ok(None);
    };
    store.get_message(account_id, id).map_err(err)
}

/// "Delete locally": moves the message to the local Trash (nothing changes on the server).
#[tauri::command]
fn trash_local_message(state: State<AppState>, id: i64) -> CmdResult<()> {
    let account_id = message_acc(&state, id)?;
    state
        .store
        .lock()
        .map_err(err)?
        .trash_local_message(account_id, id)
        .map_err(err)
}

#[tauri::command]
fn restore_from_trash(state: State<AppState>, id: i64) -> CmdResult<()> {
    let account_id = message_acc(&state, id)?;
    state
        .store
        .lock()
        .map_err(err)?
        .restore_from_trash(account_id, id)
        .map_err(err)
}

/// Deletes for good the local copies of everything in the local Trash.
#[tauri::command]
async fn empty_trash(app: tauri::AppHandle) -> CmdResult<usize> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _sync = gmail::lock_sync()?;
        app.state::<AppState>()
            .store
            .lock()
            .map_err(err)?
            .empty_trash(account_id)
            .map_err(err)
    })
    .await
    .map_err(err)?
}

/// Deletes the local copy for good (from Trash); the server is not changed.
#[tauri::command]
async fn delete_local_message(app: tauri::AppHandle, id: i64) -> CmdResult<()> {
    let account_id = message_acc(&app.state::<AppState>(), id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _sync = gmail::lock_sync()?;
        app.state::<AppState>()
            .store
            .lock()
            .map_err(err)?
            .delete_local_message(account_id, id)
            .map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn list_attachments(state: State<AppState>, message_id: i64) -> CmdResult<Option<AttachmentList>> {
    let account_id = message_acc(&state, message_id)?;
    state
        .store
        .lock()
        .map_err(err)?
        .attachments(account_id, message_id)
        .map_err(err)
}

/// Writes a file that came from mail (attachment, message, decrypted part) as a new file.
/// On macOS the file is marked as downloaded (quarantine), so Gatekeeper checks an app or script
/// from a message before it first runs, whichever way the user saved it.
fn write_attachment(path: &std::path::Path, data: &[u8]) -> CmdResult<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "Plik już istnieje; wybierz inną nazwę".to_string()
        } else {
            e.to_string()
        }
    })?;
    file.write_all(data).map_err(err)?;
    drop(file);
    #[cfg(target_os = "macos")]
    system::quarantine(path);
    Ok(())
}

#[tauri::command]
async fn save_attachment(app: tauri::AppHandle, id: i64) -> CmdResult<bool> {
    let state = app.state::<AppState>();
    let account_id = attachment_acc(&state, id)?;
    let (filename, data) = state
        .store
        .lock()
        .map_err(err)?
        .attachment_content(account_id, id)
        .map_err(err)?
        .ok_or("Załącznik jest niedostępny")?;
    let name = batmail_core::attachments::safe_filename(&filename);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app.dialog().file().set_file_name(name).blocking_save_file() else {
            return Ok(false);
        };
        let path = path.into_path().map_err(err)?;
        write_attachment(&path, &data)?;
        Ok(true)
    })
    .await
    .map_err(err)?
}

/// Raw bytes of an attachment for the in-app preview (returned as an ArrayBuffer, not JSON).
#[tauri::command]
fn attachment_bytes(state: State<AppState>, id: i64) -> CmdResult<tauri::ipc::Response> {
    let account_id = attachment_acc(&state, id)?;
    let (_, _, data) = state
        .store
        .lock()
        .map_err(err)?
        .attachment_file(account_id, id)
        .map_err(err)?
        .ok_or("Załącznik jest niedostępny")?;
    Ok(tauri::ipc::Response::new(data))
}

/// Folder for attachments opened in other apps; emptied at every start of StormBox.
fn opened_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("opened-attachments")
}

/// Opens an attachment in the system's default app for its type (double-click in The Bat!).
/// Files that could run code are refused unless the user confirmed the warning.
#[tauri::command]
async fn open_attachment(app: tauri::AppHandle, id: i64, confirmed: bool) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let account_id = attachment_acc(&state, id)?;
    let (filename, content_type, data) = state
        .store
        .lock()
        .map_err(err)?
        .attachment_file(account_id, id)
        .map_err(err)?
        .ok_or("Załącznik jest niedostępny")?;
    if batmail_core::attachments::is_risky(&filename, &content_type) && !confirmed {
        return Err("Ten plik może uruchomić program; potwierdź otwarcie".into());
    }
    let dir = opened_dir(&state.data_dir).join(id.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(err)?;
        let path = dir.join(batmail_core::attachments::safe_filename(&filename));
        write_attachment(&path, &data)?;
        system::open_file(&path)
    })
    .await
    .map_err(err)?
}

/// "Save all": asks for a folder and writes every stored attachment of the message into it,
/// never overwriting a file (a repeated or existing name gets " (2)"). Returns how many were saved.
#[tauri::command]
async fn save_all_attachments(app: tauri::AppHandle, message_id: i64) -> CmdResult<usize> {
    let state = app.state::<AppState>();
    let account_id = message_acc(&state, message_id)?;
    let files = state
        .store
        .lock()
        .map_err(err)?
        .message_attachment_files(account_id, message_id)
        .map_err(err)?;
    if files.is_empty() {
        return Err("Brak załączników do zapisania".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(folder) = app.dialog().file().blocking_pick_folder() else {
            return Ok(0);
        };
        let folder = folder.into_path().map_err(err)?;
        let mut taken = std::collections::HashSet::new();
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for e in entries.flatten() {
                taken.insert(e.file_name().to_string_lossy().to_lowercase());
            }
        }
        for (name, data) in &files {
            let safe = batmail_core::attachments::safe_filename(name);
            let unique = batmail_core::attachments::unique_name(&safe, &mut taken);
            write_attachment(&folder.join(unique), data)?;
        }
        Ok(files.len())
    })
    .await
    .map_err(err)?
}

/// Removes the local copy of an attachment; the message on the server stays as it is.
#[tauri::command]
fn delete_attachment(state: State<AppState>, id: i64) -> CmdResult<()> {
    let account_id = attachment_acc(&state, id)?;
    let removed = state
        .store
        .lock()
        .map_err(err)?
        .delete_attachment_content(account_id, id)
        .map_err(err)?;
    if removed {
        Ok(())
    } else {
        Err("Załącznik jest niedostępny".into())
    }
}

#[tauri::command]
async fn recover_attachments(app: tauri::AppHandle, message_id: i64) -> CmdResult<()> {
    let account_id = message_acc(&app.state::<AppState>(), message_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        gmail::recover_attachments(&state.data_dir, account_id, message_id)
    })
    .await
    .map_err(err)?
}

/// Prints what the page has put in its print area.
#[tauri::command]
fn print_page(window: tauri::WebviewWindow, title: String, direct: bool) -> CmdResult<()> {
    print::print(&window, title, direct).map_err(err)
}

// ---------- message source (F9 in The Bat!) ----------

/// Longest source shown; the rest is mostly base64 of attachments.
const SOURCE_LIMIT: usize = 1024 * 1024;

#[derive(Serialize)]
struct MessageSource {
    text: String,
    /// False: rebuilt from the local copy, because the original could not be read.
    original: bool,
    /// Why the original is missing, when the server was asked and refused.
    reason: String,
    size: usize,
    truncated: bool,
}

/// The message as it came. Its original bytes are stored only for signed or encrypted mail, so the
/// rest is read from the server again (without marking it as read).
#[tauri::command]
async fn message_source(app: tauri::AppHandle, id: i64) -> CmdResult<MessageSource> {
    let account_id = message_acc(&app.state::<AppState>(), id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (stored, location, kind) = {
            let store = state.store.lock().map_err(err)?;
            (
                sorting::original_source(&store, account_id, id).map_err(err)?,
                store.message_location(account_id, id).map_err(err)?,
                server_kind(&state.data_dir, &store, account_id),
            )
        };
        let mut reason = String::new();
        let mut raw = stored;
        if let (None, Some(at), Some(kind)) = (&raw, location, kind) {
            match fetch_original(&state.data_dir, &kind, &at) {
                Ok(found) => raw = found,
                Err(e) => reason = e,
            }
        }
        let original = raw.is_some();
        let bytes = match raw {
            Some(raw) => raw,
            None => {
                let store = state.store.lock().map_err(err)?;
                sorting::message_eml(&store, account_id, id).map_err(err)?
            }
        };
        let shown = &bytes[..bytes.len().min(SOURCE_LIMIT)];
        Ok(MessageSource {
            text: String::from_utf8_lossy(shown).into_owned(),
            original,
            reason,
            size: bytes.len(),
            truncated: shown.len() < bytes.len(),
        })
    })
    .await
    .map_err(err)?
}

/// Reads one message from the server again; `None` when it cannot be found there by its place
/// (POP3 has no such place).
fn fetch_original(
    dir: &std::path::Path,
    kind: &ServerKind,
    at: &batmail_core::changes::Location,
) -> Result<Option<Vec<u8>>, String> {
    use batmail_core::sync::MailServer;
    if at.folder == batmail_core::changes::POP3_FOLDER {
        return Ok(None);
    }
    match kind {
        ServerKind::Gmail { .. } => gmail::with_client(dir, |c| {
            if c.select(&at.folder)?.uidvalidity != at.uidvalidity {
                return Ok(None);
            }
            // The same UID must still be the same message.
            Ok(c.fetch_one(&at.folder, at.uid)?
                .filter(|m| m.meta.gm_msgid == at.gm_msgid)
                .map(|m| m.raw))
        }),
        ServerKind::Other(a) => accounts::with_client(dir, a, |c| {
            if c.select(&at.folder)?.uidvalidity != at.uidvalidity {
                return Ok(None);
            }
            Ok(c.fetch_one(&at.folder, at.uid)?.map(|m| m.raw))
        }),
    }
}

// ---------- changes that go to the server (two-way sync) ----------

/// Where the active account's mail comes from, for sending changes back.
enum ServerKind {
    Gmail { mark_seen_on_server: bool },
    Other(accounts::MailAccount),
}

fn server_kind(dir: &std::path::Path, store: &Store, account_id: i64) -> Option<ServerKind> {
    let email = store
        .list_accounts()
        .ok()?
        .into_iter()
        .find(|a| a.id == account_id)?
        .email;
    let gm = gmail::status(dir);
    if gm.connected && gm.email.eq_ignore_ascii_case(&email) {
        return Some(ServerKind::Gmail {
            mark_seen_on_server: gm.mark_seen_on_server,
        });
    }
    accounts::find(dir, &email).map(ServerKind::Other)
}

/// How label, folder and flag changes of this account are sent.
pub(crate) fn server_mode(dir: &std::path::Path, store: &Store, account_id: i64) -> ServerMode {
    match server_kind(dir, store, account_id) {
        Some(ServerKind::Gmail {
            mark_seen_on_server,
        }) => ServerMode::Gmail {
            keep_read: mark_seen_on_server,
        },
        Some(ServerKind::Other(a)) if a.incoming == accounts::Incoming::Imap => ServerMode::Imap,
        _ => ServerMode::Local,
    }
}

/// Sends queued changes in the background; what fails waits for the next mail check.
pub(crate) fn push_in_background(dir: &std::path::Path, store: &Store, account_id: i64) {
    if store
        .folders_with_changes(account_id)
        .map_or(true, |f| f.is_empty())
    {
        return;
    }
    let Some(kind) = server_kind(dir, store, account_id) else {
        return;
    };
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        if let Err(e) = push_now(&dir, &kind) {
            eprintln!("server change queued for the next mail check: {e}");
        }
    });
}

fn push_now(dir: &std::path::Path, kind: &ServerKind) -> Result<u32, String> {
    match kind {
        ServerKind::Gmail { .. } => gmail::push(dir),
        ServerKind::Other(a) => accounts::push(dir, a),
    }
}

/// Queues flag changes for the server copies and sends them in the background, all in one
/// connection. A server that cannot be reached gets them at the next mail check. POP3 keeps no
/// flags, so they stay local.
fn queue_flags(
    state: &State<AppState>,
    store: &mut Store,
    ids: &[i64],
    action: batmail_core::changes::ChangeAction,
) -> CmdResult<()> {
    for (account_id, ids) in store.by_account(ids).map_err(err)? {
        queue_account_flags(state, store, account_id, &ids, action)?;
    }
    Ok(())
}

fn queue_account_flags(
    state: &State<AppState>,
    store: &mut Store,
    account_id: i64,
    ids: &[i64],
    action: batmail_core::changes::ChangeAction,
) -> CmdResult<()> {
    use batmail_core::changes::{check_action, ChangeAction};
    let Some(kind) = server_kind(&state.data_dir, store, account_id) else {
        return Ok(());
    };
    // With "mark downloaded mail read on Gmail" on, Gmail's copy stays read.
    if action == ChangeAction::Unseen
        && matches!(
            kind,
            ServerKind::Gmail {
                mark_seen_on_server: true
            }
        )
    {
        return Ok(());
    }
    let mut queued = false;
    for &id in ids {
        match store.message_location(account_id, id).map_err(err)? {
            Some(loc) if check_action(&loc, action).is_ok() => {}
            _ => continue,
        }
        queued |= store
            .queue_server_change(account_id, id, action)
            .map_err(err)?;
    }
    if queued {
        push_in_background(&state.data_dir, store, account_id);
    }
    Ok(())
}

/// Moves messages from the folder they are shown in to another one, here at once and on the
/// server in the background. Returns how many were moved.
#[tauri::command]
fn move_messages(
    state: State<AppState>,
    ids: Vec<i64>,
    from: String,
    to: String,
) -> CmdResult<usize> {
    let mut store = state.store.lock().map_err(err)?;
    let mut moved = 0;
    for (account_id, ids) in store.by_account(&ids).map_err(err)? {
        let mode = server_mode(&state.data_dir, &store, account_id);
        for id in ids {
            if store
                .move_message(account_id, id, mode, &from, &to)
                .map_err(err)?
            {
                moved += 1;
            }
        }
        push_in_background(&state.data_dir, &store, account_id);
    }
    Ok(moved)
}

/// Marks everything in a folder as read, here and on the server.
#[tauri::command]
fn mark_folder_read(state: State<AppState>, label: String) -> CmdResult<usize> {
    let account_id = acc(&state)?;
    let mut store = state.store.lock().map_err(err)?;
    let mode = server_mode(&state.data_dir, &store, account_id);
    let n = store
        .mark_label_read(account_id, &label, mode)
        .map_err(err)?;
    push_in_background(&state.data_dir, &store, account_id);
    Ok(n)
}

/// Runs a folder operation on the account's server; `false` when the account has none.
fn on_server(
    dir: &std::path::Path,
    kind: Option<&ServerKind>,
    f: impl FnOnce(
        &mut batmail_core::imap::ImapClient<batmail_core::imap::TlsStream>,
    ) -> batmail_core::Result<()>,
) -> CmdResult<bool> {
    match kind {
        Some(ServerKind::Gmail { .. }) => gmail::with_client(dir, f).map(|()| true),
        Some(ServerKind::Other(a)) if a.incoming == accounts::Incoming::Imap => {
            accounts::with_client(dir, a, f).map(|()| true)
        }
        _ => Ok(false),
    }
}

/// Creates a folder (Gmail: a label).
#[tauri::command]
async fn folder_create(app: tauri::AppHandle, name: String) -> CmdResult<()> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let name = check_folder_name(&name).map_err(err)?;
        let kind = {
            let store = state.store.lock().map_err(err)?;
            let exists = store
                .list_labels(account_id)
                .map_err(err)?
                .iter()
                .any(|l| l.label.to_lowercase() == name.to_lowercase());
            if exists {
                return Err(format!("Folder „{name}” już istnieje"));
            }
            server_kind(&state.data_dir, &store, account_id)
        };
        let remote = on_server(&state.data_dir, kind.as_ref(), |c| c.create_folder(name))?;
        let store = state.store.lock().map_err(err)?;
        store
            .add_known_folder(account_id, name, !remote)
            .map_err(err)
    })
    .await
    .map_err(err)?
}

/// Renames a folder with the folders inside it. Returns the delimiter between folder levels.
#[tauri::command]
async fn folder_rename(app: tauri::AppHandle, label: String, name: String) -> CmdResult<String> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = &state.data_dir;
        check_folder_name(&label).map_err(err)?;
        let name = check_folder_name(&name).map_err(err)?;
        let (kind, pending) = {
            let store = state.store.lock().map_err(err)?;
            let taken = store
                .list_labels(account_id)
                .map_err(err)?
                .iter()
                .any(|l| l.label == name);
            if taken {
                return Err(format!("Folder „{name}” już istnieje"));
            }
            (
                server_kind(dir, &store, account_id),
                !store
                    .folders_with_changes(account_id)
                    .map_err(err)?
                    .is_empty(),
            )
        };
        // Queued changes name folders, so they have to be sent first.
        if let (true, Some(kind)) = (pending, &kind) {
            push_now(dir, kind)?;
        }
        let mut delimiter = "/".to_string();
        let remote = on_server(dir, kind.as_ref(), |c| {
            c.list_folders()?;
            delimiter = c.delimiter().to_string();
            c.rename_folder(&label, name)
        })?;
        let mut store = state.store.lock().map_err(err)?;
        if remote && server_mode(dir, &store, account_id) == ServerMode::Imap {
            store
                .rename_server_folder(account_id, &label, name, &delimiter)
                .map_err(err)?;
        }
        store
            .rename_label(account_id, &label, name, &delimiter)
            .map_err(err)?;
        Ok(delimiter)
    })
    .await
    .map_err(err)?
}

/// Deletes a folder: on Gmail only the label (the messages stay), on other servers only an empty
/// folder, so no mail is lost with it.
#[tauri::command]
async fn folder_delete(app: tauri::AppHandle, label: String) -> CmdResult<()> {
    let account_id = acc(&app.state::<AppState>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        check_folder_name(&label).map_err(err)?;
        let kind = {
            let store = state.store.lock().map_err(err)?;
            server_kind(&state.data_dir, &store, account_id)
        };
        // A label used only in StormBox has nothing to delete on the server.
        on_server(&state.data_dir, kind.as_ref(), |c| {
            if c.list_folders()?.iter().any(|f| f.name == label) {
                c.delete_folder(&label)?;
            }
            Ok(())
        })?;
        let mut store = state.store.lock().map_err(err)?;
        store.remove_label(account_id, &label).map_err(err)
    })
    .await
    .map_err(err)?
}

/// `gmail`, `imap` or `local`: what folders mean in the account now shown.
#[tauri::command]
fn folder_mode(state: State<AppState>) -> CmdResult<&'static str> {
    let account_id = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    Ok(match server_mode(&state.data_dir, &store, account_id) {
        ServerMode::Gmail { .. } => "gmail",
        ServerMode::Imap => "imap",
        ServerMode::Local => "local",
    })
}

#[tauri::command]
fn set_messages_seen(state: State<AppState>, ids: Vec<i64>, seen: bool) -> CmdResult<()> {
    use batmail_core::changes::ChangeAction;
    let mut store = state.store.lock().map_err(err)?;
    for &id in &ids {
        store.set_seen(id, seen).map_err(err)?;
    }
    let action = if seen {
        ChangeAction::Seen
    } else {
        ChangeAction::Unseen
    };
    queue_flags(&state, &mut store, &ids, action)
}

#[tauri::command]
fn set_messages_starred(state: State<AppState>, ids: Vec<i64>, starred: bool) -> CmdResult<()> {
    use batmail_core::changes::ChangeAction;
    let mut store = state.store.lock().map_err(err)?;
    for &id in &ids {
        store.set_message_starred(id, starred).map_err(err)?;
    }
    let action = if starred {
        ChangeAction::Flag
    } else {
        ChangeAction::Unflag
    };
    queue_flags(&state, &mut store, &ids, action)
}

#[derive(Serialize)]
struct ServerDelete {
    /// The server accepted it now; otherwise it is queued for the next mail check.
    done: bool,
    /// Gmail and IMAP move the message to Trash; POP3 deletes it.
    to_trash: bool,
    /// Why it is still queued.
    error: String,
}

/// "Delete from server", only on the user's explicit, confirmed request: the messages go to the
/// server's Trash (in Trash: deleted for good; POP3: DELE). The local copies are removed at once.
#[tauri::command]
async fn delete_messages_on_server(
    app: tauri::AppHandle,
    ids: Vec<i64>,
) -> CmdResult<ServerDelete> {
    tauri::async_runtime::spawn_blocking(move || delete_on_server(&app.state::<AppState>(), &ids))
        .await
        .map_err(err)?
}

fn delete_on_server(state: &AppState, ids: &[i64]) -> CmdResult<ServerDelete> {
    use batmail_core::changes::{ChangeAction, POP3_FOLDER};
    const LOCAL_ONLY: &str =
        "Ta wiadomość nie pochodzi z serwera pocztowego; możesz usunąć ją tylko lokalnie";
    let (kinds, to_trash) = {
        let mut store = state.store.lock().map_err(err)?;
        // All or nothing: a message without a server copy stops the deletion before it starts.
        let mut planned = Vec::with_capacity(ids.len());
        let mut to_trash = true;
        let mut kinds = Vec::new();
        let mine = store.by_account(ids).map_err(err)?;
        for (account_id, _) in &mine {
            kinds.push(server_kind(&state.data_dir, &store, *account_id).ok_or(LOCAL_ONLY)?);
        }
        let each = mine
            .iter()
            .flat_map(|(account_id, ids)| ids.iter().map(move |id| (*account_id, *id)));
        for (account_id, id) in each {
            let loc = store
                .message_location(account_id, id)
                .map_err(err)?
                .ok_or(LOCAL_ONLY)?;
            // Already in Trash (or POP3): this deletes for good.
            let in_trash = store
                .message_has_label(account_id, id, "TRASH")
                .map_err(err)?;
            let action = if loc.folder == POP3_FOLDER {
                ChangeAction::Delete
            } else {
                ChangeAction::Trash
            };
            to_trash &= action == ChangeAction::Trash && !in_trash;
            planned.push((account_id, id, action));
        }
        for (account_id, id, action) in planned {
            store
                .queue_server_change(account_id, id, action)
                .map_err(err)?;
            store.delete_local_message(account_id, id).map_err(err)?;
        }
        (kinds, to_trash)
    };
    let errors: Vec<String> = kinds
        .iter()
        .filter_map(|kind| push_now(&state.data_dir, kind).err())
        .collect();
    Ok(ServerDelete {
        done: errors.is_empty(),
        to_trash,
        error: errors.join("; "),
    })
}

/// "Delete from server" of a filter. Messages without a server copy are left alone, and so are
/// those already in a Trash: deleting them again would be for good. Returns how many went.
pub(crate) fn delete_filtered(state: &AppState, ids: &[i64]) -> CmdResult<u32> {
    let wanted: Vec<i64> = {
        let store = state.store.lock().map_err(err)?;
        let mut wanted = Vec::new();
        for (account_id, ids) in store.by_account(ids).map_err(err)? {
            if server_kind(&state.data_dir, &store, account_id).is_none() {
                continue;
            }
            for id in ids {
                let on_server = store.message_location(account_id, id).map_err(err)?;
                if on_server.is_some() && !store.in_trash(account_id, id).map_err(err)? {
                    wanted.push(id);
                }
            }
        }
        wanted
    };
    if wanted.is_empty() {
        return Ok(0);
    }
    let done = delete_on_server(state, &wanted)?;
    // Queued changes go out with the next mail check, so a lost connection is not a failure.
    if !done.error.is_empty() {
        eprintln!("batmail: filter delete: {}", done.error);
    }
    Ok(wanted.len() as u32)
}

#[tauri::command]
fn set_messages_parked(state: State<AppState>, ids: Vec<i64>, parked: bool) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    for id in ids {
        store.set_message_parked(id, parked).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn list_notes(state: State<AppState>) -> CmdResult<Vec<batmail_core::notes::Note>> {
    state.store.lock().map_err(err)?.list_notes().map_err(err)
}

#[tauri::command]
fn save_note(state: State<AppState>, id: Option<i64>, body: String) -> CmdResult<i64> {
    applock::ensure_open(&state)?;
    let store = state.store.lock().map_err(err)?;
    store.save_note(id, &body).map_err(err)
}

#[tauri::command]
fn delete_note(state: State<AppState>, id: i64) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.delete_note(id).map_err(err)
}

#[tauri::command]
fn list_drafts(state: State<AppState>) -> CmdResult<Vec<batmail_core::drafts::DraftRow>> {
    let store = state.store.lock().map_err(err)?;
    store.list_drafts(acc(&state)?).map_err(err)
}

/// `files_json` is left out when the attachments did not change.
#[tauri::command]
fn save_draft(
    state: State<AppState>,
    id: Option<i64>,
    payload_json: String,
    files_json: Option<String>,
) -> CmdResult<i64> {
    let store = state.store.lock().map_err(err)?;
    store
        .save_draft(acc(&state)?, id, &payload_json, files_json.as_deref())
        .map_err(err)
}

#[tauri::command]
fn draft_files(state: State<AppState>, id: i64) -> CmdResult<String> {
    let store = state.store.lock().map_err(err)?;
    store.draft_files(id).map_err(err)
}

#[tauri::command]
fn delete_draft(state: State<AppState>, id: i64) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.delete_draft(id).map_err(err)
}

/// The outbox folder: messages written here that are not known to be sent.
#[tauri::command]
fn outbox(state: State<AppState>) -> CmdResult<Vec<WaitingDelivery>> {
    let store = state.store.lock().map_err(err)?;
    store.waiting_deliveries(acc(&state)?).map_err(err)
}

#[tauri::command]
fn delete_queued(state: State<AppState>, id: i64) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.delete_delivery(acc(&state)?, id).map_err(err)
}

#[tauri::command]
async fn send_gmail(
    app: tauri::AppHandle,
    draft: batmail_core::smtp::Draft,
) -> CmdResult<gmail::DeliveryResult> {
    let account_id = sending_acc(&app.state::<AppState>(), &draft.from_email)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let protected = draft.security.is_some_and(|s| s.active());
        let passphrases = state.secrets.snapshot();
        let result = if accounts::owns(&state.data_dir, account_id) {
            accounts::send(&state.data_dir, account_id, draft, &passphrases)
        } else {
            gmail::send(&state.data_dir, account_id, draft, &passphrases)
        };
        if protected && result.is_ok() {
            state.secrets.used();
        }
        fetch_sent(&app, result)
    })
    .await
    .map_err(err)?
}

/// Name and address the active account sends as.
#[derive(serde::Deserialize)]
struct SendAs {
    name: String,
    email: String,
}

/// Passes a message on unchanged; replies go to its author.
#[tauri::command]
async fn redirect_message(
    app: tauri::AppHandle,
    id: i64,
    to: String,
    sender: SendAs,
) -> CmdResult<gmail::DeliveryResult> {
    let account_id = message_acc(&app.state::<AppState>(), id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let draft = {
            let store = state.store.lock().map_err(err)?;
            let from = sorting::Sender {
                name: &sender.name,
                email: &sender.email,
                offset_minutes: 0,
                now: 0,
            };
            sorting::redirect_draft(&store, account_id, id, &to, &from).map_err(err)?
        };
        let no_passphrases = Default::default();
        let result = if accounts::owns(&state.data_dir, account_id) {
            accounts::send(&state.data_dir, account_id, draft, &no_passphrases)
        } else {
            gmail::send(&state.data_dir, account_id, draft, &no_passphrases)
        };
        fetch_sent(&app, result)
    })
    .await
    .map_err(err)?
}

/// Answers a request for a read receipt: sends it, or (`sender` none) declines. Never automatic.
#[tauri::command]
async fn answer_receipt(
    app: tauri::AppHandle,
    id: i64,
    sender: Option<SendAs>,
    subject: String,
    text: String,
) -> CmdResult<Option<gmail::DeliveryResult>> {
    let account_id = message_acc(&app.state::<AppState>(), id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let asked = {
            let store = state.store.lock().map_err(err)?;
            store.get_message(account_id, id).map_err(err)?
        }
        .filter(|m| !m.receipt_to.is_empty())
        .ok_or("Ta wiadomość nie prosi o potwierdzenie")?;
        let result = match sender {
            None => None,
            Some(from) => {
                let delivery = batmail_core::smtp::prepare_receipt(&batmail_core::smtp::Receipt {
                    from_name: &from.name,
                    from_email: &from.email,
                    to: &asked.receipt_to,
                    subject: &subject,
                    text: &text,
                    message_id: &asked.rfc_message_id,
                })
                .map_err(err)?;
                Some(if accounts::owns(&state.data_dir, account_id) {
                    accounts::send_prepared(&state.data_dir, account_id, delivery)?
                } else {
                    gmail::send_prepared(&state.data_dir, account_id, delivery)?
                })
            }
        };
        // Once it is in the outbox the question is answered, whatever the server says.
        let store = state.store.lock().map_err(err)?;
        store.receipt_answered(account_id, id).map_err(err)?;
        Ok(result)
    })
    .await
    .map_err(err)?
}

#[derive(Serialize, Default)]
struct DueReport {
    sent: u32,
    /// Those not sent, with the reasons.
    failed: u32,
    errors: Vec<String>,
}

/// Seconds between tries of a message whose time has come but which could not be sent.
const RETRY_AFTER: i64 = 300;

/// Sends the messages whose time has come, from every account. Called by the window's clock.
#[tauri::command]
async fn send_due(app: tauri::AppHandle) -> CmdResult<DueReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let now = unix_now()?;
        let due = state
            .store
            .lock()
            .map_err(err)?
            .due_deliveries(now)
            .map_err(err)?;
        let mut report = DueReport::default();
        for (account_id, id) in due {
            let error = match retry_delivery(&app, account_id, id) {
                Ok(r) if r.status == "sent" => {
                    report.sent += 1;
                    continue;
                }
                Ok(r) => r.error,
                Err(e) => e,
            };
            report.failed += 1;
            report.errors.push(error);
            let store = state.store.lock().map_err(err)?;
            store
                .postpone_delivery(id, now + RETRY_AFTER)
                .map_err(err)?;
        }
        Ok(report)
    })
    .await
    .map_err(err)?
}

fn retry_delivery(
    app: &tauri::AppHandle,
    account_id: i64,
    id: i64,
) -> CmdResult<gmail::DeliveryResult> {
    let dir = &app.state::<AppState>().data_dir;
    let result = if accounts::owns(dir, account_id) {
        accounts::retry(dir, account_id, id)
    } else {
        gmail::retry(dir, account_id, id)
    };
    fetch_sent(app, result)
}

/// After a message went out the window gets mail, so its copy shows in Sent at once.
fn fetch_sent(
    app: &tauri::AppHandle,
    result: CmdResult<gmail::DeliveryResult>,
) -> CmdResult<gmail::DeliveryResult> {
    use tauri::Emitter;
    if result.as_ref().is_ok_and(|r| r.status == "sent") {
        let _ = app.emit("mail-arrived", ());
    }
    result
}

fn unix_now() -> CmdResult<i64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(err)
}

/// Opens a message waiting in the outbox for changes: gives back its draft.
#[tauri::command]
fn reopen_queued(state: State<AppState>, id: i64) -> CmdResult<i64> {
    let mut store = state.store.lock().map_err(err)?;
    store.reopen_delivery(id).map_err(err)
}

#[tauri::command]
fn list_reminders(state: State<AppState>) -> CmdResult<Vec<batmail_core::schedule::Reminder>> {
    state.store.lock().map_err(err)?.reminders().map_err(err)
}

/// `due` None removes the reminder.
#[tauri::command]
fn set_reminder(state: State<AppState>, id: i64, due: Option<i64>, note: String) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.set_reminder(id, due, &note).map_err(err)
}

#[tauri::command]
fn reminders_notified(state: State<AppState>) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.reminders_notified(unix_now()?).map_err(err)
}

#[tauri::command]
async fn retry_gmail(app: tauri::AppHandle, id: i64) -> CmdResult<gmail::DeliveryResult> {
    let account_id = {
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(err)?;
        store.delivery_account(id).map_err(err)?
    };
    tauri::async_runtime::spawn_blocking(move || retry_delivery(&app, account_id, id))
        .await
        .map_err(err)?
}

#[tauri::command]
fn list_accounts(state: State<AppState>) -> CmdResult<Vec<AccountInfo>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_accounts()
        .map_err(err)
}

#[tauri::command]
fn active_account(state: State<AppState>) -> CmdResult<i64> {
    acc(&state)
}

#[tauri::command]
fn set_active_account(state: State<AppState>, id: i64) -> CmdResult<()> {
    let known = state
        .store
        .lock()
        .map_err(err)?
        .list_accounts()
        .map_err(err)?
        .iter()
        .any(|a| a.id == id);
    if !known {
        return Err("nie ma takiego konta".into());
    }
    *state.account_id.lock().map_err(err)? = id;
    Ok(())
}

/// Account > Delete account (The Bat!): drops the account's local mail and contacts and its
/// Keychain token. Mail on the server is not touched. Returns the account shown afterwards (0: none).
#[tauri::command]
fn delete_account(state: State<AppState>, id: i64) -> CmdResult<i64> {
    let mut store = state.store.lock().map_err(err)?;
    let account = store
        .list_accounts()
        .map_err(err)?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or("nie ma takiego konta")?;
    if account.email == DEMO_ACCOUNT {
        demo::mark_demo_removed(&store).map_err(err)?;
    } else {
        gmail::forget(&state.data_dir, &account.email)?;
        accounts::forget(&state.data_dir, &account.email)?;
    }
    store.delete_account(id).map_err(err)?;
    let mut active = state.account_id.lock().map_err(err)?;
    if *active == id {
        *active = store
            .list_accounts()
            .map_err(err)?
            .first()
            .map_or(0, |a| a.id);
    }
    Ok(*active)
}

#[tauri::command]
fn gmail_status(state: State<AppState>) -> gmail::GmailStatus {
    gmail::status(&state.data_dir)
}

#[tauri::command]
fn gmail_save_settings(
    state: State<AppState>,
    client_id: String,
    client_secret: String,
    clear_secret: bool,
) -> CmdResult<()> {
    gmail::save_settings(&state.data_dir, &client_id, &client_secret, clear_secret)
}

#[tauri::command]
fn gmail_set_mark_seen(state: State<AppState>, on: bool) -> CmdResult<()> {
    gmail::set_mark_seen_on_server(&state.data_dir, on)
}

/// Opens the browser login and waits for it, off the UI thread.
#[tauri::command]
async fn gmail_connect(app: tauri::AppHandle) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut own = Store::open(db_path(&state.data_dir)).map_err(err)?;
        gmail::connect(&state.data_dir, &mut own)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn gmail_disconnect(state: State<AppState>) -> CmdResult<()> {
    gmail::disconnect(&state.data_dir)
}

/// Tells the window how far an account's first download is.
fn download_progress<'a>(
    app: &'a tauri::AppHandle,
    email: &'a str,
) -> impl FnMut(u32, u32) + use<'a> {
    use tauri::Emitter;
    move |done, total| {
        let _ = app.emit(
            "download-progress",
            serde_json::json!({ "email": email, "done": done, "total": total }),
        );
    }
}

#[tauri::command]
async fn gmail_sync(app: tauri::AppHandle) -> CmdResult<gmail::SyncSummary> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let email = gmail::status(&state.data_dir).email;
        let mut progress = download_progress(&app, &email);
        gmail::sync(&state.data_dir, &mut progress)
    })
    .await
    .map_err(err)?
}

// ---------- other mail accounts (Account > New… in The Bat!) ----------

#[tauri::command]
fn mail_accounts(state: State<AppState>) -> Vec<accounts::AccountView> {
    accounts::list(&state.data_dir)
}

#[tauri::command]
fn mail_account_preset(email: String) -> Option<batmail_core::providers::Preset> {
    batmail_core::providers::preset_for(&email)
}

#[tauri::command]
fn mail_account_save(
    state: State<AppState>,
    account: accounts::MailAccount,
    password: String,
) -> CmdResult<i64> {
    let store = state.store.lock().map_err(err)?;
    accounts::save(&state.data_dir, &store, account, &password)
}

#[tauri::command]
async fn mail_account_test(
    app: tauri::AppHandle,
    account: accounts::MailAccount,
    password: String,
) -> CmdResult<accounts::TestResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        accounts::test(&state.data_dir, account, &password)
    })
    .await
    .map_err(err)?
}

/// "Get new mail" for every account: Gmail when connected, then each other account.
/// One account's failure does not stop the others; each result carries its own error.
#[tauri::command]
async fn sync_all_accounts(app: tauri::AppHandle) -> CmdResult<Vec<accounts::AccountSync>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = &state.data_dir;
        let mut out = Vec::new();
        let gm = gmail::status(dir);
        if gm.connected {
            out.push(
                match gmail::sync(dir, &mut download_progress(&app, &gm.email)) {
                    Ok(r) => accounts::AccountSync {
                        email: gm.email.clone(),
                        added: r.added,
                        refreshed: r.refreshed,
                        skipped: r.skipped,
                        folders: 1,
                        pushed: r.pushed,
                        removed: r.removed,
                        too_big: 0,
                        more: r.more,
                        error: r.push_error.unwrap_or_default(),
                    },
                    Err(error) => accounts::AccountSync {
                        email: gm.email.clone(),
                        error,
                        ..Default::default()
                    },
                },
            );
        }
        for a in accounts::list_settings(dir) {
            out.push(accounts::sync(
                dir,
                &a,
                &mut download_progress(&app, &a.email),
            ));
        }
        Ok(out)
    })
    .await
    .map_err(err)?
}

// ---------- backup (Tools > Backup / Restore in The Bat!) ----------

fn db_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("batmail.sqlite")
}

/// Asks where to save and writes the backup. `None` when the user cancels.
#[tauri::command]
async fn create_backup(
    app: tauri::AppHandle,
    file_name: String,
    ui_settings: String,
    password: Option<String>,
) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter("StormBOX", &[backup::EXTENSION])
            .set_file_name(batmail_core::attachments::safe_filename(&file_name))
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let mut path = path.into_path().map_err(err)?;
        if path.extension().and_then(|e| e.to_str()) != Some(backup::EXTENSION) {
            path.set_extension(backup::EXTENSION);
        }
        let state = app.state::<AppState>();
        let extras = Extras {
            ui_settings,
            account_settings: gmail::backup_settings(&state.data_dir),
        };
        let version = app.package_info().version.to_string();
        let store = state.store.lock().map_err(err)?;
        let password = password.as_deref();
        if access::sandboxed() {
            // The sandbox allows only the chosen file itself, not a temporary one next to it.
            let part = state.data_dir.join("backup.part");
            backup::create_via(&store, &part, &path, &extras, &version, password)
        } else {
            backup::create(&store, &path, &extras, &version, password)
        }
        .map_err(err)?;
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
struct PickedBackup {
    path: String,
    /// `None` for a password-protected backup until [`inspect_backup`] opens it.
    info: Option<BackupInfo>,
    encrypted: bool,
}

/// Lets the user choose a backup and checks it; nothing is restored yet.
#[tauri::command]
async fn pick_backup(app: tauri::AppHandle) -> CmdResult<Option<PickedBackup>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter("StormBOX", &[backup::EXTENSION])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = path.into_path().map_err(err)?;
        *app.state::<AppState>().picked_backup.lock().map_err(err)? = Some(path.clone());
        let encrypted = backup::needs_password(&path).map_err(err)?;
        let info = if encrypted {
            None
        } else {
            Some(backup::inspect(&path, None).map_err(err)?)
        };
        Ok(Some(PickedBackup {
            path: path.display().to_string(),
            info,
            encrypted,
        }))
    })
    .await
    .map_err(err)?
}

/// The backup chosen in the dialog, if `path` names it (see [`AppState::picked_backup`]).
fn picked_backup(state: &AppState, path: &str) -> CmdResult<std::path::PathBuf> {
    let picked = state.picked_backup.lock().map_err(err)?.clone();
    picked
        .filter(|p| p.display().to_string() == path)
        .ok_or_else(|| "Wybierz plik kopii zapasowej ponownie".to_string())
}

/// Opens a password-protected backup with the password and says what it holds.
#[tauri::command]
async fn inspect_backup(
    app: tauri::AppHandle,
    path: String,
    password: String,
) -> CmdResult<BackupInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = picked_backup(&app.state::<AppState>(), &path)?;
        backup::inspect(&path, Some(&password)).map_err(err)
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
struct Restored {
    ui_settings: String,
    previous: Option<String>,
}

/// Replaces the mailbox with the backup; the old database is kept as `.before-restore`.
#[tauri::command]
async fn restore_backup(
    app: tauri::AppHandle,
    path: String,
    password: Option<String>,
) -> CmdResult<Restored> {
    tauri::async_runtime::spawn_blocking(move || {
        // No background sync may have the file open while it is replaced (and re-encrypted).
        let _sync = gmail::lock_sync()?;
        let state = app.state::<AppState>();
        applock::ensure_open(&state)?;
        let path = picked_backup(&state, &path)?;
        let live = db_path(&state.data_dir);
        let staging = state.data_dir.join("batmail.restore.sqlite");
        let (_, extras) =
            backup::prepare_restore(&path, &staging, password.as_deref()).map_err(err)?;
        let mut store = state.store.lock().map_err(err)?;
        let was_encrypted = store.is_encrypted();
        // Close the live database so its WAL is folded back in before the file is moved.
        drop(std::mem::replace(
            &mut *store,
            Store::open_in_memory().map_err(err)?,
        ));
        let swapped = backup::swap_in(&staging, &live);
        *store = Store::open(&live).map_err(err)?;
        let previous = swapped.map_err(err)?;
        // A backup is plain; with encryption on, the restored mailbox is encrypted again.
        if was_encrypted && !store.is_encrypted() {
            if let Some(key) = dbcrypt::current_key() {
                dbcrypt::convert(&mut store, &live, Some(key)).map_err(err)?;
            }
        }
        let accounts = store.list_accounts().map_err(err)?;
        let mut active = state.account_id.lock().map_err(err)?;
        if !accounts.iter().any(|a| a.id == *active) {
            *active = accounts.first().map_or(0, |a| a.id);
        }
        gmail::restore_settings(&state.data_dir, &extras.account_settings)?;
        Ok(Restored {
            ui_settings: extras.ui_settings,
            previous: previous.map(|p| p.display().to_string()),
        })
    })
    .await
    .map_err(err)?
}

/// Image Download Manager: downloads one remote image of an HTML message the user allowed and
/// gives it back as a data: URL (the reader loads nothing from the network itself).
#[tauri::command]
async fn fetch_remote_image(url: String) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        batmail_core::images::fetch_image(&url)
            .map(|img| img.data_url())
            .map_err(err)
    })
    .await
    .map_err(err)?
}

/// Opens an http(s) link in the default browser.
fn open_in_browser(url: &str) -> CmdResult<()> {
    batmail_core::images::check_link(url).map_err(err)?;
    system::open_url(url)
}

/// What happens when something asks to navigate the main window.
#[derive(Debug, PartialEq, Eq)]
enum Navigation {
    /// StormBox's own pages (and the frames it builds itself).
    App,
    /// A web link from a message: opened in the default browser, the window stays.
    Browser,
    /// mailto: goes to the composer.
    Mailto,
    Refuse,
}

/// The origin StormBox is served from. On macOS and Linux that is `tauri://localhost`; only on
/// Windows and Android the app lives at `http://tauri.localhost`. Elsewhere such an address in a
/// message is just a web link: treating it as the app let one click replace the whole window.
const APP_ON_HTTP_LOCALHOST: bool = cfg!(any(windows, target_os = "android"));

fn classify_navigation(url: &tauri::Url) -> Navigation {
    match url.scheme() {
        "tauri" if url.host_str() == Some("localhost") => Navigation::App,
        // about:srcdoc / about:blank (the reader's frames) and blob: (previews) are built by the
        // app; a message cannot link to them (its links are limited to http, https and mailto).
        "about" | "blob" => Navigation::App,
        "http" | "https" if APP_ON_HTTP_LOCALHOST && url.host_str() == Some("tauri.localhost") => {
            Navigation::App
        }
        // `npm run dev` (debug builds only): the Vite server from tauri.conf.json devUrl.
        "http"
            if cfg!(debug_assertions)
                && url.host_str() == Some("localhost")
                && url.port() == Some(1420) =>
        {
            Navigation::App
        }
        "http" | "https" => Navigation::Browser,
        "mailto" => Navigation::Mailto,
        _ => Navigation::Refuse,
    }
}

/// The window only ever shows StormBox itself. A link clicked in a message targets the whole window
/// (`target="_top"`, allowed only on a click); that navigation is stopped here and the link goes
/// to the default browser (http/https) or to the composer (mailto:). Anything else is refused.
fn allow_navigation(app: &tauri::AppHandle, url: &tauri::Url) -> bool {
    use tauri::Emitter;
    match classify_navigation(url) {
        Navigation::App => true,
        Navigation::Browser => {
            let _ = open_in_browser(url.as_str());
            false
        }
        Navigation::Mailto => {
            let _ = app.emit("mailto", url.as_str());
            false
        }
        Navigation::Refuse => false,
    }
}

/// A window that shows only the app itself: links in messages go to the browser.
fn guarded_window<'a>(
    app: &'a tauri::AppHandle,
    config: &'a tauri::utils::config::WindowConfig,
) -> tauri::Result<tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle>> {
    let nav = app.clone();
    Ok(tauri::WebviewWindowBuilder::from_config(app, config)?
        .on_navigation(move |url| allow_navigation(&nav, url))
        .on_new_window(|url, _| {
            // No pop-up windows: web links go to the browser.
            if matches!(url.scheme(), "http" | "https") {
                let _ = open_in_browser(url.as_str());
            }
            tauri::webview::NewWindowResponse::Deny
        }))
}

// ---------- composer windows (src/lib/compose-window.ts) ----------

const COMPOSER: &str = "compose-";

/// Opens a window for the draft, or brings the one it already has to the front.
#[tauri::command]
async fn open_composer(
    app: tauri::AppHandle,
    draft: i64,
    fresh: bool,
    caret: Option<u32>,
) -> CmdResult<()> {
    if focus_composer(app.clone(), draft) {
        return Ok(());
    }
    let caret = caret.map(|c| format!("&caret={c}")).unwrap_or_default();
    let config = tauri::utils::config::WindowConfig {
        label: format!("{COMPOSER}{draft}"),
        url: tauri::WebviewUrl::App(
            format!(
                "index.html?compose={draft}&fresh={}{caret}",
                u8::from(fresh)
            )
            .into(),
        ),
        title: "StormBOX".into(),
        width: 1000.0,
        height: 720.0,
        min_width: Some(640.0),
        min_height: Some(480.0),
        drag_drop_enabled: false,
        ..Default::default()
    };
    guarded_window(&app, &config)
        .and_then(|w| w.build())
        .map_err(err)?;
    Ok(())
}

#[tauri::command]
fn focus_composer(app: tauri::AppHandle, draft: i64) -> bool {
    app.get_webview_window(&format!("{COMPOSER}{draft}"))
        .is_some_and(|w| {
            let _ = w.unminimize();
            w.set_focus().is_ok()
        })
}

#[tauri::command]
fn count_composers(app: tauri::AppHandle) -> usize {
    let windows = app.webview_windows();
    windows.keys().filter(|l| l.starts_with(COMPOSER)).count()
}

/// Composer windows go with the main one; each saves its draft before it closes.
fn close_composers(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
        for (label, w) in window.app_handle().webview_windows() {
            if label.starts_with(COMPOSER) {
                let _ = w.close();
            }
        }
    }
}

#[derive(Serialize)]
struct EncryptionStatus {
    encrypted: bool,
    /// The key is kept in the macOS Keychain (elsewhere: a private file, for development).
    keychain: bool,
}

#[tauri::command]
fn db_encryption_status(state: State<AppState>) -> CmdResult<EncryptionStatus> {
    Ok(EncryptionStatus {
        encrypted: state.store.lock().map_err(err)?.is_encrypted(),
        keychain: dbkey::KEYCHAIN,
    })
}

/// Encrypts the local database with a new key kept in the Keychain, or decrypts it again.
#[tauri::command]
async fn set_db_encryption(app: tauri::AppHandle, on: bool) -> CmdResult<EncryptionStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        // No background sync may have the file open while it is rewritten.
        let _sync = gmail::lock_sync()?;
        let state = app.state::<AppState>();
        applock::ensure_open(&state)?;
        if !on && applock::has_password(&state.data_dir)? {
            return Err("Najpierw wyłącz hasło aplikacji".into());
        }
        let mut store = state.store.lock().map_err(err)?;
        encrypt_store(&state.data_dir, &mut store, on)?;
        Ok(EncryptionStatus {
            encrypted: store.is_encrypted(),
            keychain: dbkey::KEYCHAIN,
        })
    })
    .await
    .map_err(err)?
}

/// The caller holds the sync lock.
fn encrypt_store(dir: &std::path::Path, store: &mut Store, on: bool) -> CmdResult<()> {
    let path = db_path(dir);
    if store.is_encrypted() != on {
        if on {
            let key = dbcrypt::new_key().map_err(err)?;
            // The key is saved (and read back) before anything is encrypted with it.
            dbkey::store(dir, &key)?;
            if let Err(e) = dbcrypt::convert(store, &path, Some(key)) {
                // The key goes only if nothing was encrypted with it.
                if !store.is_encrypted() && !dbcrypt::is_encrypted_file(&path).unwrap_or(true) {
                    dbkey::delete(dir);
                }
                return Err(err(e));
            }
        } else {
            dbcrypt::convert(store, &path, None).map_err(err)?;
            if !dbcrypt::is_encrypted_file(&path).unwrap_or(true) {
                dbkey::delete(dir);
            }
        }
    }
    Ok(())
}

/// Opens the mailbox for this run of the app: the database and the account shown first.
fn open_mailbox(dir: &std::path::Path) -> batmail_core::Result<(Store, i64)> {
    let mut store = Store::open(db_path(dir))?;
    let account_id = demo::startup_account(&mut store, demo_wanted())?;
    store.settle_interrupted_deliveries()?;
    Ok((store, account_id))
}

/// "About StormBOX" in the macOS menu bar.
#[cfg(target_os = "macos")]
const ABOUT_MENU: &str = "about-stormbox";

/// The default macOS menu bar, with "About" opening the app's own window (src/about.ts)
/// instead of the system panel.
#[cfg(target_os = "macos")]
fn app_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem};
    let menu = Menu::default(app)?;
    // The app menu comes first, and the system "About" is its first item.
    if let Some(first) = menu.items()?.first().and_then(|i| i.as_submenu()) {
        let label = format!("About {}", app.package_info().name);
        let about = MenuItem::with_id(app, ABOUT_MENU, label, true, None::<&str>)?;
        first.remove_at(0)?;
        first.insert(&about, 0)?;
    }
    Ok(menu)
}

/// Brings the main window to the front and asks it to show "About".
#[cfg(target_os = "macos")]
fn on_menu(app: &tauri::AppHandle, event: tauri::menu::MenuEvent) {
    use tauri::Emitter;
    if event.id() != ABOUT_MENU {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit_to("main", "show-about", ());
    }
}

/// The demo mailbox is for development builds; `BATMAIL_DEMO=1` or `0` decides otherwise.
fn demo_wanted() -> bool {
    match std::env::var("BATMAIL_DEMO") {
        Ok(v) => v == "1",
        Err(_) => cfg!(debug_assertions),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_notification::init());
    #[cfg(target_os = "macos")]
    let builder = builder.menu(app_menu).on_menu_event(on_menu);
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            // Copies of attachments opened in other apps are only needed while they are open.
            let _ = std::fs::remove_dir_all(opened_dir(&dir));
            // An encrypted database is unlocked with the key from the Keychain.
            let locked = applock::must_ask(&dir)?;
            if !locked && dbcrypt::is_encrypted_file(&db_path(&dir))? {
                let key = dbkey::load(&dir)?.ok_or(
                    "Baza StormBOX jest zaszyfrowana, a klucza nie ma w Pęku kluczy. Przywróć kopię zapasową.",
                )?;
                dbcrypt::set_key(Some(key));
            }
            let (store, account_id) = if locked {
                (Store::open_in_memory()?, 0)
            } else {
                open_mailbox(&dir)?
            };
            app.manage(AppState {
                store: Mutex::new(store),
                account_id: Mutex::new(account_id),
                data_dir: dir,
                secrets: Default::default(),
                picked_backup: Mutex::new(None),
                locked: locked.into(),
            });
            idle::start(app.handle().clone());
            // The main window is built here (not from the config alone) to guard navigation.
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .ok_or("brak konfiguracji okna")?;
            guarded_window(app.handle(), &config)?.build()?;
            Ok(())
        })
        .on_window_event(close_composers)
        .invoke_handler(tauri::generate_handler![
            open_composer,
            focus_composer,
            count_composers,
            resolve_signature,
            expand_template,
            run_filters,
            check_pattern,
            sorting_office::filter_event,
            sorting_office::sorting_approved,
            sorting_office::sorting_can_run_programs,
            sorting_office::sorting_pick_folder,
            sorting_office::sorting_pick_program,
            sorting_office::template_pick_file,
            sorting_office::template_read_file,
            import_mail,
            suggest_contacts,
            books::list_books,
            books::save_book,
            books::delete_book,
            books::transfer_contact,
            books::list_directories,
            books::save_directory,
            books::delete_directory,
            books::search_directory,
            books::suggest_from_directories,
            books::list_contacts,
            books::save_contact,
            books::list_contact_groups,
            books::save_contact_group,
            books::delete_contact_group,
            exchange::import_contacts,
            exchange::export_contacts,
            exchange::export_messages,
            books::delete_contact,
            list_messages,
            take_arrivals,
            show_notification,
            find_messages,
            count_found,
            update_badge,
            list_labels,
            get_message,
            delete_local_message,
            trash_local_message,
            restore_from_trash,
            empty_trash,
            delete_messages_on_server,
            list_attachments,
            save_attachment,
            attachment_bytes,
            open_attachment,
            save_all_attachments,
            delete_attachment,
            recover_attachments,
            set_messages_seen,
            set_messages_starred,
            set_messages_parked,
            move_messages,
            mark_folder_read,
            folder_create,
            folder_rename,
            folder_delete,
            folder_mode,
            list_drafts,
            save_draft,
            draft_files,
            delete_draft,
            outbox,
            delete_queued,
            message_source,
            print_page,
            send_gmail,
            retry_gmail,
            redirect_message,
            answer_receipt,
            list_accounts,
            active_account,
            set_active_account,
            delete_account,
            gmail_status,
            gmail_save_settings,
            gmail_set_mark_seen,
            gmail_connect,
            gmail_disconnect,
            gmail_sync,
            mail_accounts,
            mail_account_preset,
            mail_account_save,
            mail_account_test,
            sync_all_accounts,
            idle::set_instant_mail,
            applock::app_lock_status,
            applock::app_unlock,
            applock::app_start_over,
            applock::app_lock,
            applock::app_password_set,
            applock::app_password_remove,
            dispatcher::pop3_list,
            dispatcher::pop3_peek,
            dispatcher::pop3_dispatch,
            list_notes,
            save_note,
            delete_note,
            maintenance::maintenance_stats,
            maintenance::maintenance_check,
            maintenance::maintenance_compact,
            maintenance::maintenance_duplicates,
            maintenance::maintenance_attachments,
            create_backup,
            autobackup::auto_backup_status,
            autobackup::auto_backup_folder,
            autobackup::auto_backup_save,
            autobackup::auto_backup_run,
            send_due,
            reopen_queued,
            list_reminders,
            set_reminder,
            reminders_notified,
            pick_backup,
            inspect_backup,
            restore_backup,
            security::crypto_list_keys,
            security::crypto_import_pick,
            security::crypto_import_attachment,
            security::crypto_import_text,
            security::crypto_import_pending,
            security::crypto_generate_key,
            security::crypto_delete_key,
            security::crypto_export_key,
            security::crypto_unlock,
            security::crypto_forget_passphrases,
            security::crypto_readiness,
            security::crypto_open_message,
            security::save_decrypted_attachment,
            fetch_remote_image,
            db_encryption_status,
            set_db_encryption
        ])
        .run(tauri::generate_context!())
        .expect("error while running StormBOX");
}

#[cfg(test)]
mod tests {
    use super::{
        classify_navigation, percent_decode, write_attachment, Navigation, APP_ON_HTTP_LOCALHOST,
    };

    /// Audit 2026-12-22: a message link to one of the app's *.localhost names used to navigate
    /// the main window away from StormBox (tests/e2e/audit_navigation_e2e.py shows it live).
    #[test]
    fn message_links_never_take_over_the_window() {
        let nav = |u: &str| classify_navigation(&tauri::Url::parse(u).unwrap());
        assert_eq!(nav("tauri://localhost/"), Navigation::App);
        assert_eq!(nav("tauri://localhost/index.html#x"), Navigation::App);
        assert_eq!(nav("about:srcdoc"), Navigation::App);
        assert_eq!(nav("mailto:a@example.com"), Navigation::Mailto);
        assert_eq!(nav("https://example.com/x"), Navigation::Browser);
        if !APP_ON_HTTP_LOCALHOST {
            for u in [
                "http://tauri.localhost/",
                "https://tauri.localhost/",
                "http://ipc.localhost/",
                "http://asset.localhost/x",
            ] {
                assert_eq!(nav(u), Navigation::Browser, "{u}");
            }
        }
        assert_eq!(nav("http://localhost:8080/"), Navigation::Browser);
        assert_eq!(nav("http://127.0.0.1/"), Navigation::Browser);
        assert_eq!(nav("tauri://evil.example/"), Navigation::Refuse);
        assert_eq!(nav("ipc://localhost/x"), Navigation::Refuse);
        assert_eq!(nav("asset://localhost/etc/passwd"), Navigation::Refuse);
        assert_eq!(nav("file:///etc/passwd"), Navigation::Refuse);
        assert_eq!(nav("javascript:alert(1)"), Navigation::Refuse);
        assert_eq!(nav("data:text/html,hi"), Navigation::Refuse);
    }

    #[test]
    fn decodes_labels() {
        assert_eq!(percent_decode("Import"), "Import");
        assert_eq!(percent_decode("Faktury%20%C5%82"), "Faktury ł");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn saving_never_overwrites_an_existing_file() {
        let dir = std::env::temp_dir().join(format!(
            "batmail-save-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("attachment");
        write_attachment(&path, b"first").unwrap();
        assert!(write_attachment(&path, b"second").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        {
            let link = dir.join("link");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(write_attachment(&link, b"third").is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"first");
            std::fs::remove_file(link).unwrap();
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
