//! Mail accounts other than Gmail (Account > New… in The Bat!): any IMAP/SMTP server with a
//! login and password. Server settings live in `accounts.json`; the password is kept in the
//! macOS Keychain (elsewhere, during development, in a file readable only by the user).
//! Incoming mail comes over IMAP or POP3. Downloading never deletes anything on the server;
//! changes made here (read, star, deleting) are sent only when the user makes them.

use crate::gmail::{self, write_private, DeliveryResult};
use batmail_core::{
    imap::{self, Security},
    pop3,
    smtp::{self, Draft},
    store::Store,
    sync::{push_folder, sync_folder_resuming, Progress, SyncOptions},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Protocol of the incoming server (`imap_host`/`imap_port` hold its address either way).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Incoming {
    #[default]
    Imap,
    /// Mail is left on the server; only new messages are downloaded.
    Pop3,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MailAccount {
    pub email: String,
    #[serde(default)]
    pub name: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: Security,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: Security,
    /// Login for both servers; usually the address itself.
    pub username: String,
    #[serde(default)]
    pub incoming: Incoming,
    /// POP3: larger messages (in MB) are not downloaded by themselves; 0 is no limit.
    #[serde(default)]
    pub max_mb: u32,
}

#[derive(Serialize)]
pub struct AccountView {
    #[serde(flatten)]
    account: MailAccount,
    has_password: bool,
}

fn path(dir: &Path) -> PathBuf {
    dir.join("accounts.json")
}

fn load(dir: &Path) -> Vec<MailAccount> {
    std::fs::read(path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_all(dir: &Path, list: &[MailAccount]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    write_private(&path(dir), &json)
}

pub fn find(dir: &Path, email: &str) -> Option<MailAccount> {
    load(dir)
        .into_iter()
        .find(|a| a.email.eq_ignore_ascii_case(email))
}

/// Settings of every account, for the mail check.
pub fn list_settings(dir: &Path) -> Vec<MailAccount> {
    load(dir)
}

pub fn list(dir: &Path) -> Vec<AccountView> {
    load(dir)
        .into_iter()
        .map(|account| AccountView {
            has_password: secret::load(dir, &account.email).is_some(),
            account,
        })
        .collect()
}

// ---------- password storage ----------

#[cfg(target_os = "macos")]
pub(crate) mod secret {
    use super::Path;

    const SERVICE: &str = "pl.batmail.app.password";

    fn entry(email: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, &email.to_lowercase()).map_err(|e| format!("Pęk kluczy: {e}"))
    }
    pub fn store(_dir: &Path, email: &str, password: &str) -> Result<(), String> {
        entry(email)?
            .set_password(password)
            .map_err(|e| format!("Pęk kluczy: {e}"))
    }
    pub fn load(_dir: &Path, email: &str) -> Option<String> {
        entry(email).ok()?.get_password().ok()
    }
    pub fn delete(_dir: &Path, email: &str) {
        if let Ok(e) = entry(email) {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) mod secret {
    use super::{write_private, Path};

    fn file(dir: &Path, email: &str) -> std::path::PathBuf {
        let hex: String = email
            .to_lowercase()
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect();
        dir.join("passwords").join(hex)
    }
    pub fn store(dir: &Path, email: &str, password: &str) -> Result<(), String> {
        let f = file(dir, email);
        if let Some(parent) = f.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_private(&f, password.as_bytes())
    }
    pub fn load(dir: &Path, email: &str) -> Option<String> {
        std::fs::read_to_string(file(dir, email))
            .ok()
            .filter(|s| !s.is_empty())
    }
    pub fn delete(dir: &Path, email: &str) {
        let _ = std::fs::remove_file(file(dir, email));
    }
}

// ---------- adding, editing, testing ----------

fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'))
}

/// Trims the fields and checks them; the error names the field in the user's terms.
fn normalized(mut a: MailAccount) -> Result<MailAccount, String> {
    a.email = a.email.trim().to_string();
    a.name = a.name.trim().to_string();
    a.imap_host = a.imap_host.trim().to_ascii_lowercase();
    a.smtp_host = a.smtp_host.trim().to_ascii_lowercase();
    a.username = a.username.trim().to_string();
    let local_ok = a.email.split_once('@').is_some_and(|(l, d)| {
        !l.is_empty() && d.contains('.') && !a.email.contains(char::is_whitespace)
    });
    if !local_ok {
        return Err("Podaj poprawny adres e-mail".into());
    }
    if !valid_host(&a.imap_host) {
        return Err(match a.incoming {
            Incoming::Imap => "Podaj serwer IMAP",
            Incoming::Pop3 => "Podaj serwer POP3",
        }
        .into());
    }
    if !valid_host(&a.smtp_host) {
        return Err("Podaj serwer SMTP".into());
    }
    if a.imap_port == 0 || a.smtp_port == 0 {
        return Err("Port musi być liczbą od 1 do 65535".into());
    }
    if a.username.is_empty() {
        a.username = a.email.clone();
    }
    if a.name.contains(['\r', '\n']) {
        return Err("Nazwa nie może zawierać nowej linii".into());
    }
    Ok(a)
}

/// Adds the account or updates its settings (the address is the key). An empty password keeps
/// the stored one. Returns the local account id, so the tree can show it at once.
pub fn save(
    dir: &Path,
    store: &Store,
    account: MailAccount,
    password: &str,
) -> Result<i64, String> {
    let a = normalized(account)?;
    let gm = gmail::status(dir);
    if !gm.email.is_empty() && gm.email.eq_ignore_ascii_case(&a.email) {
        return Err("To konto jest już połączone jako Gmail".into());
    }
    if password.is_empty() && secret::load(dir, &a.email).is_none() {
        return Err("Podaj hasło".into());
    }
    if !password.is_empty() {
        secret::store(dir, &a.email, password)?;
    }
    let mut all = load(dir);
    match all
        .iter_mut()
        .find(|x| x.email.eq_ignore_ascii_case(&a.email))
    {
        Some(existing) => *existing = a.clone(),
        None => all.push(a.clone()),
    }
    save_all(dir, &all)?;
    store
        .ensure_account(&a.email, &a.name)
        .map_err(|e| e.to_string())
}

fn password_for(dir: &Path, email: &str, typed: &str) -> Result<String, String> {
    if !typed.is_empty() {
        return Ok(typed.to_string());
    }
    secret::load(dir, email).ok_or_else(|| "Podaj hasło".to_string())
}

#[derive(Serialize)]
pub struct TestResult {
    imap_ok: bool,
    imap: String,
    smtp_ok: bool,
    smtp: String,
}

/// "Test connection": logs in to both servers and lists the folders; nothing is downloaded or sent.
pub fn test(dir: &Path, account: MailAccount, password: &str) -> Result<TestResult, String> {
    let a = normalized(account)?;
    let pw = password_for(dir, &a.email, password)?;
    let imap = match a.incoming {
        Incoming::Imap => {
            imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
                .and_then(|mut c| {
                    let folders = c.list_folders()?;
                    let _ = c.logout();
                    Ok(folders.len())
                })
        }
        // POP3 has one mailbox: report how many messages it holds. Nothing is changed.
        Incoming::Pop3 => {
            pop3::connect(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw).and_then(
                |mut c| {
                    let n = c.uidl()?.len();
                    let _ = c.quit();
                    Ok(n)
                },
            )
        }
    };
    let smtp = smtp::password_transport(
        &a.smtp_host,
        a.smtp_port,
        &a.username,
        &pw,
        a.smtp_security.into(),
    )
    .and_then(|t| smtp::test_transport(&t));
    Ok(TestResult {
        imap_ok: imap.is_ok(),
        imap: match imap {
            Ok(n) => n.to_string(),
            Err(e) => e.to_string(),
        },
        smtp_ok: smtp.is_ok(),
        smtp: smtp.err().map(|e| e.to_string()).unwrap_or_default(),
    })
}

/// Forgets the settings and password of a deleted account. Mail on the server stays.
pub fn forget(dir: &Path, email: &str) -> Result<(), String> {
    secret::delete(dir, email);
    let mut all = load(dir);
    let before = all.len();
    all.retain(|a| !a.email.eq_ignore_ascii_case(email));
    if all.len() != before {
        save_all(dir, &all)?;
    }
    Ok(())
}

// ---------- getting mail ----------

#[derive(Serialize, Default)]
pub struct AccountSync {
    pub email: String,
    pub added: u32,
    pub refreshed: u32,
    pub skipped: u32,
    pub folders: u32,
    /// Changes made here (read, star, deleting) that reached the server.
    pub pushed: u32,
    /// Local copies removed because the message was deleted on the server.
    pub removed: u32,
    /// New messages over the account's size limit, left on the server.
    pub too_big: u32,
    /// Older mail of the first download is still missing; the next sync goes on with it.
    pub more: bool,
    /// Empty when everything went well; otherwise the first problem (other folders still synced).
    pub error: String,
}

static SYNC: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn lock_sync() -> std::sync::MutexGuard<'static, ()> {
    SYNC.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pulls new mail from every folder of the account. Messages stay on the server.
pub fn sync(dir: &Path, a: &MailAccount, progress: Progress) -> AccountSync {
    let _guard = lock_sync();
    let mut out = AccountSync {
        email: a.email.clone(),
        ..Default::default()
    };
    if let Err(e) = sync_into(dir, a, &mut out, progress) {
        out.error = e;
    }
    out
}

fn password(dir: &Path, a: &MailAccount) -> Result<String, String> {
    secret::load(dir, &a.email)
        .ok_or_else(|| "Brak hasła w Pęku kluczy; wpisz je w ustawieniach konta".to_string())
}

fn sync_pop3_into(dir: &Path, a: &MailAccount, out: &mut AccountSync) -> Result<(), String> {
    let pw = password(dir, a)?;
    let mut client = pop3::connect(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
        .map_err(|e| e.to_string())?;
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&a.email, &a.name)
        .map_err(|e| e.to_string())?;
    let limit = (a.max_mb > 0).then(|| u64::from(a.max_mb) * 1024 * 1024);
    let r = pop3::sync_pop3(&mut store, &mut client, account, limit).map_err(|e| e.to_string())?;
    out.folders = 1;
    out.added += r.added;
    out.skipped += r.skipped_unparsable;
    out.pushed += r.deleted;
    out.too_big = r.too_big;
    Ok(())
}

fn sync_into(
    dir: &Path,
    a: &MailAccount,
    out: &mut AccountSync,
    progress: Progress,
) -> Result<(), String> {
    if a.incoming == Incoming::Pop3 {
        return sync_pop3_into(dir, a, out);
    }
    let pw = password(dir, a)?;
    let connect = || {
        let mut c =
            imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)?;
        let folders = c.list_folders()?;
        Ok((c, folders))
    };
    let (mut client, mut folders) = connect().map_err(crate::gmail::sync_error)?;
    // What the user waits for first; one broken folder further on does not hold it up.
    folders.sort_by_key(|f| match f.label.as_str() {
        "INBOX" => 0,
        "SENT" => 1,
        _ => 2,
    });
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&a.email, &a.name)
        .map_err(|e| e.to_string())?;
    let labels: Vec<String> = folders.iter().map(|f| f.label.clone()).collect();
    store
        .set_server_folders(account, &labels)
        .map_err(|e| e.to_string())?;
    // New mail of every folder with the newest part of its older mail, then the rest of that for
    // a while. What is left waits for the next check, which looks for new mail first again.
    let older_until = std::time::Instant::now() + crate::gmail::OLDER_MAIL;
    let mut unfinished = Vec::new();
    for only_older in [false, true] {
        let round = match only_older {
            false => folders.iter().collect(),
            true => std::mem::take(&mut unfinished),
        };
        for f in round {
            let now = std::time::Instant::now();
            if only_older && now >= older_until {
                out.more = true;
                break;
            }
            let opts = SyncOptions {
                older_until: Some(if only_older { older_until } else { now }),
                only_older,
                ..SyncOptions::default()
            };
            match sync_folder_resuming(
                &mut store,
                &mut client,
                &mut || connect().map(|(c, _)| c),
                &mut std::thread::sleep,
                account,
                &f.name,
                opts,
                progress,
            ) {
                Ok(r) => {
                    out.folders += u32::from(!only_older);
                    out.added += r.added;
                    out.refreshed += r.refreshed;
                    out.skipped += r.skipped_unparsable;
                    out.pushed += r.pushed;
                    out.removed += r.removed;
                    if r.more && only_older {
                        out.more = true;
                    } else if r.more {
                        unfinished.push(f);
                    }
                    if let Some(e) = r.push_error {
                        if out.error.is_empty() {
                            out.error = format!("{}: {e}", f.name);
                        }
                    }
                }
                Err(e) => {
                    // Reconnecting did not help either: the other folders would only wait as long.
                    let lost = e.is_connection();
                    if out.error.is_empty() {
                        out.error = format!("{}: {}", f.name, crate::gmail::sync_error(e));
                    }
                    if lost {
                        return Ok(());
                    }
                }
            }
        }
    }
    let _ = client.logout();
    Ok(())
}

/// A signed-in connection, for waiting for new mail. Does not take the sync lock.
pub fn open(dir: &Path, a: &MailAccount) -> Result<imap::ImapClient<imap::TlsStream>, String> {
    let pw = password(dir, a)?;
    imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
        .map_err(|e| e.to_string())
}

/// One POP3 session of the dispatcher with the account's database.
pub fn with_pop3<T>(
    dir: &Path,
    a: &MailAccount,
    f: impl FnOnce(&mut Store, &mut pop3::Pop3Client<imap::TlsStream>, i64) -> batmail_core::Result<T>,
) -> Result<T, String> {
    let _guard = lock_sync();
    let pw = password(dir, a)?;
    let mut client = pop3::connect(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
        .map_err(|e| e.to_string())?;
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&a.email, &a.name)
        .map_err(|e| e.to_string())?;
    f(&mut store, &mut client, account).map_err(|e| e.to_string())
}

/// Connects and runs one folder operation (create, rename, delete) for an IMAP account.
pub fn with_client<T>(
    dir: &Path,
    a: &MailAccount,
    f: impl FnOnce(&mut imap::ImapClient<imap::TlsStream>) -> batmail_core::Result<T>,
) -> Result<T, String> {
    let _guard = lock_sync();
    let pw = password(dir, a)?;
    let mut client =
        imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
            .map_err(|e| e.to_string())?;
    let out = f(&mut client).map_err(|e| e.to_string())?;
    let _ = client.logout();
    Ok(out)
}

/// Sends the changes made here right away, without downloading (POP3: one short session, which
/// also fetches new mail). Returns how many reached the server; queued ones wait for the next
/// mail check when the server cannot be reached.
pub fn push(dir: &Path, a: &MailAccount) -> Result<u32, String> {
    if a.incoming == Incoming::Pop3 {
        let mut out = AccountSync::default();
        let _guard = lock_sync();
        sync_pop3_into(dir, a, &mut out)?;
        return Ok(out.pushed);
    }
    let _guard = lock_sync();
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&a.email, &a.name)
        .map_err(|e| e.to_string())?;
    let folders = store
        .folders_with_changes(account)
        .map_err(|e| e.to_string())?;
    if folders.is_empty() {
        return Ok(0);
    }
    let pw = password(dir, a)?;
    let mut client =
        imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, &pw)
            .map_err(|e| e.to_string())?;
    client.list_folders().map_err(|e| e.to_string())?;
    let mut pushed = 0;
    let mut first_error = None;
    for f in folders {
        match push_folder(&mut store, &mut client, account, &f) {
            Ok((n, e)) => {
                pushed += n;
                if let Some(e) = e {
                    first_error.get_or_insert(format!("{f}: {e}"));
                }
            }
            Err(e) => {
                first_error.get_or_insert(format!("{f}: {e}"));
            }
        }
    }
    let _ = client.logout();
    match first_error {
        Some(e) => Err(e),
        None => Ok(pushed),
    }
}

// ---------- sending ----------

pub(crate) fn delivery_context(
    dir: &Path,
    account_id: i64,
) -> Result<Option<(MailAccount, Store)>, String> {
    let store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let Some(info) = store
        .list_accounts()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|x| x.id == account_id)
    else {
        return Ok(None);
    };
    Ok(find(dir, &info.email).map(|a| (a, store)))
}

/// Whether the account shown in the tree is one of these accounts (not Gmail).
pub fn owns(dir: &Path, account_id: i64) -> bool {
    matches!(delivery_context(dir, account_id), Ok(Some(_)))
}

pub fn send(
    dir: &Path,
    account_id: i64,
    draft: Draft,
    passphrases: &batmail_core::crypto::Passphrases,
) -> Result<DeliveryResult, String> {
    let (a, store) = delivery_context(dir, account_id)?.ok_or("Nie znaleziono konta")?;
    if !draft.from_email.eq_ignore_ascii_case(&a.email) {
        return Err("Adres nadawcy musi być adresem wybranego konta".into());
    }
    let keyring = match draft.security.is_some_and(|s| s.active()) {
        true => Some(batmail_core::crypto::Keyring::load(&store).map_err(|e| e.to_string())?),
        false => None,
    };
    let later = draft.later();
    let delivery = smtp::prepare_with(draft, keyring.as_ref().map(|k| (k, passphrases)))
        .map_err(|e| e.to_string())?;
    enqueue(dir, account_id, delivery, later, a, store)
}

/// Sends a message built elsewhere (a read receipt).
pub fn send_prepared(
    dir: &Path,
    account_id: i64,
    delivery: smtp::Delivery,
) -> Result<DeliveryResult, String> {
    let (a, store) = delivery_context(dir, account_id)?.ok_or("Nie znaleziono konta")?;
    if !delivery.from.eq_ignore_ascii_case(&a.email) {
        return Err("Adres nadawcy musi być adresem wybranego konta".into());
    }
    enqueue(dir, account_id, delivery, None, a, store)
}

fn enqueue(
    dir: &Path,
    account_id: i64,
    delivery: smtp::Delivery,
    later: Option<smtp::Later>,
    a: MailAccount,
    mut store: Store,
) -> Result<DeliveryResult, String> {
    let json = serde_json::to_string(&delivery).map_err(|e| e.to_string())?;
    if let Some(later) = later {
        return gmail::schedule(&mut store, account_id, &json, later);
    }
    let id = store
        .queue_delivery(account_id, &json)
        .map_err(|e| e.to_string())?;
    deliver(dir, account_id, id, a, store)
}

pub fn retry(dir: &Path, account_id: i64, id: i64) -> Result<DeliveryResult, String> {
    let (a, store) = delivery_context(dir, account_id)?.ok_or("Nie znaleziono konta")?;
    let (_, status) = store
        .delivery(account_id, id)
        .map_err(|e| e.to_string())?
        .ok_or("Nie znaleziono wiadomości w kolejce")?;
    if status == "failed" {
        store
            .retry_rejected_delivery(account_id, id)
            .map_err(|e| e.to_string())?;
    } else if status != "pending" {
        return Err("Nie można bezpiecznie ponowić tej wiadomości".into());
    }
    deliver(dir, account_id, id, a, store)
}

fn deliver(
    dir: &Path,
    account_id: i64,
    id: i64,
    a: MailAccount,
    mut store: Store,
) -> Result<DeliveryResult, String> {
    let (json, _) = store
        .delivery(account_id, id)
        .map_err(|e| e.to_string())?
        .ok_or("Nie znaleziono wiadomości w kolejce")?;
    let delivery: smtp::Delivery = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if !delivery.from.eq_ignore_ascii_case(&a.email) {
        return Err("Nadawca w kolejce nie odpowiada kontu".into());
    }
    let transport = secret::load(dir, &a.email)
        .ok_or("Brak hasła w Pęku kluczy; wpisz je w ustawieniach konta".to_string())
        .and_then(|pw| {
            smtp::password_transport(
                &a.smtp_host,
                a.smtp_port,
                &a.username,
                &pw,
                a.smtp_security.into(),
            )
            .map(|t| (t, pw))
            .map_err(|e| e.to_string())
        });
    let (transport, pw) = match transport {
        Ok(t) => t,
        Err(error) => {
            if !store
                .pending_delivery_error(account_id, id, &error)
                .map_err(|e| e.to_string())?
            {
                return Err("Wiadomość nie oczekuje już na wysyłkę".into());
            }
            return Ok(DeliveryResult {
                id,
                status: "pending".into(),
                error,
                warning: String::new(),
            });
        }
    };
    let mut result = gmail::finish_attempt(&store, account_id, id, || {
        smtp::send_with(&transport, &delivery)
    })?;
    if result.status == "sent" {
        // Unlike Gmail, a plain server keeps no copy of what was sent: put one in Sent.
        result.warning = save_sent_copy(&a, &pw, &delivery, &mut store, account_id);
    }
    Ok(result)
}

/// Puts the copy in the server's Sent folder. When that fails, and for POP3, which has no folders,
/// it is kept here. Returns why the server has no copy, if it should have one.
fn save_sent_copy(
    a: &MailAccount,
    pw: &str,
    delivery: &smtp::Delivery,
    store: &mut Store,
    account_id: i64,
) -> String {
    let raw = match smtp::sent_copy(delivery) {
        Ok(raw) => raw,
        Err(e) => return e.to_string(),
    };
    let on_server = match a.incoming {
        Incoming::Pop3 => None,
        Incoming::Imap => Some(append_to_sent(a, pw, &raw)),
    };
    if let Some(Ok(())) = on_server {
        return String::new();
    }
    let here = batmail_core::import::import_into(store, account_id, &raw, "SENT");
    let mut problems: Vec<String> = on_server.and_then(Result::err).into_iter().collect();
    problems.extend(here.err().map(|e| e.to_string()));
    problems.join("; ")
}

fn append_to_sent(a: &MailAccount, pw: &str, raw: &[u8]) -> Result<(), String> {
    let mut c = imap::connect_password(&a.imap_host, a.imap_port, a.imap_security, &a.username, pw)
        .map_err(|e| e.to_string())?;
    let sent = c.sent_folder().map_err(|e| e.to_string())?;
    c.append(&sent, "\\Seen", raw).map_err(|e| e.to_string())?;
    let _ = c.logout();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("batmail-accounts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn account(email: &str) -> MailAccount {
        MailAccount {
            email: email.into(),
            name: " Jan ".into(),
            imap_host: " IMAP.wp.pl ".into(),
            imap_port: 993,
            imap_security: Security::Tls,
            smtp_host: "smtp.wp.pl".into(),
            smtp_port: 465,
            smtp_security: Security::Tls,
            username: "".into(),
            incoming: Incoming::Imap,
            max_mb: 0,
        }
    }

    #[test]
    fn save_needs_a_password_once_then_keeps_it_and_forget_removes_all() {
        let d = tmp("save");
        let store = Store::open(d.join("batmail.sqlite")).unwrap();
        assert_eq!(
            save(&d, &store, account("jan@wp.pl"), "").unwrap_err(),
            "Podaj hasło"
        );
        let id = save(&d, &store, account("jan@wp.pl"), "tajne").unwrap();
        assert!(store
            .list_accounts()
            .unwrap()
            .iter()
            .any(|a| a.id == id && a.email == "jan@wp.pl"));
        let saved = find(&d, "JAN@wp.pl").unwrap();
        assert_eq!(
            (
                saved.imap_host.as_str(),
                saved.username.as_str(),
                saved.name.as_str()
            ),
            ("imap.wp.pl", "jan@wp.pl", "Jan")
        );
        // Editing without a password keeps the stored one.
        let mut changed = account("jan@wp.pl");
        changed.smtp_port = 587;
        changed.smtp_security = Security::Starttls;
        assert_eq!(save(&d, &store, changed, "").unwrap(), id);
        assert_eq!(load(&d).len(), 1);
        assert!(list(&d)[0].has_password);
        assert_eq!(password_for(&d, "jan@wp.pl", "").unwrap(), "tajne");
        assert!(owns(&d, id));
        let json = std::fs::read_to_string(path(&d)).unwrap();
        assert!(
            !json.contains("tajne"),
            "the password never goes into accounts.json"
        );
        forget(&d, "jan@wp.pl").unwrap();
        assert!(load(&d).is_empty() && secret::load(&d, "jan@wp.pl").is_none());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_sent_message_is_kept_here_when_the_server_cannot_hold_it() {
        let d = tmp("sent");
        let mut store = Store::open(d.join("batmail.sqlite")).unwrap();
        let mut a = account("jan@wp.pl");
        a.imap_host = "127.0.0.1".into();
        a.imap_port = 1; // nothing listens there
        for (incoming, sent, warned) in [(Incoming::Pop3, 1, false), (Incoming::Imap, 2, true)] {
            a.incoming = incoming;
            let id = store.ensure_account("jan@wp.pl", "").unwrap();
            let draft = Draft {
                from_email: "jan@wp.pl".into(),
                to: vec!["a@b.pl".into()],
                subject: "Oferta".into(),
                body_text: "t".into(),
                body_html: "t".into(),
                ..Default::default()
            };
            let delivery = smtp::prepare_with(draft, None).unwrap();
            let warning = save_sent_copy(&a, "x", &delivery, &mut store, id);
            assert_eq!(!warning.is_empty(), warned, "{warning}");
            let rows = store.list_messages(id, "SENT", None, 10).unwrap();
            assert_eq!(rows.len(), sent);
        }
        drop(store);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn invalid_settings_are_refused_and_sending_checks_the_sender() {
        let d = tmp("invalid");
        let store = Store::open(d.join("batmail.sqlite")).unwrap();
        let mut a = account("bez-malpy");
        assert!(save(&d, &store, a.clone(), "x")
            .unwrap_err()
            .contains("adres"));
        a = account("jan@wp.pl");
        a.imap_host = "imap wp".into();
        assert!(save(&d, &store, a, "x").unwrap_err().contains("IMAP"));
        let id = save(&d, &store, account("jan@wp.pl"), "x").unwrap();
        let draft = Draft {
            from_name: String::new(),
            from_email: "ktos@inny.pl".into(),
            to: vec!["a@b.pl".into()],
            subject: String::new(),
            body_text: "t".into(),
            body_html: "t".into(),
            in_reply_to: None,
            references: Vec::new(),
            attachments: Vec::new(),
            security: None,
            ..Default::default()
        };
        assert!(send(&d, id, draft, &Default::default())
            .err()
            .unwrap()
            .contains("nadawcy"));
        assert!(store.delivery_states(id).unwrap().is_empty());
        std::fs::remove_dir_all(d).ok();
    }
}
