//! POP3 dispatcher (Account menu): what waits on the server, and what to do with each message.

use crate::{accounts, err, AppState, CmdResult};
use batmail_core::pop3::{self, Dispatched, Order, RemoteMessage};
use tauri::Manager;

async fn with_account<T: Send + 'static>(
    app: tauri::AppHandle,
    email: String,
    f: impl FnOnce(&std::path::Path, &accounts::MailAccount) -> Result<T, String> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = &app.state::<AppState>().data_dir;
        let account = accounts::list_settings(dir)
            .into_iter()
            .find(|a| {
                a.email.eq_ignore_ascii_case(&email) && a.incoming == accounts::Incoming::Pop3
            })
            .ok_or("To konto nie używa POP3")?;
        f(dir, &account)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn pop3_list(app: tauri::AppHandle, email: String) -> CmdResult<Vec<RemoteMessage>> {
    with_account(app, email, |dir, a| {
        accounts::with_pop3(dir, a, |store, c, id| pop3::list_remote(store, c, id))
    })
    .await
}

#[tauri::command]
pub async fn pop3_peek(
    app: tauri::AppHandle,
    email: String,
    uidl: String,
) -> CmdResult<Option<String>> {
    with_account(app, email, move |dir, a| {
        accounts::with_pop3(dir, a, |_, c, _| pop3::peek(c, &uidl))
    })
    .await
}

#[tauri::command]
pub async fn pop3_dispatch(
    app: tauri::AppHandle,
    email: String,
    orders: Vec<Order>,
) -> CmdResult<Dispatched> {
    with_account(app, email, move |dir, a| {
        accounts::with_pop3(dir, a, |store, c, id| pop3::dispatch(store, c, id, &orders))
    })
    .await
}
