//! Gmail account: OAuth settings, token storage and background sync.
//!
//! The OAuth client id/secret are entered in the app (stored in `gmail.json`); the refresh token
//! lives in the macOS Keychain. Elsewhere (development on Linux/Windows) it falls back to a file
//! readable only by the user.

use crate::accounts;
use batmail_core::{
    imap,
    oauth::{self, ClientConfig, UreqHttp},
    smtp::{self, Draft, SendFailure},
    store::Store,
    sync::{sync_folder_resuming, sync_folder_with, MailServer, Progress, SyncOptions},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    email: String,
    /// Mark newly downloaded mail as read on Gmail (on unless the user turns it off).
    #[serde(default = "yes")]
    mark_seen_on_server: bool,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            email: String::new(),
            mark_seen_on_server: true,
        }
    }
}

fn settings_path(dir: &Path) -> PathBuf {
    dir.join("gmail.json")
}

fn load(dir: &Path) -> Settings {
    std::fs::read(settings_path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, s: &Settings) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    write_private(&settings_path(dir), &json)
}

pub(crate) fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
        .and_then(|mut f| f.write_all(data))
        .map_err(|e| format!("zapis {}: {e}", path.display()))
}

// ---------- refresh token storage ----------

#[cfg(target_os = "macos")]
mod secret {
    use super::Path;

    const SERVICE: &str = "pl.batmail.app";

    fn entry(email: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, email).map_err(|e| format!("Pęk kluczy: {e}"))
    }
    pub fn store(_dir: &Path, email: &str, token: &str) -> Result<(), String> {
        entry(email)?
            .set_password(token)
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
mod secret {
    use super::{write_private, Path};

    fn file(dir: &Path) -> std::path::PathBuf {
        dir.join("refresh_token")
    }
    pub fn store(dir: &Path, _email: &str, token: &str) -> Result<(), String> {
        write_private(&file(dir), token.as_bytes())
    }
    pub fn load(dir: &Path, _email: &str) -> Option<String> {
        std::fs::read_to_string(file(dir))
            .ok()
            .filter(|s| !s.is_empty())
    }
    pub fn delete(dir: &Path, _email: &str) {
        let _ = std::fs::remove_file(file(dir));
    }
}

// ---------- commands' backing functions ----------

#[derive(Serialize)]
pub struct GmailStatus {
    client_id: String,
    has_secret: bool,
    pub(crate) email: String,
    pub(crate) connected: bool,
    pub(crate) mark_seen_on_server: bool,
}

pub fn status(dir: &Path) -> GmailStatus {
    let s = load(dir);
    let connected = !s.email.is_empty() && secret::load(dir, &s.email).is_some();
    GmailStatus {
        client_id: s.client_id,
        has_secret: !s.client_secret.is_empty(),
        email: s.email,
        connected,
        mark_seen_on_server: s.mark_seen_on_server,
    }
}

pub fn set_mark_seen_on_server(dir: &Path, on: bool) -> Result<(), String> {
    let mut s = load(dir);
    s.mark_seen_on_server = on;
    save(dir, &s)
}

/// An empty secret keeps the stored one; `clear_secret` removes it.
pub fn save_settings(
    dir: &Path,
    client_id: &str,
    client_secret: &str,
    clear_secret: bool,
) -> Result<(), String> {
    let mut s = load(dir);
    s.client_id = client_id.trim().to_string();
    if clear_secret {
        s.client_secret.clear();
    } else if !client_secret.trim().is_empty() {
        s.client_secret = client_secret.trim().to_string();
    }
    save(dir, &s)
}

/// Account settings for a backup: the client id and address, never the secret or the token.
pub fn backup_settings(dir: &Path) -> String {
    let s = load(dir);
    serde_json::json!({ "client_id": s.client_id, "email": s.email }).to_string()
}

/// Puts back the settings of a backup. The client secret is kept only for the same client id;
/// the refresh token stays wherever it is (the Keychain), so on the same Mac the account
/// stays connected, elsewhere it needs signing in again.
pub fn restore_settings(dir: &Path, json: &str) -> Result<(), String> {
    let Ok(backup) = serde_json::from_str::<Settings>(json) else {
        return Ok(());
    };
    if backup.client_id.trim().is_empty() {
        return Ok(());
    }
    let current = load(dir);
    let client_secret = if current.client_id == backup.client_id {
        current.client_secret
    } else {
        String::new()
    };
    save(
        dir,
        &Settings {
            client_id: backup.client_id,
            client_secret,
            email: backup.email,
            mark_seen_on_server: current.mark_seen_on_server,
        },
    )
}

fn client_config(s: &Settings) -> ClientConfig {
    ClientConfig {
        client_id: s.client_id.clone(),
        client_secret: Some(s.client_secret.clone()).filter(|x| !x.is_empty()),
    }
}

/// Runs the browser login; blocks until done (up to five minutes). Returns the account address.
pub fn connect(dir: &Path, store: &mut Store) -> Result<String, String> {
    let mut s = load(dir);
    let cfg = client_config(&s);
    let hint = Some(s.email.as_str()).filter(|e| !e.is_empty());
    let auth = oauth::begin(&cfg, hint).map_err(|e| e.to_string())?;
    crate::system::open_url(&auth.url)
        .map_err(|e| format!("nie udało się otworzyć przeglądarki: {e}"))?;
    let code = auth
        .wait_for_code(Duration::from_secs(300))
        .map_err(|e| e.to_string())?;
    let tokens = auth
        .exchange(&UreqHttp, &cfg, &code)
        .map_err(|e| e.to_string())?;
    let email = tokens
        .email
        .clone()
        .ok_or("Google nie podał adresu konta (brak zakresu „email”?)")?;
    let refresh = tokens
        .refresh_token
        .ok_or("Google nie wydał tokenu odświeżania; usuń dostęp aplikacji w koncie Google i połącz ponownie")?;
    secret::store(dir, &email, &refresh)?;
    s.email = email.clone();
    save(dir, &s)?;
    store
        .ensure_account(&email, "")
        .map_err(|e| e.to_string())?;
    Ok(email)
}

pub fn disconnect(dir: &Path) -> Result<(), String> {
    let mut s = load(dir);
    secret::delete(dir, &s.email);
    s.email.clear();
    save(dir, &s)
}

/// Removes the stored login of an account being deleted: its token from the Keychain and, when it
/// is the connected Gmail account, the address in the settings (the Client ID stays).
/// Returns true when that was the connected account.
pub fn forget(dir: &Path, email: &str) -> Result<bool, String> {
    secret::delete(dir, email);
    let mut s = load(dir);
    if s.email.is_empty() || !s.email.eq_ignore_ascii_case(email) {
        return Ok(false);
    }
    secret::delete(dir, &s.email);
    s.email.clear();
    save(dir, &s)?;
    Ok(true)
}

#[derive(Serialize, Debug)]
pub struct SyncSummary {
    pub(crate) folder: String,
    pub(crate) added: u32,
    pub(crate) refreshed: u32,
    pub(crate) skipped: u32,
    pub(crate) marked_seen: u32,
    /// Changes made here (read, star, deleting) that reached Gmail.
    pub(crate) pushed: u32,
    /// Local copies removed because the message was deleted or trashed on Gmail.
    pub(crate) removed: u32,
    /// Changes Gmail did not accept; they stay queued for the next sync.
    pub(crate) push_error: Option<String>,
    /// Older mail of the first download is still missing; the next sync goes on with it.
    pub(crate) more: bool,
}

#[derive(Serialize)]
pub struct DeliveryResult {
    pub(crate) id: i64,
    pub(crate) status: String,
    pub(crate) error: String,
    /// Sent, but no copy could be put in the server's Sent folder: why.
    pub(crate) warning: String,
}

fn delivery_context(dir: &Path, account_id: i64) -> Result<(Settings, Store), String> {
    let s = load(dir);
    if s.email.is_empty() {
        return Err("Konto Gmail nie jest połączone".into());
    }
    let store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let matches = store
        .list_accounts()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|a| a.id == account_id && a.email.eq_ignore_ascii_case(&s.email));
    if !matches {
        return Err("Wybierz połączone konto Gmail w drzewie kont".into());
    }
    Ok((s, store))
}

pub fn send(
    dir: &Path,
    account_id: i64,
    draft: Draft,
    passphrases: &batmail_core::crypto::Passphrases,
) -> Result<DeliveryResult, String> {
    let (settings, store) = delivery_context(dir, account_id)?;
    if !draft.from_email.eq_ignore_ascii_case(&settings.email) {
        return Err("Adres nadawcy musi być adresem połączonego konta Gmail".into());
    }
    let keyring = match draft.security.is_some_and(|s| s.active()) {
        true => Some(batmail_core::crypto::Keyring::load(&store).map_err(|e| e.to_string())?),
        false => None,
    };
    let later = draft.later();
    let delivery = smtp::prepare_with(draft, keyring.as_ref().map(|k| (k, passphrases)))
        .map_err(|e| e.to_string())?;
    enqueue(dir, account_id, delivery, later, settings, store)
}

/// Leaves a message in the outbox until its time (see `send_due` in lib.rs).
pub(crate) fn schedule(
    store: &mut Store,
    account_id: i64,
    json: &str,
    later: smtp::Later,
) -> Result<DeliveryResult, String> {
    let id = store
        .schedule_delivery(account_id, json, later.send_at, later.draft_id)
        .map_err(|e| e.to_string())?;
    Ok(DeliveryResult {
        id,
        status: "scheduled".into(),
        error: String::new(),
        warning: String::new(),
    })
}

/// Sends a message built elsewhere (a read receipt).
pub fn send_prepared(
    dir: &Path,
    account_id: i64,
    delivery: smtp::Delivery,
) -> Result<DeliveryResult, String> {
    let (settings, store) = delivery_context(dir, account_id)?;
    if !delivery.from.eq_ignore_ascii_case(&settings.email) {
        return Err("Adres nadawcy musi być adresem wybranego konta".into());
    }
    enqueue(dir, account_id, delivery, None, settings, store)
}

fn enqueue(
    dir: &Path,
    account_id: i64,
    delivery: smtp::Delivery,
    later: Option<smtp::Later>,
    settings: Settings,
    mut store: Store,
) -> Result<DeliveryResult, String> {
    let json = serde_json::to_string(&delivery).map_err(|e| e.to_string())?;
    if let Some(later) = later {
        return schedule(&mut store, account_id, &json, later);
    }
    let id = store
        .queue_delivery(account_id, &json)
        .map_err(|e| e.to_string())?;
    deliver(dir, account_id, id, settings, store)
}

pub fn retry(dir: &Path, account_id: i64, id: i64) -> Result<DeliveryResult, String> {
    let (settings, store) = delivery_context(dir, account_id)?;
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
    deliver(dir, account_id, id, settings, store)
}

fn deliver(
    dir: &Path,
    account_id: i64,
    id: i64,
    settings: Settings,
    store: Store,
) -> Result<DeliveryResult, String> {
    let (json, _) = store
        .delivery(account_id, id)
        .map_err(|e| e.to_string())?
        .ok_or("Nie znaleziono wiadomości w kolejce")?;
    let delivery: smtp::Delivery = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if !delivery.from.eq_ignore_ascii_case(&settings.email) {
        return Err("Nadawca w kolejce nie odpowiada połączonemu kontu".into());
    }
    let credentials = secret::load(dir, &settings.email)
        .ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie".to_string())
        .and_then(|refresh| {
            oauth::refresh(&UreqHttp, &client_config(&settings), &refresh)
                .map_err(|e| e.to_string())
        })
        .and_then(|tokens| {
            smtp::gmail_transport(&settings.email, &tokens.access_token).map_err(|e| e.to_string())
        });
    let transport = match credentials {
        Ok(transport) => transport,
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
    finish_attempt(&store, account_id, id, || {
        smtp::send_with(&transport, &delivery)
    })
}

pub(crate) fn finish_attempt(
    store: &Store,
    account_id: i64,
    id: i64,
    send: impl FnOnce() -> Result<(), SendFailure>,
) -> Result<DeliveryResult, String> {
    if !store
        .claim_delivery(account_id, id)
        .map_err(|e| e.to_string())?
    {
        return Err("Wiadomość nie oczekuje na wysyłkę".into());
    }
    let (status, error) = match send() {
        Ok(()) => ("sent", String::new()),
        Err(SendFailure::Rejected(e)) => ("failed", e),
        Err(SendFailure::Uncertain(e)) => ("uncertain", e),
    };
    store.finish_delivery(account_id, id, status, &error).map_err(|e| {
            format!("Nie udało się zapisać wyniku wysyłki #{id}; sprawdź folder Wysłane przed ponowieniem: {e}")
        })?;
    Ok(DeliveryResult {
        id,
        status: status.into(),
        error,
        warning: String::new(),
    })
}

pub fn recover_attachments(dir: &Path, account_id: i64, message_id: i64) -> Result<(), String> {
    let store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let source = store
        .attachment_source(account_id, message_id)
        .map_err(|e| e.to_string())?
        .ok_or("Nie znaleziono starszych załączników do pobrania")?;
    if source.folder == batmail_core::import::IMPORT_FOLDER {
        return Err(
            "Zaimportuj ponownie oryginalny plik EML lub MBOX, aby odzyskać załączniki".into(),
        );
    }
    drop(store);
    if let Some((account, mut store)) = accounts::delivery_context(dir, account_id)? {
        if account.incoming == accounts::Incoming::Pop3 {
            return Err("Z serwera POP3 nie da się pobrać załączników ponownie".into());
        }
        let mut client = accounts::open(dir, &account)?;
        client.list_folders().map_err(|e| e.to_string())?;
        download_attachments(&mut store, &mut client, account_id, message_id, &source)?;
        let _ = client.logout();
        return Ok(());
    }
    let (settings, mut store) = delivery_context(dir, account_id)?;
    let refresh = secret::load(dir, &settings.email)
        .ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let token = oauth::refresh(&UreqHttp, &client_config(&settings), &refresh)
        .map_err(|e| e.to_string())?;
    let mut client =
        imap::connect_gmail(&settings.email, &token.access_token).map_err(|e| e.to_string())?;
    download_attachments(&mut store, &mut client, account_id, message_id, &source)?;
    let _ = client.logout();
    Ok(())
}

/// Fetches the message `source` points at and stores its attachments.
pub(crate) fn download_attachments(
    store: &mut Store,
    client: &mut imap::ImapClient<imap::TlsStream>,
    account_id: i64,
    message_id: i64,
    source: &batmail_core::store::AttachmentSource,
) -> Result<(), String> {
    let status = client.select(&source.folder).map_err(|e| e.to_string())?;
    if source.uidvalidity == 0 || status.uidvalidity != source.uidvalidity {
        return Err(
            "Folder na serwerze zmienił identyfikatory; najpierw zsynchronizuj konto".into(),
        );
    }
    let fetched = client
        .fetch_one(&source.folder, source.uid)
        .map_err(|e| e.to_string())?
        .ok_or("Nie znaleziono wiadomości na serwerze")?;
    if fetched.meta.gm_msgid != source.gm_msgid {
        return Err("Wiadomość na serwerze nie odpowiada lokalnej kopii".into());
    }
    let parsed = batmail_core::parse::parse_message(&fetched.raw).map_err(|e| e.to_string())?;
    if !parsed.has_attachments {
        return Err("Pobrana wiadomość nie zawiera załączników".into());
    }
    store
        .recover_attachments(account_id, message_id, source.gm_msgid, &parsed)
        .map_err(|e| e.to_string())
}

pub(crate) fn lock_sync() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    static SYNC: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SYNC.lock()
        .map_err(|e| format!("blokada synchronizacji: {e}"))
}

/// How long one check downloads older mail of a first download before the next look for new mail.
pub(crate) const OLDER_MAIL: Duration = Duration::from_secs(45);

/// How long Gmail may stay silent while mail is downloaded; large mailboxes take it a while.
const SYNC_TIMEOUT: Duration = Duration::from_secs(120);

/// A connection for downloading, with a fresh access token (they last an hour).
fn sync_client(
    s: &Settings,
    refresh: &str,
) -> batmail_core::Result<(imap::ImapClient<imap::TlsStream>, Vec<imap::ServerFolder>)> {
    let tokens = oauth::refresh(&UreqHttp, &client_config(s), refresh)?;
    let mut client = imap::connect_gmail(&s.email, &tokens.access_token)?;
    client.set_read_timeout(SYNC_TIMEOUT)?;
    let folders = client.list_folders()?;
    Ok((client, folders))
}

/// What the user reads when a download stops: a broken connection is no reason to start over.
pub(crate) fn sync_error(e: batmail_core::Error) -> String {
    if e.is_connection() {
        format!("serwer przestał odpowiadać mimo ponownych prób. Pobrane wiadomości są zapisane, a następne sprawdzenie poczty pobierze resztę ({e})")
    } else {
        e.to_string()
    }
}

/// Pulls new mail from Gmail's "All Mail" into the local database.
pub fn sync(dir: &Path, progress: Progress) -> Result<SyncSummary, String> {
    let _guard = lock_sync()?;
    let s = load(dir);
    if s.email.is_empty() {
        return Err("Konto Gmail nie jest połączone".into());
    }
    let refresh =
        secret::load(dir, &s.email).ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let (mut client, folders) = sync_client(&s, &refresh).map_err(sync_error)?;
    let folder = client.find_all_mail_folder().map_err(sync_error)?;
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&s.email, "")
        .map_err(|e| e.to_string())?;
    let report = sync_folder_resuming(
        &mut store,
        &mut client,
        &mut || sync_client(&s, &refresh).map(|(client, _)| client),
        &mut std::thread::sleep,
        account,
        &folder,
        SyncOptions {
            mark_seen_on_server: s.mark_seen_on_server,
            older_until: Some(std::time::Instant::now() + OLDER_MAIL),
            only_older: false,
        },
        progress,
    )
    .map_err(sync_error)?;
    store
        .set_server_folders(account, &imap::gmail_user_labels(&folders))
        .map_err(|e| e.to_string())?;
    // All Mail leaves Spam out, so that folder is downloaded on its own. A failure here must not
    // hide the result of the main download.
    let mut report = report;
    if let Some(spam) = folders.iter().find(|f| f.label == "SPAM") {
        match sync_folder_with(
            &mut store,
            &mut client,
            account,
            &spam.name,
            SyncOptions::default(),
        ) {
            Ok(r) => {
                report.pushed += r.pushed;
                report.push_error = report.push_error.or(r.push_error);
            }
            Err(e) => {
                report
                    .push_error
                    .get_or_insert(format!("{}: {e}", spam.name));
            }
        }
    }
    let _ = client.logout();
    Ok(SyncSummary {
        folder,
        added: report.added,
        refreshed: report.refreshed,
        skipped: report.skipped_unparsable,
        marked_seen: report.marked_seen,
        pushed: report.pushed,
        removed: report.removed,
        push_error: report.push_error,
        more: report.more,
    })
}

/// A signed-in connection, for waiting for new mail. Does not take the sync lock.
pub fn open(dir: &Path) -> Result<imap::ImapClient<imap::TlsStream>, String> {
    let s = load(dir);
    let refresh =
        secret::load(dir, &s.email).ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let tokens =
        oauth::refresh(&UreqHttp, &client_config(&s), &refresh).map_err(|e| e.to_string())?;
    imap::connect_gmail(&s.email, &tokens.access_token).map_err(|e| e.to_string())
}

/// Connects and runs one folder operation (create, rename, delete) for the Gmail account.
pub fn with_client<T>(
    dir: &Path,
    f: impl FnOnce(&mut imap::ImapClient<imap::TlsStream>) -> batmail_core::Result<T>,
) -> Result<T, String> {
    let _guard = lock_sync()?;
    let s = load(dir);
    let refresh =
        secret::load(dir, &s.email).ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let tokens =
        oauth::refresh(&UreqHttp, &client_config(&s), &refresh).map_err(|e| e.to_string())?;
    let mut client =
        imap::connect_gmail(&s.email, &tokens.access_token).map_err(|e| e.to_string())?;
    let out = f(&mut client).map_err(|e| e.to_string())?;
    let _ = client.logout();
    Ok(out)
}

/// Sends the changes made here (read, star, moving to Trash) to Gmail right away, without
/// downloading. What cannot be sent stays queued for the next sync.
pub fn push(dir: &Path) -> Result<u32, String> {
    let _guard = lock_sync()?;
    let s = load(dir);
    if s.email.is_empty() {
        return Err("Konto Gmail nie jest połączone".into());
    }
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&s.email, "")
        .map_err(|e| e.to_string())?;
    if store
        .folders_with_changes(account)
        .map_err(|e| e.to_string())?
        .is_empty()
    {
        return Ok(0);
    }
    let refresh =
        secret::load(dir, &s.email).ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let tokens =
        oauth::refresh(&UreqHttp, &client_config(&s), &refresh).map_err(|e| e.to_string())?;
    let mut client =
        imap::connect_gmail(&s.email, &tokens.access_token).map_err(|e| e.to_string())?;
    client.list_folders().map_err(|e| e.to_string())?;
    let (mut pushed, mut error) = (0, None);
    for folder in store
        .folders_with_changes(account)
        .map_err(|e| e.to_string())?
    {
        let (n, e) = batmail_core::sync::push_folder(&mut store, &mut client, account, &folder)
            .map_err(|e| e.to_string())?;
        pushed += n;
        error = error.or(e);
    }
    let _ = client.logout();
    match error {
        Some(e) => Err(e),
        None => Ok(pushed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "batmail-gmail-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn settings_keep_secret_unless_changed_or_cleared() {
        let d = tmp();
        assert!(!status(&d).connected && status(&d).client_id.is_empty());
        save_settings(&d, " abc.apps.googleusercontent.com ", "s3cret", false).unwrap();
        let st = status(&d);
        assert_eq!(st.client_id, "abc.apps.googleusercontent.com");
        assert!(st.has_secret && !st.connected);
        // Empty secret field = unchanged.
        save_settings(&d, "abc.apps.googleusercontent.com", "", false).unwrap();
        assert!(status(&d).has_secret);
        save_settings(&d, "abc.apps.googleusercontent.com", "", true).unwrap();
        assert!(!status(&d).has_secret);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn backup_settings_leave_the_secret_out() {
        let dir = tmp();
        save_settings(&dir, "id-1", "s3cret", false).unwrap();
        let json = backup_settings(&dir);
        assert!(!json.contains("s3cret"));
        restore_settings(&dir, &json).unwrap();
        assert_eq!(
            load(&dir).client_secret,
            "s3cret",
            "same client keeps its secret"
        );
        restore_settings(&dir, r#"{"client_id":"id-2","email":"a@b.c"}"#).unwrap();
        let s = load(&dir);
        assert_eq!(
            (
                s.client_id.as_str(),
                s.email.as_str(),
                s.client_secret.as_str()
            ),
            ("id-2", "a@b.c", "")
        );
        restore_settings(&dir, "{}").unwrap();
        assert_eq!(
            load(&dir).client_id,
            "id-2",
            "an empty backup keeps the current settings"
        );
    }

    #[test]
    fn sync_and_connect_refuse_without_setup() {
        let d = tmp();
        assert!(sync(&d, &mut |_, _| {})
            .unwrap_err()
            .contains("nie jest połączone"));
        let mut store = Store::open_in_memory().unwrap();
        // No client id: the OAuth layer refuses before any browser is opened.
        let e = connect(&d, &mut store).unwrap_err();
        assert!(e.contains("identyfikatora klienta"), "{e}");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn delivery_records_success_rejection_and_uncertain_outcomes() {
        let store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("test@example.org", "").unwrap();
        for expected in ["sent", "failed", "uncertain"] {
            let id = store.queue_delivery(account, "{}").unwrap();
            let result = finish_attempt(&store, account, id, || match expected {
                "sent" => Ok(()),
                "failed" => Err(SendFailure::Rejected("550".into())),
                _ => Err(SendFailure::Uncertain("connection lost".into())),
            })
            .unwrap();
            assert_eq!(result.status, expected);
            assert_eq!(store.delivery(account, id).unwrap().unwrap().1, expected);
            assert!(finish_attempt(&store, account, id, || panic!("duplicate send")).is_err());
        }
    }

    #[test]
    fn marking_read_on_gmail_is_on_by_default_and_can_be_turned_off() {
        let d = tmp().join("mark-seen");
        std::fs::create_dir_all(&d).unwrap();
        assert!(status(&d).mark_seen_on_server);
        // Settings saved before the option existed keep it on.
        std::fs::write(settings_path(&d), r#"{"client_id":"x","email":""}"#).unwrap();
        assert!(status(&d).mark_seen_on_server);
        set_mark_seen_on_server(&d, false).unwrap();
        assert!(!status(&d).mark_seen_on_server);
        save_settings(&d, "y", "", false).unwrap();
        assert!(
            !status(&d).mark_seen_on_server,
            "kept when other settings change"
        );
    }

    #[test]
    fn sending_requires_the_connected_account_and_sender() {
        let d = tmp();
        let settings = Settings {
            email: "owner@example.org".into(),
            ..Settings::default()
        };
        save(&d, &settings).unwrap();
        let store = Store::open(d.join("batmail.sqlite")).unwrap();
        let owner = store.ensure_account("owner@example.org", "").unwrap();
        let other = store.ensure_account("other@example.org", "").unwrap();
        let draft = || Draft {
            from_name: String::new(),
            from_email: "other@example.org".into(),
            to: vec!["recipient@example.org".into()],
            subject: String::new(),
            body_text: "test".into(),
            body_html: "test".into(),
            in_reply_to: None,
            references: Vec::new(),
            attachments: Vec::new(),
            security: None,
            ..Default::default()
        };
        assert!(send(&d, other, draft(), &Default::default())
            .err()
            .unwrap()
            .contains("Wybierz"));
        assert!(send(&d, owner, draft(), &Default::default())
            .err()
            .unwrap()
            .contains("nadawcy"));
        assert!(store.delivery_states(owner).unwrap().is_empty());
        drop(store);
        std::fs::remove_dir_all(d).ok();
    }
}
