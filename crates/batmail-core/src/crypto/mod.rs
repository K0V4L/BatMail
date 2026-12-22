//! Message security as in The Bat!'s "Privacy" menu: OpenPGP (PGP/MIME and inline) and
//! S/MIME signing and encryption, with a key/certificate store kept in the mail database.
//!
//! Private keys are stored only as their owner protected them: OpenPGP secret keys encrypted
//! with their passphrase, S/MIME identities as the password-protected PKCS#12 file. The
//! passphrase is asked when a key is used and may be remembered in memory until the app quits.

mod keys;
pub mod mime;
pub mod pgp;
pub mod smime;

use crate::{store::Store, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub(crate) fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct KeyMeta {
    pub fingerprint: String,
    pub emails: Vec<String>,
    pub label: String,
    pub algorithm: String,
    pub created_ts: i64,
    pub expires_ts: Option<i64>,
    pub can_sign: bool,
    pub can_encrypt: bool,
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeyInfo {
    pub id: i64,
    /// `pgp` or `smime`.
    pub kind: String,
    #[serde(flatten)]
    pub meta: KeyMeta,
    pub has_secret: bool,
    /// `import`, `generated` or `signature` (an S/MIME certificate collected from a signed message).
    pub source: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SigStatus {
    Valid,
    Invalid,
    UnknownKey,
    #[default]
    Error,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SignatureReport {
    /// `pgp` or `smime`.
    pub kind: String,
    pub status: SigStatus,
    pub signer: String,
    pub emails: Vec<String>,
    pub fingerprint: String,
    pub key_id: String,
    pub created_ts: i64,
    /// S/MIME only: whether the certificate chains to a trusted root.
    pub trusted: Option<bool>,
    /// Whether the signer's key or certificate names the From address.
    pub sender_matches: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NeedsPassphrase {
    pub kind: String,
    pub fingerprint: String,
    pub label: String,
}

/// Passphrases by key fingerprint, kept in memory only.
pub type Passphrases = HashMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Pgp,
    Smime,
}

/// What the composer asked for ("Privacy" → sign / encrypt).
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct SecurityRequest {
    pub scheme: Scheme,
    #[serde(default)]
    pub sign: bool,
    #[serde(default)]
    pub encrypt: bool,
}

impl SecurityRequest {
    pub fn active(&self) -> bool {
        self.sign || self.encrypt
    }
}

struct PgpEntry {
    fingerprint: String,
    emails: Vec<String>,
    public: ::pgp::composed::SignedPublicKey,
    secret: Option<::pgp::composed::SignedSecretKey>,
}

struct SmimeEntry {
    fingerprint: String,
    emails: Vec<String>,
    cert: openssl::x509::X509,
    p12: Option<Vec<u8>>,
    anchor: bool,
}

/// All keys, parsed once per operation.
pub struct Keyring {
    pgp: Vec<PgpEntry>,
    smime: Vec<SmimeEntry>,
}

fn has_email(emails: &[String], email: &str) -> bool {
    let email = email.trim().to_lowercase();
    emails.contains(&email)
}

impl Keyring {
    pub fn load(store: &Store) -> Result<Self> {
        let mut ring = Keyring {
            pgp: Vec::new(),
            smime: Vec::new(),
        };
        for row in store.crypto_key_rows()? {
            match row.kind.as_str() {
                "pgp" => {
                    let Ok(public) = pgp::public_from_bytes(&row.public) else {
                        continue;
                    };
                    let secret = row
                        .secret
                        .as_deref()
                        .and_then(|s| pgp::secret_from_bytes(s).ok());
                    ring.pgp.push(PgpEntry {
                        fingerprint: row.fingerprint,
                        emails: row.emails,
                        public,
                        secret,
                    });
                }
                "smime" => {
                    let Ok(cert) = smime::from_der(&row.public) else {
                        continue;
                    };
                    ring.smime.push(SmimeEntry {
                        fingerprint: row.fingerprint,
                        emails: row.emails,
                        cert,
                        p12: row.secret,
                        anchor: row.source != "signature",
                    });
                }
                _ => {}
            }
        }
        Ok(ring)
    }

    fn pgp_publics(&self) -> Vec<&::pgp::composed::SignedPublicKey> {
        self.pgp.iter().map(|e| &e.public).collect()
    }

    fn pgp_public_for(&self, email: &str) -> Option<&PgpEntry> {
        self.pgp.iter().find(|e| {
            let m = pgp::describe(&e.public);
            has_email(&e.emails, email)
                && m.can_encrypt
                && !m.revoked
                && m.expires_ts.is_none_or(|x| x > now_ts())
        })
    }

    fn pgp_secret_for(&self, email: &str) -> Option<&PgpEntry> {
        self.pgp.iter().find(|e| {
            let m = pgp::describe(&e.public);
            e.secret.is_some()
                && has_email(&e.emails, email)
                && m.can_sign
                && !m.revoked
                && m.expires_ts.is_none_or(|x| x > now_ts())
        })
    }

    fn pgp_secrets(&self) -> Vec<(String, ::pgp::composed::SignedSecretKey)> {
        self.pgp
            .iter()
            .filter_map(|e| e.secret.clone().map(|s| (e.fingerprint.clone(), s)))
            .collect()
    }

    fn smime_cert_for(&self, email: &str) -> Option<&SmimeEntry> {
        self.smime.iter().find(|e| {
            has_email(&e.emails, email)
                && smime::describe(&e.cert)
                    .expires_ts
                    .is_none_or(|x| x > now_ts())
        })
    }

    fn smime_identity_for(&self, email: &str) -> Option<&SmimeEntry> {
        self.smime
            .iter()
            .find(|e| e.p12.is_some() && has_email(&e.emails, email))
    }

    fn smime_anchors(&self) -> Vec<openssl::x509::X509> {
        self.smime
            .iter()
            .filter(|e| e.anchor)
            .map(|e| e.cert.clone())
            .collect()
    }
}

// ---------- import / export / generation ----------

#[derive(Debug, Default, Serialize)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub keys: Vec<String>,
}

/// Why an import stopped and what to ask the user.
pub const NEEDS_PASSWORD: &str = "NEEDS_PASSWORD";
pub const NEEDS_NEW_PASSWORD: &str = "NEEDS_NEW_PASSWORD";

/// Imports OpenPGP keys (armored or binary), certificates (PEM/DER) or a PKCS#12 identity.
///
/// `password` opens a PKCS#12 file, or protects an OpenPGP private key exported without one.
pub fn import_keys(store: &Store, data: &[u8], password: Option<&str>) -> Result<ImportReport> {
    let text = String::from_utf8_lossy(data);
    let mut report = ImportReport::default();
    let note = |r: &mut ImportReport, (_, inserted): (i64, bool), label: String| {
        if inserted {
            r.added += 1;
        } else {
            r.updated += 1;
        }
        r.keys.push(label);
    };
    if text.contains("-----BEGIN PGP") || !text.contains("-----BEGIN") && looks_like_pgp(data) {
        let keys = pgp::parse_keys(data)?;
        if keys.is_empty() {
            return Err(Error::Invalid("plik nie zawiera kluczy OpenPGP".into()));
        }
        for key in keys {
            match key {
                ::pgp::composed::PublicOrSecret::Public(public) => {
                    let meta = pgp::describe(&public);
                    let id = store.save_crypto_key(
                        "pgp",
                        &meta,
                        &pgp::public_bytes(&public)?,
                        None,
                        "import",
                    )?;
                    note(&mut report, id, meta.label);
                }
                ::pgp::composed::PublicOrSecret::Secret(mut secret) => {
                    if !pgp::is_protected(&secret) {
                        match password.filter(|p| !p.is_empty()) {
                            Some(p) if p.chars().count() >= 8 => pgp::protect(&mut secret, p)?,
                            Some(_) => {
                                return Err(Error::Invalid(
                                    "hasło do klucza musi mieć co najmniej 8 znaków".into(),
                                ))
                            }
                            None => return Err(Error::Invalid(NEEDS_NEW_PASSWORD.into())),
                        }
                    }
                    let public = secret.to_public_key();
                    let meta = pgp::describe(&public);
                    let id = store.save_crypto_key(
                        "pgp",
                        &meta,
                        &pgp::public_bytes(&public)?,
                        Some(&pgp::secret_bytes(&secret)?),
                        "import",
                    )?;
                    note(&mut report, id, meta.label);
                }
            }
        }
        return Ok(report);
    }
    if !text.contains("-----BEGIN") && smime::is_pkcs12(data) {
        let Some(password) = password else {
            return Err(Error::Invalid(NEEDS_PASSWORD.into()));
        };
        if password.is_empty() {
            return Err(Error::Invalid(
                "plik PKCS#12 bez hasła nie jest obsługiwany: wyeksportuj go z hasłem".into(),
            ));
        }
        let id = smime::open_pkcs12(data, password)?;
        let meta = smime::describe(&id.cert);
        let saved =
            store.save_crypto_key("smime", &meta, &smime::der(&id.cert)?, Some(data), "import")?;
        note(&mut report, saved, meta.label);
        for ca in &id.chain {
            let meta = smime::describe(ca);
            let saved = store.save_crypto_key("smime", &meta, &smime::der(ca)?, None, "import")?;
            note(&mut report, saved, meta.label);
        }
        return Ok(report);
    }
    if text.contains("PRIVATE KEY-----") {
        return Err(Error::Invalid(
            "klucz prywatny S/MIME zaimportuj jako plik PKCS#12 (.p12/.pfx) razem z certyfikatem"
                .into(),
        ));
    }
    for cert in smime::parse_certs(data)? {
        let meta = smime::describe(&cert);
        let saved = store.save_crypto_key("smime", &meta, &smime::der(&cert)?, None, "import")?;
        note(&mut report, saved, meta.label);
    }
    Ok(report)
}

/// Binary OpenPGP packets start with a packet tag byte (bit 7 set).
fn looks_like_pgp(data: &[u8]) -> bool {
    data.first().is_some_and(|b| b & 0x80 != 0)
        && pgp::parse_keys(data).is_ok_and(|k| !k.is_empty())
}

pub fn generate_pgp_key(
    store: &Store,
    name: &str,
    email: &str,
    passphrase: &str,
    algorithm: pgp::Algorithm,
) -> Result<KeyInfo> {
    save_generated(store, &pgp::generate(name, email, passphrase, algorithm)?)
}

/// Stores a key made by `pgp::generate` (generation can run without holding the store).
pub fn save_generated(store: &Store, secret: &::pgp::composed::SignedSecretKey) -> Result<KeyInfo> {
    let public = secret.to_public_key();
    let meta = pgp::describe(&public);
    let (id, _) = store.save_crypto_key(
        "pgp",
        &meta,
        &pgp::public_bytes(&public)?,
        Some(&pgp::secret_bytes(secret)?),
        "generated",
    )?;
    store
        .list_crypto_keys()?
        .into_iter()
        .find(|k| k.id == id)
        .ok_or_else(|| Error::Invalid("nie znaleziono klucza".into()))
}

/// The public part to give to correspondents: an armored OpenPGP key or a PEM certificate.
pub fn export_public(store: &Store, id: i64) -> Result<(String, String)> {
    let row = store.crypto_key_row(id)?;
    let short = row.fingerprint.chars().rev().take(8).collect::<String>();
    let short: String = short.chars().rev().collect();
    match row.kind.as_str() {
        "pgp" => Ok((
            format!("{short}.asc"),
            pgp::armored_public(&pgp::public_from_bytes(&row.public)?)?,
        )),
        _ => Ok((
            format!("{short}.pem"),
            smime::pem(&smime::from_der(&row.public)?)?,
        )),
    }
}

/// The private key for a backup elsewhere, still protected by its passphrase/password.
pub fn export_secret(store: &Store, id: i64) -> Result<(String, Vec<u8>)> {
    let row = store.crypto_key_row(id)?;
    let secret = row
        .secret
        .ok_or_else(|| Error::Invalid("ten klucz nie ma części prywatnej".into()))?;
    let short: String = row
        .fingerprint
        .chars()
        .skip(row.fingerprint.len().saturating_sub(8))
        .collect();
    match row.kind.as_str() {
        "pgp" => Ok((
            format!("{short}-secret.asc"),
            pgp::armored_secret(&pgp::secret_from_bytes(&secret)?)?.into_bytes(),
        )),
        _ => Ok((format!("{short}.p12"), secret)),
    }
}

/// Stores certificates carried by a valid S/MIME signature, so a reply can be encrypted.
pub fn collect_certs(store: &Store, certs: &[openssl::x509::X509]) -> Result<usize> {
    let mut added = 0;
    for cert in certs {
        let meta = smime::describe(cert);
        if meta.emails.is_empty() {
            continue;
        }
        let (_, inserted) =
            store.save_crypto_key("smime", &meta, &smime::der(cert)?, None, "signature")?;
        added += inserted as usize;
    }
    Ok(added)
}

/// Checks a key's passphrase without using it (to remember only a correct one).
pub fn check_passphrase(keyring: &Keyring, fingerprint: &str, passphrase: &str) -> bool {
    if let Some(e) = keyring.pgp.iter().find(|e| e.fingerprint == fingerprint) {
        return e
            .secret
            .as_ref()
            .is_some_and(|s| pgp::check_passphrase(s, passphrase));
    }
    keyring
        .smime
        .iter()
        .find(|e| e.fingerprint == fingerprint)
        .and_then(|e| e.p12.as_deref())
        .is_some_and(|p| smime::open_pkcs12(p, passphrase).is_ok())
}

// ---------- sending ----------

#[derive(Debug, Default, Serialize)]
pub struct Readiness {
    /// The key whose passphrase must be entered before sending.
    pub needs_passphrase: Option<NeedsPassphrase>,
    /// Recipients without a usable public key or certificate.
    pub missing: Vec<String>,
    /// A problem that no passphrase fixes (e.g. no private key for the sender).
    pub error: String,
}

fn needs(kind: &str, fingerprint: &str, label: String) -> NeedsPassphrase {
    NeedsPassphrase {
        kind: kind.into(),
        fingerprint: fingerprint.into(),
        label,
    }
}

/// What is missing before `request` can be applied to a message from `from` to `recipients`.
pub fn readiness(
    keyring: &Keyring,
    request: &SecurityRequest,
    from: &str,
    recipients: &[String],
    passphrases: &Passphrases,
) -> Readiness {
    let mut out = Readiness::default();
    if !request.active() {
        return out;
    }
    if request.sign {
        match request.scheme {
            Scheme::Pgp => match keyring.pgp_secret_for(from) {
                Some(e) if !passphrases.contains_key(&e.fingerprint) => {
                    out.needs_passphrase = Some(needs("pgp", &e.fingerprint, pgp::describe(&e.public).label));
                }
                Some(_) => {}
                None => out.error = format!("Brak klucza prywatnego OpenPGP dla {from}. Wygeneruj go lub zaimportuj w zakładce Klucze."),
            },
            Scheme::Smime => match keyring.smime_identity_for(from) {
                Some(e) if !passphrases.contains_key(&e.fingerprint) => {
                    out.needs_passphrase = Some(needs("smime", &e.fingerprint, smime::describe(&e.cert).label));
                }
                Some(_) => {}
                None => out.error = format!("Brak certyfikatu S/MIME z kluczem prywatnym dla {from}. Zaimportuj plik .p12 w zakładce Klucze."),
            },
        }
    }
    if request.encrypt {
        for r in recipients {
            let email = address_of(r);
            let found = match request.scheme {
                Scheme::Pgp => keyring.pgp_public_for(&email).is_some(),
                Scheme::Smime => keyring.smime_cert_for(&email).is_some(),
            };
            if !found && !out.missing.contains(&email) {
                out.missing.push(email);
            }
        }
    }
    out
}

/// `Jan <jan@example.org>` → `jan@example.org`.
pub fn address_of(recipient: &str) -> String {
    pgp::uid_email(recipient).unwrap_or_else(|| recipient.trim().to_lowercase())
}

/// Signs and/or encrypts the MIME entity `inner` (headers + body, CRLF). Returns the entity
/// that replaces it in the outgoing message.
pub fn protect(
    inner: &[u8],
    request: &SecurityRequest,
    from: &str,
    recipients: &[String],
    keyring: &Keyring,
    passphrases: &Passphrases,
) -> Result<Vec<u8>> {
    let ready = readiness(keyring, request, from, recipients, passphrases);
    if !ready.error.is_empty() {
        return Err(Error::Invalid(ready.error));
    }
    if let Some(n) = ready.needs_passphrase {
        return Err(Error::Invalid(format!("Podaj hasło do klucza {}", n.label)));
    }
    if !ready.missing.is_empty() {
        return Err(Error::Invalid(format!(
            "Brak klucza publicznego lub certyfikatu dla: {}",
            ready.missing.join(", ")
        )));
    }
    let inner = mime::canonical_crlf(inner);
    match request.scheme {
        Scheme::Pgp => {
            let signer = if request.sign {
                let e = keyring
                    .pgp_secret_for(from)
                    .ok_or_else(|| Error::Invalid("brak klucza prywatnego".into()))?;
                Some((
                    e.secret.as_ref().unwrap(),
                    passphrases[&e.fingerprint].as_str(),
                ))
            } else {
                None
            };
            if !request.encrypt {
                let (key, pass) = signer.unwrap();
                let sig = pgp::sign_detached(key, pass, &inner)?;
                let part = format!(
                    "Content-Type: application/pgp-signature; name=\"signature.asc\"\r\nContent-Description: OpenPGP digital signature\r\nContent-Disposition: attachment; filename=\"signature.asc\"\r\n\r\n{}",
                    sig.replace("\r\n", "\n").replace('\n', "\r\n").trim_end()
                );
                return Ok(mime::signed_entity(
                    &inner,
                    "application/pgp-signature",
                    "pgp-sha256",
                    "This is an OpenPGP/MIME signed message (RFC 4880 and 3156)",
                    &part,
                ));
            }
            let mut keys: Vec<&::pgp::composed::SignedPublicKey> = Vec::new();
            for r in recipients {
                keys.push(&keyring.pgp_public_for(&address_of(r)).unwrap().public);
            }
            if let Some(own) = keyring.pgp_public_for(from) {
                keys.push(&own.public);
            }
            let armored = pgp::encrypt(&inner, &keys, signer)?;
            let b = mime::boundary("=_bmenc_");
            Ok(format!(
                "Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\";\r\n boundary=\"{b}\"\r\n\r\nThis is an OpenPGP/MIME encrypted message (RFC 4880 and 3156)\r\n--{b}\r\nContent-Type: application/pgp-encrypted\r\nContent-Description: PGP/MIME version identification\r\n\r\nVersion: 1\r\n\r\n--{b}\r\nContent-Type: application/octet-stream; name=\"encrypted.asc\"\r\nContent-Description: OpenPGP encrypted message\r\nContent-Disposition: inline; filename=\"encrypted.asc\"\r\n\r\n{}\r\n--{b}--\r\n",
                armored.replace("\r\n", "\n").replace('\n', "\r\n").trim_end()
            )
            .into_bytes())
        }
        Scheme::Smime => {
            let mut entity = inner;
            if request.sign {
                let e = keyring
                    .smime_identity_for(from)
                    .ok_or_else(|| Error::Invalid("brak certyfikatu z kluczem prywatnym".into()))?;
                let id =
                    smime::open_pkcs12(e.p12.as_deref().unwrap(), &passphrases[&e.fingerprint])?;
                let sig = smime::sign_detached(&id, &entity)?;
                let part = format!(
                    "Content-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"smime.p7s\"\r\nContent-Description: S/MIME Cryptographic Signature\r\n\r\n{}",
                    mime::base64_lines(&sig).trim_end()
                );
                entity = mime::signed_entity(
                    &entity,
                    "application/pkcs7-signature",
                    "sha-256",
                    "This is an S/MIME signed message",
                    &part,
                );
            }
            if request.encrypt {
                let mut certs = Vec::new();
                for r in recipients {
                    certs.push(keyring.smime_cert_for(&address_of(r)).unwrap().cert.clone());
                }
                if let Some(own) = keyring
                    .smime_identity_for(from)
                    .or_else(|| keyring.smime_cert_for(from))
                {
                    certs.push(own.cert.clone());
                }
                let der = smime::encrypt(&entity, &certs)?;
                entity = format!(
                    "Content-Type: application/pkcs7-mime; smime-type=enveloped-data; name=\"smime.p7m\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"smime.p7m\"\r\nContent-Description: S/MIME Encrypted Message\r\n\r\n{}",
                    mime::base64_lines(&der)
                )
                .into_bytes();
            }
            Ok(entity)
        }
    }
}

// ---------- receiving ----------

/// The kind of protection a fetched message carries, if any (decides whether its raw
/// form is kept for checking and decrypting later).
pub fn detect(raw: &[u8], body_text: &str) -> Option<&'static str> {
    let (header, _) = mime::split(raw);
    let ct = mime::content_type(header);
    let protocol = ct
        .param("protocol")
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ct.mime.as_str() {
        "multipart/signed" if protocol.contains("pgp") => Some("pgp"),
        "multipart/signed" if protocol.contains("pkcs7") => Some("smime"),
        "multipart/encrypted" if protocol.contains("pgp") => Some("pgp"),
        "application/pkcs7-mime" | "application/x-pkcs7-mime" => Some("smime"),
        _ if body_text.contains("-----BEGIN PGP MESSAGE-----")
            || body_text.contains("-----BEGIN PGP SIGNED MESSAGE-----") =>
        {
            Some("pgp-inline")
        }
        _ => None,
    }
}

/// True when the content can only be read after decryption.
pub fn is_encrypted(raw: &[u8], body_text: &str) -> bool {
    let (header, _) = mime::split(raw);
    let ct = mime::content_type(header);
    match ct.mime.as_str() {
        "multipart/encrypted" => true,
        "application/pkcs7-mime" | "application/x-pkcs7-mime" => !ct
            .param("smime-type")
            .is_some_and(|t| t.eq_ignore_ascii_case("signed-data")),
        _ => body_text.contains("-----BEGIN PGP MESSAGE-----"),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenedAttachment {
    pub filename: String,
    pub content_type: String,
    pub size: usize,
    pub content_base64: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Opened {
    pub kind: String,
    pub encrypted: bool,
    pub decrypted: bool,
    pub signatures: Vec<SignatureReport>,
    pub needs_passphrase: Option<NeedsPassphrase>,
    pub error: String,
    /// Set when the content differs from the stored copy (decrypted or opaque signed).
    pub body_text: Option<String>,
    pub body_html: Option<String>,
    pub attachments: Vec<OpenedAttachment>,
    /// Inline PGP: the message had text outside the encrypted or signed block. That text is not
    /// protected (anyone could have added it around a copied block), so it is left out of
    /// `body_text` and the reader says so.
    pub unprotected_text: bool,
    /// S/MIME certificates from valid signatures (to collect into the store).
    #[serde(skip)]
    pub collected: Vec<openssl::x509::X509>,
}

struct Ctx<'a> {
    keyring: &'a Keyring,
    passphrases: &'a Passphrases,
}

/// Checks signatures and decrypts a stored message. Never asks anything itself: when a
/// passphrase is needed it says which one in `needs_passphrase`.
pub fn open(
    raw: &[u8],
    kind: &str,
    from_email: &str,
    keyring: &Keyring,
    passphrases: &Passphrases,
) -> Opened {
    let ctx = Ctx {
        keyring,
        passphrases,
    };
    let mut out = Opened {
        kind: kind.into(),
        ..Default::default()
    };
    if kind == "pgp-inline" {
        open_inline(raw, &ctx, &mut out);
    } else {
        let mut changed = false;
        match walk(raw, 0, &ctx, &mut out, &mut changed) {
            Ok(Some(inner)) if changed => fill_content(&inner, &mut out),
            Ok(_) => {}
            Err(e) => out.error = e.to_string(),
        }
    }
    let from = from_email.trim().to_lowercase();
    for s in &mut out.signatures {
        s.sender_matches = s.emails.contains(&from);
        if s.status == SigStatus::Valid && !s.sender_matches && s.detail.is_empty() {
            s.detail = format!("podpis złożył inny adres niż nadawca ({from})");
        }
    }
    out
}

fn fill_content(entity: &[u8], out: &mut Opened) {
    use base64::Engine;
    // A bare entity has no From/Date; mail-parser reads its body all the same.
    match crate::parse::parse_message(entity) {
        Ok(parsed) => {
            out.body_text = Some(parsed.body_text);
            out.body_html = parsed.body_html;
            out.attachments = parsed
                .attachments
                .into_iter()
                .filter(|a| !is_signature_type(&a.content_type))
                .map(|a| OpenedAttachment {
                    size: a.size,
                    content_base64: base64::engine::general_purpose::STANDARD
                        .encode(a.content.unwrap_or_default()),
                    filename: a.filename,
                    content_type: a.content_type,
                })
                .collect();
        }
        Err(e) => out.error = e.to_string(),
    }
}

pub(crate) fn is_signature_type(content_type: &str) -> bool {
    matches!(
        content_type.to_ascii_lowercase().as_str(),
        "application/pgp-signature"
            | "application/pkcs7-signature"
            | "application/x-pkcs7-signature"
    )
}

fn walk(
    entity: &[u8],
    depth: usize,
    ctx: &Ctx,
    out: &mut Opened,
    changed: &mut bool,
) -> Result<Option<Vec<u8>>> {
    if depth > 6 {
        return Err(Error::Invalid("zbyt głęboko zagnieżdżona wiadomość".into()));
    }
    let (header, body) = mime::split(entity);
    let ct = mime::content_type(header);
    let protocol = ct
        .param("protocol")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_p7m = matches!(
        ct.mime.as_str(),
        "application/pkcs7-mime" | "application/x-pkcs7-mime"
    ) || ct.mime == "application/octet-stream"
        && ct
            .param("name")
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".p7m"));
    match ct.mime.as_str() {
        "multipart/signed" => {
            let boundary = ct
                .param("boundary")
                .ok_or_else(|| Error::Invalid("brak granicy części".into()))?;
            let parts = mime::parts(body, boundary);
            if parts.len() < 2 {
                return Err(Error::Invalid("niekompletna podpisana wiadomość".into()));
            }
            let signed = mime::canonical_crlf(parts[0]);
            let (sh, sb) = mime::split(parts[1]);
            let signature = mime::decode_body(sh, sb);
            let mut report = if protocol.contains("pgp") {
                pgp::verify_detached(&signed, &signature, &ctx.keyring.pgp_publics())
            } else {
                let (report, certs) =
                    smime::verify_detached(&signed, &signature, &ctx.keyring.smime_anchors());
                if report.status == SigStatus::Valid {
                    out.collected.extend(certs);
                }
                report
            };
            report.kind = if protocol.contains("pgp") {
                "pgp"
            } else {
                "smime"
            }
            .into();
            out.signatures.push(report);
            walk(parts[0], depth + 1, ctx, out, changed)
        }
        "multipart/encrypted" if protocol.contains("pgp") => {
            out.encrypted = true;
            *changed = true;
            let boundary = ct
                .param("boundary")
                .ok_or_else(|| Error::Invalid("brak granicy części".into()))?;
            let parts = mime::parts(body, boundary);
            let part = parts
                .get(1)
                .ok_or_else(|| Error::Invalid("brak zaszyfrowanej części".into()))?;
            let (ph, pb) = mime::split(part);
            let data = mime::decode_body(ph, pb);
            match decrypt_pgp(&data, ctx, out)? {
                Some(plain) => walk(&plain, depth + 1, ctx, out, changed),
                None => Ok(None),
            }
        }
        _ if is_p7m => {
            *changed = true;
            let der = mime::decode_body(header, body);
            if smime::is_enveloped(&der) {
                out.encrypted = true;
                match decrypt_smime(&der, ctx, out)? {
                    Some(plain) => walk(&plain, depth + 1, ctx, out, changed),
                    None => Ok(None),
                }
            } else {
                let (content, mut report, certs) =
                    smime::verify_opaque(&der, &ctx.keyring.smime_anchors())?;
                if report.status == SigStatus::Valid {
                    out.collected.extend(certs);
                }
                report.kind = "smime".into();
                out.signatures.push(report);
                walk(&content, depth + 1, ctx, out, changed)
            }
        }
        _ => Ok(Some(entity.to_vec())),
    }
}

fn lookup<'a>(ctx: &'a Ctx) -> impl Fn(&str) -> Option<String> + 'a {
    move |fp: &str| ctx.passphrases.get(fp).cloned()
}

fn decrypt_pgp(data: &[u8], ctx: &Ctx, out: &mut Opened) -> Result<Option<Vec<u8>>> {
    let secrets = ctx.keyring.pgp_secrets();
    match pgp::decrypt(data, &secrets, &lookup(ctx), &ctx.keyring.pgp_publics())? {
        pgp::Decrypted::NeedsPassphrase(n) => {
            out.needs_passphrase = Some(n);
            Ok(None)
        }
        pgp::Decrypted::Plain { data, signatures } => {
            out.decrypted = true;
            out.signatures.extend(signatures.into_iter().map(|mut s| {
                s.kind = "pgp".into();
                s
            }));
            Ok(Some(data))
        }
    }
}

fn decrypt_smime(der: &[u8], ctx: &Ctx, out: &mut Opened) -> Result<Option<Vec<u8>>> {
    let identities: Vec<&SmimeEntry> = ctx
        .keyring
        .smime
        .iter()
        .filter(|e| e.p12.is_some())
        .collect();
    if identities.is_empty() {
        return Err(Error::Invalid(
            "brak certyfikatu S/MIME z kluczem prywatnym: zaimportuj plik .p12 w zakładce Klucze"
                .into(),
        ));
    }
    let mut last_error = None;
    for e in &identities {
        let Some(pass) = ctx.passphrases.get(&e.fingerprint) else {
            continue;
        };
        let id = smime::open_pkcs12(e.p12.as_deref().unwrap(), pass)?;
        match smime::decrypt(der, &id) {
            Ok(plain) => {
                out.decrypted = true;
                return Ok(Some(plain));
            }
            Err(err) => last_error = Some(err),
        }
    }
    if let Some(e) = identities
        .iter()
        .find(|e| !ctx.passphrases.contains_key(&e.fingerprint))
    {
        out.needs_passphrase = Some(needs(
            "smime",
            &e.fingerprint,
            smime::describe(&e.cert).label,
        ));
        return Ok(None);
    }
    Err(last_error.unwrap_or_else(|| Error::Invalid("nie można odszyfrować wiadomości".into())))
}

fn open_inline(raw: &[u8], ctx: &Ctx, out: &mut Opened) {
    let parsed = match crate::parse::parse_message(raw) {
        Ok(p) => p,
        Err(e) => {
            out.error = e.to_string();
            return;
        }
    };
    let mut text = parsed.body_text;
    let begin = "-----BEGIN PGP MESSAGE-----";
    let end = "-----END PGP MESSAGE-----";
    if let (Some(a), Some(b)) = (text.find(begin), text.find(end)) {
        out.encrypted = true;
        let block = text[a..b + end.len()].to_string();
        match decrypt_pgp(block.as_bytes(), ctx, out) {
            Ok(Some(plain)) => {
                // Only the decrypted block is shown: text around it was not encrypted, so it may
                // come from whoever pasted a copied block into their own message.
                if has_text_outside(&text, a, b + end.len()) {
                    out.unprotected_text = true;
                }
                text = String::from_utf8_lossy(&plain).replace("\r\n", "\n");
                out.body_text = Some(text.clone());
            }
            Ok(None) => return,
            Err(e) => {
                out.error = e.to_string();
                return;
            }
        }
    }
    if let Some((shown, mut report, outside)) =
        pgp::verify_cleartext(&text, &ctx.keyring.pgp_publics())
    {
        if outside {
            out.unprotected_text = true;
        }
        report.kind = "pgp".into();
        out.signatures.push(report);
        out.body_text = Some(shown);
    }
}

/// True when `text` has anything but white space before `start` or after `end`.
pub(crate) fn has_text_outside(text: &str, start: usize, end: usize) -> bool {
    !text[..start].trim().is_empty() || !text[end..].trim().is_empty()
}

#[cfg(test)]
mod tests;
