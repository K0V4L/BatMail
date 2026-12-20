use batmail_core::{
    demo::{DemoServer, ALL_MAIL, DEMO_ACCOUNT},
    filters::Filter,
    import::{import_into, ImportReport},
    signatures::{self, ComposeContext, ResolvedSignature, SignatureConfig},
    store::{
        AccountInfo, Contact, FilterReport, LabelInfo, MessageRow, SavedContact, Store,
        StoredMessage,
    },
    sync::sync_folder,
    templates::{self, Expanded, MacroContext},
};
mod gmail;

use serde::Serialize;
use std::sync::Mutex;
use tauri::{Manager, State};

struct AppState {
    store: Mutex<Store>,
    /// Account whose mail is shown; switched from the folder tree.
    account_id: Mutex<i64>,
    data_dir: std::path::PathBuf,
}

fn acc(state: &State<AppState>) -> CmdResult<i64> {
    state.account_id.lock().map(|g| *g).map_err(err)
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
fn run_filters(state: State<AppState>, filters: Vec<Filter>) -> CmdResult<FilterReport> {
    state
        .store
        .lock()
        .map_err(err)?
        .run_filters(acc(&state)?, &filters)
        .map_err(err)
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
fn list_contacts(state: State<AppState>) -> CmdResult<Vec<SavedContact>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_contacts(acc(&state)?)
        .map_err(err)
}

#[tauri::command]
fn save_contact(
    state: State<AppState>,
    id: Option<i64>,
    name: String,
    email: String,
    note: String,
) -> CmdResult<SavedContact> {
    state
        .store
        .lock()
        .map_err(err)?
        .save_contact(acc(&state)?, id, &name, &email, &note)
        .map_err(err)
}

#[tauri::command]
fn delete_contact(state: State<AppState>, id: i64) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .delete_contact(acc(&state)?, id)
        .map_err(err)
}

/// Expands `%Macro`s of a message template.
#[tauri::command]
fn expand_template(template: String, context: MacroContext) -> Expanded {
    templates::expand(&template, &context)
}

#[tauri::command]
fn list_messages(
    state: State<AppState>,
    label: String,
    query: Option<String>,
) -> CmdResult<Vec<MessageRow>> {
    let store = state.store.lock().map_err(err)?;
    store
        .list_messages(acc(&state)?, &label, query.as_deref(), 1000)
        .map_err(err)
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
    state
        .store
        .lock()
        .map_err(err)?
        .get_message(acc(&state)?, id)
        .map_err(err)
}

#[tauri::command]
fn set_message_seen(state: State<AppState>, id: i64, seen: bool) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .set_seen(id, seen)
        .map_err(err)
}

#[tauri::command]
fn set_message_starred(state: State<AppState>, id: i64, starred: bool) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .set_message_starred(id, starred)
        .map_err(err)
}

#[tauri::command]
fn set_message_parked(state: State<AppState>, id: i64, parked: bool) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .set_message_parked(id, parked)
        .map_err(err)
}

/// Records a message the user "sent". There is no SMTP yet, so it only lands in the outbox.
#[tauri::command]
fn queue_send(state: State<AppState>, payload_json: String) -> CmdResult<i64> {
    state
        .store
        .lock()
        .map_err(err)?
        .queue_outbox(acc(&state)?, "send_message", &payload_json)
        .map_err(err)
}

#[derive(Serialize)]
struct OutboxEntry {
    id: i64,
    kind: String,
    payload: serde_json::Value,
}

#[tauri::command]
fn outbox(state: State<AppState>) -> CmdResult<Vec<OutboxEntry>> {
    let store = state.store.lock().map_err(err)?;
    let rows = store.outbox().map_err(err)?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, payload)| OutboxEntry {
            id,
            kind,
            payload: serde_json::from_str(&payload).unwrap_or(serde_json::Value::Null),
        })
        .collect())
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

/// Opens the browser login and waits for it, off the UI thread.
#[tauri::command]
async fn gmail_connect(app: tauri::AppHandle) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut own = Store::open(state.data_dir.join("batmail.sqlite")).map_err(err)?;
        gmail::connect(&state.data_dir, &mut own)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn gmail_disconnect(state: State<AppState>) -> CmdResult<()> {
    gmail::disconnect(&state.data_dir)
}

#[tauri::command]
async fn gmail_sync(app: tauri::AppHandle) -> CmdResult<gmail::SyncSummary> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        gmail::sync(&state.data_dir)
    })
    .await
    .map_err(err)?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let mut store = Store::open(dir.join("batmail.sqlite"))?;
            let account_id = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski")?;
            if store.message_count()? == 0 {
                // First run: fill the cache with the demo mailbox through the regular sync path.
                sync_folder(&mut store, &mut DemoServer, account_id, ALL_MAIL)?;
            }
            app.manage(AppState {
                store: Mutex::new(store),
                account_id: Mutex::new(account_id),
                data_dir: dir,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            resolve_signature,
            expand_template,
            run_filters,
            import_mail,
            suggest_contacts,
            list_contacts,
            save_contact,
            delete_contact,
            list_messages,
            list_labels,
            get_message,
            set_message_seen,
            set_message_starred,
            set_message_parked,
            queue_send,
            outbox,
            list_accounts,
            active_account,
            set_active_account,
            gmail_status,
            gmail_save_settings,
            gmail_connect,
            gmail_disconnect,
            gmail_sync
        ])
        .run(tauri::generate_context!())
        .expect("error while running BatMail");
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    #[test]
    fn decodes_labels() {
        assert_eq!(percent_decode("Import"), "Import");
        assert_eq!(percent_decode("Faktury%20%C5%82"), "Faktury ł");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
