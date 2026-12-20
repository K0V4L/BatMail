//! Gmail account: OAuth settings, token storage and background sync.
//!
//! The OAuth client id/secret are entered in the app (stored in `gmail.json`); the refresh token
//! lives in the macOS Keychain. Elsewhere (development on Linux/Windows) it falls back to a file
//! readable only by the user.

use batmail_core::{
    imap,
    oauth::{self, ClientConfig, UreqHttp},
    store::Store,
    sync::sync_folder,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Settings {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    email: String,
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

fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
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
    email: String,
    connected: bool,
}

pub fn status(dir: &Path) -> GmailStatus {
    let s = load(dir);
    let connected = !s.email.is_empty() && secret::load(dir, &s.email).is_some();
    GmailStatus {
        client_id: s.client_id,
        has_secret: !s.client_secret.is_empty(),
        email: s.email,
        connected,
    }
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

fn client_config(s: &Settings) -> ClientConfig {
    ClientConfig {
        client_id: s.client_id.clone(),
        client_secret: Some(s.client_secret.clone()).filter(|x| !x.is_empty()),
    }
}

fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.map(|_| ())
        .map_err(|e| format!("nie udało się otworzyć przeglądarki: {e}"))
}

/// Runs the browser login; blocks until done (up to five minutes). Returns the account address.
pub fn connect(dir: &Path, store: &mut Store) -> Result<String, String> {
    let mut s = load(dir);
    let cfg = client_config(&s);
    let hint = Some(s.email.as_str()).filter(|e| !e.is_empty());
    let auth = oauth::begin(&cfg, hint).map_err(|e| e.to_string())?;
    open_browser(&auth.url)?;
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

#[derive(Serialize, Debug)]
pub struct SyncSummary {
    folder: String,
    added: u32,
    refreshed: u32,
    skipped: u32,
}

/// Pulls new mail from Gmail's "All Mail" into the local database. Uses its own database
/// connection so the UI stays responsive meanwhile.
pub fn sync(dir: &Path) -> Result<SyncSummary, String> {
    let s = load(dir);
    if s.email.is_empty() {
        return Err("Konto Gmail nie jest połączone".into());
    }
    let refresh =
        secret::load(dir, &s.email).ok_or("Brak tokenu w Pęku kluczy; połącz konto ponownie")?;
    let tokens =
        oauth::refresh(&UreqHttp, &client_config(&s), &refresh).map_err(|e| e.to_string())?;
    let mut client =
        imap::connect_gmail(&s.email, &tokens.access_token).map_err(|e| e.to_string())?;
    let folder = client.find_all_mail_folder().map_err(|e| e.to_string())?;
    let mut store = Store::open(dir.join("batmail.sqlite")).map_err(|e| e.to_string())?;
    let account = store
        .ensure_account(&s.email, "")
        .map_err(|e| e.to_string())?;
    let report =
        sync_folder(&mut store, &mut client, account, &folder).map_err(|e| e.to_string())?;
    let _ = client.logout();
    Ok(SyncSummary {
        folder,
        added: report.added,
        refreshed: report.refreshed,
        skipped: report.skipped_unparsable,
    })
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
    fn sync_and_connect_refuse_without_setup() {
        let d = tmp();
        assert!(sync(&d).unwrap_err().contains("nie jest połączone"));
        let mut store = Store::open_in_memory().unwrap();
        // No client id: the OAuth layer refuses before any browser is opened.
        let e = connect(&d, &mut store).unwrap_err();
        assert!(e.contains("identyfikatora klienta"), "{e}");
        std::fs::remove_dir_all(d).ok();
    }
}
