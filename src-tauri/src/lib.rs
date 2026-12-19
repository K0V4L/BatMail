use batmail_core::{
    demo::{DemoServer, ALL_MAIL, DEMO_ACCOUNT},
    filters::Filter,
    signatures::{self, ComposeContext, ResolvedSignature, SignatureConfig},
    store::{FilterReport, LabelInfo, MessageRow, Store, StoredMessage},
    sync::sync_folder,
    templates::{self, Expanded, MacroContext},
};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{Manager, State};

struct AppState {
    store: Mutex<Store>,
    account_id: i64,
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
        .run_filters(state.account_id, &filters)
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
        .list_messages(state.account_id, &label, query.as_deref(), 1000)
        .map_err(err)
}

#[tauri::command]
fn list_labels(state: State<AppState>) -> CmdResult<Vec<LabelInfo>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_labels(state.account_id)
        .map_err(err)
}

#[tauri::command]
fn get_message(state: State<AppState>, id: i64) -> CmdResult<Option<StoredMessage>> {
    state
        .store
        .lock()
        .map_err(err)?
        .get_message(state.account_id, id)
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

/// Records a message the user "sent". There is no SMTP yet, so it only lands in the outbox.
#[tauri::command]
fn queue_send(state: State<AppState>, payload_json: String) -> CmdResult<i64> {
    state
        .store
        .lock()
        .map_err(err)?
        .queue_outbox(state.account_id, "send_message", &payload_json)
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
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
                account_id,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            resolve_signature,
            expand_template,
            run_filters,
            list_messages,
            list_labels,
            get_message,
            set_message_seen,
            set_message_starred,
            queue_send,
            outbox
        ])
        .run(tauri::generate_context!())
        .expect("error while running BatMail");
}
