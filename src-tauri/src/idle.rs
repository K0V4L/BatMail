//! New mail at once: one connection per IMAP account waits in the Inbox (IDLE) and tells the
//! window when a message arrives. The window then gets mail the usual way, so nothing is
//! downloaded, marked or changed here.

use crate::{accounts, gmail};
use batmail_core::imap::{Idle, ImapClient, TlsStream};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};
use tauri::{Emitter, Manager};

/// Switched on by the window, which keeps the setting.
static WANTED: AtomicBool = AtomicBool::new(false);

/// How often a waiting connection looks if it should go on.
const TICK: Duration = Duration::from_secs(20);
/// Servers may drop a longer IDLE (RFC 2177 allows 29 minutes, some end earlier).
const RENEW: Duration = Duration::from_secs(9 * 60);
/// A gap between two looks that only a sleeping computer explains.
const ASLEEP: Duration = Duration::from_secs(90);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_secs(30 * 60);

#[tauri::command]
pub fn set_instant_mail(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

#[derive(Clone)]
enum Account {
    Gmail,
    Imap(Box<accounts::MailAccount>),
}

/// Accounts to watch; the key changes with the settings, so a changed account starts again.
fn wanted(dir: &Path) -> HashMap<String, Account> {
    let mut out = HashMap::new();
    if !WANTED.load(Ordering::Relaxed) {
        return out;
    }
    let gm = gmail::status(dir);
    if gm.connected {
        out.insert(format!("gmail {}", gm.email), Account::Gmail);
    }
    for a in accounts::list_settings(dir) {
        if a.incoming == accounts::Incoming::Imap {
            let key = serde_json::to_string(&a).unwrap_or_default();
            out.insert(key, Account::Imap(Box::new(a)));
        }
    }
    out
}

/// Keeps a watcher for every account that should have one.
pub fn start(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut running: HashMap<String, Arc<AtomicBool>> = HashMap::new();
        loop {
            let accounts = wanted(&app.state::<crate::AppState>().data_dir);
            running.retain(|key, stop| {
                let keep = accounts.contains_key(key);
                stop.store(!keep, Ordering::Relaxed);
                keep
            });
            for (key, account) in accounts {
                running.entry(key).or_insert_with(|| {
                    let stop = Arc::new(AtomicBool::new(false));
                    let (app, stopped) = (app.clone(), stop.clone());
                    std::thread::spawn(move || watch(&app, &account, &stopped));
                    stop
                });
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

fn connect(dir: &Path, account: &Account) -> Result<ImapClient<TlsStream>, String> {
    match account {
        Account::Gmail => gmail::open(dir),
        Account::Imap(a) => accounts::open(dir, a),
    }
}

/// Waits before the next connection: longer after each failure in a row.
fn retry_after(failures: u32) -> Duration {
    (FIRST_RETRY * 2u32.saturating_pow(failures.min(10))).min(LAST_RETRY)
}

fn watch(app: &tauri::AppHandle, account: &Account, stop: &AtomicBool) {
    let dir = app.state::<crate::AppState>().data_dir.clone();
    let mut failures = 0;
    // Mail that came while there was no connection is noticed too.
    let mut missed = false;
    while !stop.load(Ordering::Relaxed) {
        let started = SystemTime::now();
        match wait(app, &dir, account, stop, &mut missed) {
            // The server cannot do it: the periodic check is all there is.
            Ok(false) => return,
            Ok(true) => failures = 0,
            Err(_) => {
                // A connection that held for a while was good.
                if started.elapsed().unwrap_or_default() > RENEW {
                    failures = 0;
                }
                missed = true;
                let until = SystemTime::now() + retry_after(failures);
                failures += 1;
                while SystemTime::now() < until && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }
}

/// One connection. `Ok(false)`: the server has no IDLE; `Ok(true)`: told to stop.
fn wait(
    app: &tauri::AppHandle,
    dir: &Path,
    account: &Account,
    stop: &AtomicBool,
    missed: &mut bool,
) -> Result<bool, String> {
    let text = |e: batmail_core::Error| e.to_string();
    let mut client = connect(dir, account)?;
    if !client
        .capabilities()
        .map_err(text)?
        .iter()
        .any(|c| c == "IDLE")
    {
        let _ = client.logout();
        return Ok(false);
    }
    // Read-only: the folder's state stays as it is.
    let (status, _) = client.select_standard("INBOX", false).map_err(text)?;
    client.set_read_timeout(TICK).map_err(text)?;
    if std::mem::take(missed) {
        let _ = app.emit("mail-arrived", ());
    }
    let mut known = status.exists.unwrap_or(0);
    while !stop.load(Ordering::Relaxed) {
        let started = SystemTime::now();
        let mut looked = started;
        let mut slept = false;
        let end = client
            .idle(&mut known, || {
                let now = SystemTime::now();
                slept = now.duration_since(looked).unwrap_or_default() > ASLEEP;
                looked = now;
                !slept
                    && !stop.load(Ordering::Relaxed)
                    && now.duration_since(started).unwrap_or(RENEW) < RENEW
            })
            .map_err(text)?;
        if end == Idle::NewMail || slept {
            let _ = app.emit("mail-arrived", ());
        }
    }
    let _ = client.logout();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_get_rarer_up_to_half_an_hour() {
        let minutes: Vec<_> = (0..9).map(|n| retry_after(n).as_secs() / 60).collect();
        assert_eq!(minutes, [0, 1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(retry_after(u32::MAX), LAST_RETRY);
    }

    #[test]
    fn nothing_is_watched_until_switched_on() {
        assert!(wanted(Path::new("/nonexistent")).is_empty());
    }
}
