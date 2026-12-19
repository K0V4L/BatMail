use batmail_core::{
    demo::{DemoServer, ALL_MAIL, DEMO_ACCOUNT},
    signatures::{self, ComposeContext, ResolvedSignature, SignatureConfig},
    store::{Store, StoredMessage, ThreadSummary},
    sync::sync_folder,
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

#[derive(Serialize)]
struct LabelCount {
    label: String,
    count: i64,
}

/// Picks and renders the signature for the message being composed.
#[tauri::command]
fn resolve_signature(
    config: SignatureConfig,
    context: ComposeContext,
) -> CmdResult<ResolvedSignature> {
    signatures::resolve(&config, &context).map_err(err)
}

#[tauri::command]
fn list_threads(
    state: State<AppState>,
    label: String,
    query: Option<String>,
) -> CmdResult<Vec<ThreadSummary>> {
    let store = state.store.lock().map_err(err)?;
    store
        .list_threads(state.account_id, &label, query.as_deref(), 500)
        .map_err(err)
}

#[tauri::command]
fn thread_messages(state: State<AppState>, gm_thrid: i64) -> CmdResult<Vec<StoredMessage>> {
    let store = state.store.lock().map_err(err)?;
    store
        .thread_messages(state.account_id, gm_thrid)
        .map_err(err)
}

#[tauri::command]
fn unread_counts(state: State<AppState>) -> CmdResult<Vec<LabelCount>> {
    let store = state.store.lock().map_err(err)?;
    let counts = store.unread_counts(state.account_id).map_err(err)?;
    Ok(counts
        .into_iter()
        .map(|(label, count)| LabelCount { label, count })
        .collect())
}

#[tauri::command]
fn set_thread_seen(state: State<AppState>, gm_thrid: i64, seen: bool) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .set_thread_seen(state.account_id, gm_thrid, seen)
        .map_err(err)
}

#[tauri::command]
fn set_thread_starred(state: State<AppState>, gm_thrid: i64, starred: bool) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .set_thread_starred(state.account_id, gm_thrid, starred)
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
            list_threads,
            thread_messages,
            unread_counts,
            set_thread_seen,
            set_thread_starred,
            queue_send,
            outbox
        ])
        .run(tauri::generate_context!())
        .expect("error while running BatMail");
}
