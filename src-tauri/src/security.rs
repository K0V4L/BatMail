//! Tauri commands for OpenPGP / S/MIME: the key store, passphrases and message checks.

use crate::{err, write_attachment, AppState, CmdResult};
use batmail_core::crypto::{
    self, pgp::Algorithm, ImportReport, KeyInfo, Keyring, Opened, Passphrases, Readiness,
    SecurityRequest,
};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;

/// Passphrases in memory only: (passphrase, remember until quit). One that is not remembered
/// is dropped after the operation it was entered for.
#[derive(Default)]
pub struct Secrets {
    passphrases: Mutex<HashMap<String, (String, bool)>>,
    /// A key file picked for import that still waits for its password.
    pending_import: Mutex<Option<Vec<u8>>>,
}

impl Secrets {
    pub fn snapshot(&self) -> Passphrases {
        self.passphrases
            .lock()
            .map(|m| m.iter().map(|(k, (v, _))| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    }

    pub fn forget_all(&self) {
        if let Ok(mut m) = self.passphrases.lock() {
            m.clear();
        }
        if let Ok(mut p) = self.pending_import.lock() {
            *p = None;
        }
    }

    /// Forgets the passphrases entered for one operation only.
    pub fn used(&self) {
        if let Ok(mut m) = self.passphrases.lock() {
            m.retain(|_, (_, remember)| *remember);
        }
    }
}

#[tauri::command]
pub fn crypto_list_keys(state: State<AppState>) -> CmdResult<Vec<KeyInfo>> {
    state
        .store
        .lock()
        .map_err(err)?
        .list_crypto_keys()
        .map_err(err)
}

#[derive(Serialize)]
pub struct ImportOutcome {
    /// `password` (open a PKCS#12 file) or `new_password` (protect a bare private key).
    needs: Option<&'static str>,
    report: Option<ImportReport>,
}

fn try_import(state: &AppState, data: Vec<u8>, password: Option<&str>) -> CmdResult<ImportOutcome> {
    let result = crypto::import_keys(&*state.store.lock().map_err(err)?, &data, password);
    match result {
        Ok(report) => {
            *state.secrets.pending_import.lock().map_err(err)? = None;
            Ok(ImportOutcome {
                needs: None,
                report: Some(report),
            })
        }
        Err(e) => {
            let text = e.to_string();
            let needs = match text.as_str() {
                crypto::NEEDS_PASSWORD => "password",
                crypto::NEEDS_NEW_PASSWORD => "new_password",
                _ => return Err(text),
            };
            *state.secrets.pending_import.lock().map_err(err)? = Some(data);
            Ok(ImportOutcome {
                needs: Some(needs),
                report: None,
            })
        }
    }
}

/// Picks a key or certificate file (.asc, .gpg, .pem, .crt, .cer, .p12, .pfx) and imports it.
#[tauri::command]
pub async fn crypto_import_pick(app: tauri::AppHandle) -> CmdResult<Option<ImportOutcome>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter(
                "OpenPGP / S/MIME",
                &[
                    "asc", "gpg", "pgp", "key", "pub", "pem", "crt", "cer", "der", "p12", "pfx",
                ],
            )
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = path.into_path().map_err(err)?;
        if std::fs::metadata(&path).map_err(err)?.len() > 4 * 1024 * 1024 {
            return Err("Plik jest zbyt duży jak na klucz lub certyfikat".into());
        }
        let data = std::fs::read(&path).map_err(err)?;
        try_import(&app.state::<AppState>(), data, None).map(Some)
    })
    .await
    .map_err(err)?
}

/// Imports a key sent as an attachment (e.g. `application/pgp-keys`).
#[tauri::command]
pub fn crypto_import_attachment(state: State<AppState>, id: i64) -> CmdResult<ImportOutcome> {
    let account_id = crate::attachment_acc(&state, id)?;
    let (_, data) = state
        .store
        .lock()
        .map_err(err)?
        .attachment_content(account_id, id)
        .map_err(err)?
        .ok_or("Załącznik jest niedostępny")?;
    try_import(&state, data, None)
}

/// Imports a key sent in decrypted content or pasted as text.
#[tauri::command]
pub fn crypto_import_text(state: State<AppState>, text: String) -> CmdResult<ImportOutcome> {
    try_import(&state, text.into_bytes(), None)
}

/// Retries the waiting import with the password the user entered.
#[tauri::command]
pub fn crypto_import_pending(state: State<AppState>, password: String) -> CmdResult<ImportOutcome> {
    let data = state
        .secrets
        .pending_import
        .lock()
        .map_err(err)?
        .clone()
        .ok_or("Wybierz plik ponownie")?;
    try_import(&state, data, Some(&password))
}

#[tauri::command]
pub async fn crypto_generate_key(
    app: tauri::AppHandle,
    name: String,
    email: String,
    passphrase: String,
    algorithm: Algorithm,
) -> CmdResult<KeyInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        // Generating (RSA especially) takes a while; do it without holding the database.
        let secret = crypto::pgp::generate(&name, &email, &passphrase, algorithm).map_err(err)?;
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(err)?;
        crypto::save_generated(&store, &secret).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn crypto_delete_key(state: State<AppState>, id: i64) -> CmdResult<()> {
    state
        .store
        .lock()
        .map_err(err)?
        .delete_crypto_key(id)
        .map_err(err)
}

/// Saves the public key (or, with `secret`, the still-protected private key) to a file.
#[tauri::command]
pub async fn crypto_export_key(app: tauri::AppHandle, id: i64, secret: bool) -> CmdResult<bool> {
    let (name, data) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(err)?;
        if secret {
            crypto::export_secret(&store, id).map_err(err)?
        } else {
            let (name, text) = crypto::export_public(&store, id).map_err(err)?;
            (name, text.into_bytes())
        }
    };
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app.dialog().file().set_file_name(name).blocking_save_file() else {
            return Ok(false);
        };
        write_attachment(&path.into_path().map_err(err)?, &data)?;
        Ok(true)
    })
    .await
    .map_err(err)?
}

/// Checks a passphrase and keeps it in memory: until quit when `remember`, otherwise for the
/// next operation only.
#[tauri::command]
pub fn crypto_unlock(
    state: State<AppState>,
    fingerprint: String,
    passphrase: String,
    remember: bool,
) -> CmdResult<()> {
    let ring = Keyring::load(&*state.store.lock().map_err(err)?).map_err(err)?;
    if !crypto::check_passphrase(&ring, &fingerprint, &passphrase) {
        return Err("Nieprawidłowe hasło".into());
    }
    state
        .secrets
        .passphrases
        .lock()
        .map_err(err)?
        .insert(fingerprint, (passphrase, remember));
    Ok(())
}

#[tauri::command]
pub fn crypto_forget_passphrases(state: State<AppState>) -> CmdResult<()> {
    state.secrets.passphrases.lock().map_err(err)?.clear();
    Ok(())
}

/// What the composer must ask for before sending with `security`.
#[tauri::command]
pub fn crypto_readiness(
    state: State<AppState>,
    security: SecurityRequest,
    from: String,
    to: Vec<String>,
) -> CmdResult<Readiness> {
    let ring = Keyring::load(&*state.store.lock().map_err(err)?).map_err(err)?;
    Ok(crypto::readiness(
        &ring,
        &security,
        &from,
        &to,
        &state.secrets.snapshot(),
    ))
}

#[derive(Serialize)]
pub struct MessageSecurity {
    #[serde(flatten)]
    opened: Opened,
    /// S/MIME certificates newly added from the signature.
    collected: usize,
}

/// Checks signatures of a stored message and decrypts it when the passphrase is known.
#[tauri::command]
pub async fn crypto_open_message(
    app: tauri::AppHandle,
    id: i64,
) -> CmdResult<Option<MessageSecurity>> {
    let account_id = crate::message_acc(&app.state::<AppState>(), id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (stored, ring) = {
            let store = state.store.lock().map_err(err)?;
            let Some(stored) = store.message_security(account_id, id).map_err(err)? else {
                return Ok(None);
            };
            (stored, Keyring::load(&store).map_err(err)?)
        };
        let (kind, raw, from) = stored;
        let passphrases = state.secrets.snapshot();
        let opened = crypto::open(&raw, &kind, &from, &ring, &passphrases);
        if opened.decrypted {
            state.secrets.used();
        }
        let collected = if opened.collected.is_empty() {
            0
        } else {
            crypto::collect_certs(&*state.store.lock().map_err(err)?, &opened.collected)
                .map_err(err)?
        };
        Ok(Some(MessageSecurity { opened, collected }))
    })
    .await
    .map_err(err)?
}

/// Saves a decrypted attachment (it is never written to the database in plain form).
#[tauri::command]
pub async fn save_decrypted_attachment(
    app: tauri::AppHandle,
    filename: String,
    content_base64: String,
) -> CmdResult<bool> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD
        .decode(content_base64)
        .map_err(err)?;
    let name = batmail_core::attachments::safe_filename(&filename);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app.dialog().file().set_file_name(name).blocking_save_file() else {
            return Ok(false);
        };
        write_attachment(&path.into_path().map_err(err)?, &data)?;
        Ok(true)
    })
    .await
    .map_err(err)?
}
