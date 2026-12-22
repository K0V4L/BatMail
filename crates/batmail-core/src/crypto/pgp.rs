//! OpenPGP (RFC 9580 / 4880, PGP/MIME RFC 3156) on top of rPGP.

use super::{now_ts, KeyMeta, NeedsPassphrase, SigStatus, SignatureReport};
use crate::{Error, Result};
use ::pgp::{
    composed::{
        ArmorOptions, CleartextSignedMessage, Deserializable, DetachedSignature, EncryptionCaps,
        Esk, KeyType, Message, MessageBuilder, PublicOrSecret, SecretKeyParamsBuilder,
        SignedPublicKey, SignedPublicSubKey, SignedSecretKey, SubkeyParamsBuilder,
    },
    crypto::{ecc_curve::ECCCurve, hash::HashAlgorithm, sym::SymmetricKeyAlgorithm},
    packet::Signature,
    types::{KeyDetails, Password, SigningKey, Timestamp},
};

fn err(context: &str, e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{context}: {e}"))
}

pub fn hex(id: impl AsRef<[u8]>) -> String {
    id.as_ref().iter().map(|b| format!("{b:02X}")).collect()
}

/// Every key in an armored or binary keyring/export.
pub fn parse_keys(data: &[u8]) -> Result<Vec<PublicOrSecret>> {
    let text = String::from_utf8_lossy(data);
    let keys: Vec<_> = if text.contains("-----BEGIN PGP") {
        // A file may hold several armored blocks (e.g. a public and a private key).
        let mut out = Vec::new();
        for block in armor_blocks(&text) {
            let (iter, _) = PublicOrSecret::from_armor_many(block.as_bytes())
                .map_err(|e| err("nieprawidłowy klucz OpenPGP", e))?;
            for k in iter {
                out.push(k.map_err(|e| err("nieprawidłowy klucz OpenPGP", e))?);
            }
        }
        out
    } else {
        PublicOrSecret::from_bytes_many(std::io::Cursor::new(data.to_vec()))
            .map_err(|e| err("nieprawidłowy klucz OpenPGP", e))?
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| err("nieprawidłowy klucz OpenPGP", e))?
    };
    for k in &keys {
        k.verify_bindings()
            .map_err(|e| err("podpisy klucza OpenPGP są nieprawidłowe", e))?;
    }
    Ok(keys)
}

fn armor_blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with("-----BEGIN PGP ") {
            current = Some(String::new());
        }
        if let Some(c) = current.as_mut() {
            c.push_str(line);
            c.push('\n');
        }
        if line.starts_with("-----END PGP ") {
            if let Some(c) = current.take() {
                out.push(c);
            }
        }
    }
    out
}

pub fn public_from_bytes(data: &[u8]) -> Result<SignedPublicKey> {
    SignedPublicKey::from_bytes(data).map_err(|e| err("uszkodzony klucz publiczny", e))
}

pub fn secret_from_bytes(data: &[u8]) -> Result<SignedSecretKey> {
    SignedSecretKey::from_bytes(data).map_err(|e| err("uszkodzony klucz prywatny", e))
}

pub fn public_bytes(key: &SignedPublicKey) -> Result<Vec<u8>> {
    use ::pgp::ser::Serialize;
    key.to_bytes().map_err(|e| err("zapis klucza", e))
}

pub fn secret_bytes(key: &SignedSecretKey) -> Result<Vec<u8>> {
    use ::pgp::ser::Serialize;
    key.to_bytes().map_err(|e| err("zapis klucza", e))
}

pub fn armored_public(key: &SignedPublicKey) -> Result<String> {
    key.to_armored_string(ArmorOptions::default())
        .map_err(|e| err("zapis klucza", e))
}

pub fn armored_secret(key: &SignedSecretKey) -> Result<String> {
    key.to_armored_string(ArmorOptions::default())
        .map_err(|e| err("zapis klucza", e))
}

/// The address in a user ID such as `Jan Kowalski <jan@example.org>`.
pub fn uid_email(uid: &str) -> Option<String> {
    let candidate = match (uid.rfind('<'), uid.rfind('>')) {
        (Some(a), Some(b)) if b > a => &uid[a + 1..b],
        _ => uid.trim(),
    };
    candidate
        .contains('@')
        .then(|| candidate.trim().to_lowercase())
}

fn latest<'a>(sigs: impl IntoIterator<Item = &'a Signature>) -> Option<&'a Signature> {
    sigs.into_iter()
        .max_by_key(|s| s.created().map(|t| t.as_secs()).unwrap_or(0))
}

fn expiry(created: Timestamp, sig: Option<&Signature>) -> Option<i64> {
    use ::pgp::types::ExpirationDuration;
    match sig?.key_expiration_time()? {
        ExpirationDuration::NoExpiration => None,
        ExpirationDuration::Expiring { duration } => {
            Some(created.as_secs() as i64 + duration.get() as i64)
        }
    }
}

fn primary_sig(key: &SignedPublicKey) -> Option<&Signature> {
    let users = &key.details.users;
    let user = users
        .iter()
        .find(|u| u.signatures.iter().any(|s| s.is_primary()))
        .or(users.first());
    latest(user.map(|u| u.signatures.iter()).into_iter().flatten())
        .or_else(|| latest(&key.details.direct_signatures))
}

fn alive(expires: Option<i64>) -> bool {
    expires.is_none_or(|e| e > now_ts())
}

fn subkey_usable(sub: &SignedPublicSubKey, encrypt: bool) -> bool {
    let Some(sig) = latest(&sub.signatures) else {
        return false;
    };
    if sig.typ() == Some(::pgp::packet::SignatureType::SubkeyRevocation) {
        return false;
    }
    let flags = sig.key_flags();
    let ok = if encrypt {
        flags.encrypt_comms() || flags.encrypt_storage()
    } else {
        flags.sign()
    };
    ok && alive(expiry(sub.key.created_at(), Some(sig)))
}

pub fn describe(key: &SignedPublicKey) -> KeyMeta {
    let sig = primary_sig(key);
    let mut emails: Vec<String> = Vec::new();
    let mut label = String::new();
    for user in &key.details.users {
        let uid = String::from_utf8_lossy(user.id.id()).to_string();
        if label.is_empty() || user.signatures.iter().any(|s| s.is_primary()) {
            label = uid.clone();
        }
        if let Some(e) = uid_email(&uid) {
            if !emails.contains(&e) {
                emails.push(e);
            }
        }
    }
    let primary_flags = sig.map(|s| s.key_flags());
    let can_encrypt = key.public_subkeys.iter().any(|s| subkey_usable(s, true))
        || primary_flags.as_ref().is_some_and(|f| f.encrypt_comms())
            && key.primary_key.algorithm().can_encrypt();
    let can_sign = key.public_subkeys.iter().any(|s| subkey_usable(s, false))
        || primary_flags.as_ref().is_some_and(|f| f.sign());
    let expires_ts = expiry(key.primary_key.created_at(), sig);
    KeyMeta {
        fingerprint: hex(key.fingerprint()),
        emails,
        label,
        algorithm: format!("{:?}", key.primary_key.algorithm()),
        created_ts: key.primary_key.created_at().as_secs() as i64,
        expires_ts,
        can_sign,
        can_encrypt,
        revoked: !key.details.revocation_signatures.is_empty(),
    }
}

/// Key IDs (16 hex digits) of the primary key and every subkey.
pub fn key_ids(key: &SignedPublicKey) -> Vec<String> {
    std::iter::once(hex(key.primary_key.legacy_key_id()))
        .chain(
            key.public_subkeys
                .iter()
                .map(|s| hex(s.key.legacy_key_id())),
        )
        .collect()
}

pub fn is_protected(key: &SignedSecretKey) -> bool {
    use ::pgp::types::SecretParams;
    matches!(key.primary_key.secret_params(), SecretParams::Encrypted(_))
        && key
            .secret_subkeys
            .iter()
            .all(|s| matches!(s.key.secret_params(), SecretParams::Encrypted(_)))
}

/// Encrypts a key that was exported without a passphrase, so it is never stored in the clear.
pub fn protect(key: &mut SignedSecretKey, passphrase: &str) -> Result<()> {
    let mut rng = rand::rng();
    let pw = Password::from(passphrase);
    key.primary_key
        .set_password(&mut rng, &pw)
        .map_err(|e| err("zabezpieczenie klucza hasłem", e))?;
    for sub in &mut key.secret_subkeys {
        sub.key
            .set_password(&mut rng, &pw)
            .map_err(|e| err("zabezpieczenie klucza hasłem", e))?;
    }
    Ok(())
}

pub fn check_passphrase(key: &SignedSecretKey, passphrase: &str) -> bool {
    key.primary_key
        .unlock(&Password::from(passphrase), |_, _| Ok(()))
        .is_ok_and(|r| r.is_ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    /// RSA 3072: readable by every OpenPGP program, including older ones.
    Rsa,
    /// Ed25519 + Curve25519 (v4): short and fast; needs GnuPG 2.1+ or similar.
    Ed25519,
}

pub fn generate(
    name: &str,
    email: &str,
    passphrase: &str,
    algorithm: Algorithm,
) -> Result<SignedSecretKey> {
    if passphrase.chars().count() < 8 {
        return Err(Error::Invalid(
            "hasło do klucza musi mieć co najmniej 8 znaków".into(),
        ));
    }
    if !email.contains('@')
        || email.contains(['<', '>', '\r', '\n'])
        || name.contains(['<', '>', '\r', '\n'])
    {
        return Err(Error::Invalid("niepoprawny adres e-mail lub nazwa".into()));
    }
    let uid = if name.trim().is_empty() {
        format!("<{}>", email.trim())
    } else {
        format!("{} <{}>", name.trim(), email.trim())
    };
    let (primary, sign, enc) = match algorithm {
        Algorithm::Rsa => (KeyType::Rsa(3072), KeyType::Rsa(3072), KeyType::Rsa(3072)),
        Algorithm::Ed25519 => (
            KeyType::Ed25519Legacy,
            KeyType::Ed25519Legacy,
            KeyType::ECDH(ECCCurve::Curve25519Legacy),
        ),
    };
    let pass = Some(passphrase.to_string());
    let build = |e: ::pgp::composed::SubkeyParamsBuilderError| err("generowanie klucza", e);
    let mut signkey = SubkeyParamsBuilder::default();
    signkey
        .key_type(sign)
        .can_sign(true)
        .can_encrypt(EncryptionCaps::None)
        .passphrase(pass.clone());
    let mut enckey = SubkeyParamsBuilder::default();
    enckey
        .key_type(enc)
        .can_sign(false)
        .can_encrypt(EncryptionCaps::All)
        .passphrase(pass.clone());
    let mut params = SecretKeyParamsBuilder::default();
    params
        .key_type(primary)
        .can_certify(true)
        .can_sign(false)
        .can_encrypt(EncryptionCaps::None)
        .primary_user_id(uid)
        .passphrase(pass)
        .preferred_symmetric_algorithms(
            vec![SymmetricKeyAlgorithm::AES256, SymmetricKeyAlgorithm::AES128].into(),
        )
        .preferred_hash_algorithms(vec![HashAlgorithm::Sha256, HashAlgorithm::Sha512].into())
        .subkeys(vec![
            signkey.build().map_err(build)?,
            enckey.build().map_err(build)?,
        ]);
    let mut rng = rand::rng();
    params
        .build()
        .map_err(|e| err("generowanie klucza", e))?
        .generate(&mut rng)
        .map_err(|e| err("generowanie klucza", e))
}

enum Signer<'a> {
    Primary(&'a ::pgp::packet::SecretKey),
    Sub(&'a ::pgp::packet::SecretSubkey),
}

impl Signer<'_> {
    fn as_dyn(&self) -> &dyn SigningKey {
        match self {
            Signer::Primary(k) => *k,
            Signer::Sub(k) => *k,
        }
    }
}

fn signing_key(key: &SignedSecretKey) -> Signer<'_> {
    let public = key.to_public_key();
    for (secret, public) in key.secret_subkeys.iter().zip(&public.public_subkeys) {
        if subkey_usable(public, false) {
            return Signer::Sub(&secret.key);
        }
    }
    Signer::Primary(&key.primary_key)
}

fn wrong_passphrase(e: impl std::fmt::Display) -> Error {
    let text = e.to_string();
    if text.to_lowercase().contains("password")
        || text.contains("decrypt")
        || text.contains("checksum")
    {
        Error::Invalid("nieprawidłowe hasło do klucza prywatnego".into())
    } else {
        err("podpisywanie", text)
    }
}

/// Armored detached signature over `data` (already canonical, see RFC 3156 § 5).
pub fn sign_detached(key: &SignedSecretKey, passphrase: &str, data: &[u8]) -> Result<String> {
    if !check_passphrase(key, passphrase) {
        return Err(Error::Invalid(
            "nieprawidłowe hasło do klucza prywatnego".into(),
        ));
    }
    let mut rng = rand::rng();
    let pw = Password::from(passphrase);
    let sig = match signing_key(key) {
        Signer::Primary(k) => {
            DetachedSignature::sign_binary_data(&mut rng, k, &pw, HashAlgorithm::Sha256, data)
        }
        Signer::Sub(k) => {
            DetachedSignature::sign_binary_data(&mut rng, k, &pw, HashAlgorithm::Sha256, data)
        }
    }
    .map_err(wrong_passphrase)?;
    sig.to_armored_string(ArmorOptions::default())
        .map_err(|e| err("podpisywanie", e))
}

fn encryption_targets(key: &SignedPublicKey) -> Vec<&SignedPublicSubKey> {
    key.public_subkeys
        .iter()
        .filter(|s| subkey_usable(s, true))
        .collect()
}

/// Armored message encrypted to every recipient (and signed inside, when a signer is given).
pub fn encrypt(
    data: &[u8],
    recipients: &[&SignedPublicKey],
    signer: Option<(&SignedSecretKey, &str)>,
) -> Result<String> {
    let mut rng = rand::rng();
    if let Some((key, pass)) = signer {
        if !check_passphrase(key, pass) {
            return Err(Error::Invalid(
                "nieprawidłowe hasło do klucza prywatnego".into(),
            ));
        }
    }
    let mut builder = MessageBuilder::from_bytes("", data.to_vec())
        .seipd_v1(&mut rng, SymmetricKeyAlgorithm::AES256);
    for r in recipients {
        let targets = encryption_targets(r);
        if targets.is_empty() {
            if r.primary_key.algorithm().can_encrypt() {
                builder
                    .encrypt_to_key(&mut rng, &r.primary_key)
                    .map_err(|e| err("szyfrowanie", e))?;
                continue;
            }
            return Err(Error::Invalid(format!(
                "klucz {} nie może służyć do szyfrowania (wygasł, został unieważniony lub nie ma podklucza szyfrującego)",
                describe(r).label
            )));
        }
        for t in targets {
            builder
                .encrypt_to_key(&mut rng, t)
                .map_err(|e| err("szyfrowanie", e))?;
        }
    }
    let signer = signer.map(|(key, pass)| (signing_key(key), pass));
    if let Some((key, pass)) = &signer {
        builder.sign(key.as_dyn(), Password::from(*pass), HashAlgorithm::Sha256);
    }
    builder
        .to_armored_string(&mut rng, ArmorOptions::default())
        .map_err(wrong_passphrase)
}

/// Finds which stored key made `sig` and checks it.
fn check_signature(
    sig_issuers: (Vec<String>, Vec<String>),
    created: i64,
    keys: &[&SignedPublicKey],
    verify: &dyn Fn(&SignedPublicKey) -> bool,
) -> SignatureReport {
    let (ids, fps) = sig_issuers;
    let key_id = ids.first().cloned().unwrap_or_default();
    let owner = keys.iter().find(|k| {
        key_ids(k).iter().any(|id| ids.contains(id))
            || std::iter::once(hex(k.fingerprint()))
                .chain(k.public_subkeys.iter().map(|s| hex(s.key.fingerprint())))
                .any(|fp| fps.contains(&fp))
    });
    let Some(key) = owner else {
        return SignatureReport {
            status: SigStatus::UnknownKey,
            key_id,
            created_ts: created,
            detail: "brak klucza publicznego nadawcy w pęku kluczy".into(),
            ..Default::default()
        };
    };
    let meta = describe(key);
    let valid = verify(key);
    let mut report = SignatureReport {
        status: if valid {
            SigStatus::Valid
        } else {
            SigStatus::Invalid
        },
        signer: meta.label.clone(),
        emails: meta.emails.clone(),
        fingerprint: meta.fingerprint.clone(),
        key_id,
        created_ts: created,
        ..Default::default()
    };
    if valid && meta.revoked {
        report.status = SigStatus::Invalid;
        report.detail = "klucz nadawcy został unieważniony".into();
    } else if valid && meta.expires_ts.is_some_and(|e| e < created) {
        report.detail = "klucz nadawcy wygasł przed złożeniem podpisu".into();
        report.status = SigStatus::Invalid;
    } else if !valid {
        report.detail = "treść została zmieniona albo podpis jest uszkodzony".into();
    }
    report
}

fn issuers(sig: &Signature) -> (Vec<String>, Vec<String>) {
    (
        sig.issuer_key_id().iter().map(hex).collect(),
        sig.issuer_fingerprint().iter().map(hex).collect(),
    )
}

pub fn verify_detached(
    data: &[u8],
    signature: &[u8],
    keys: &[&SignedPublicKey],
) -> SignatureReport {
    let text = String::from_utf8_lossy(signature);
    let parsed = if text.contains("-----BEGIN PGP SIGNATURE") {
        DetachedSignature::from_string(&text).map(|(s, _)| s)
    } else {
        DetachedSignature::from_bytes(signature)
    };
    let sig = match parsed {
        Ok(s) => s,
        Err(e) => {
            return SignatureReport {
                status: SigStatus::Error,
                detail: format!("nie można odczytać podpisu: {e}"),
                ..Default::default()
            }
        }
    };
    let created = sig
        .signature
        .created()
        .map(|t| t.as_secs() as i64)
        .unwrap_or(0);
    check_signature(issuers(&sig.signature), created, keys, &|key| {
        sig.verify(&key.primary_key, data).is_ok()
            || key
                .public_subkeys
                .iter()
                .any(|s| sig.verify(&s.key, data).is_ok())
    })
}

/// Text of an inline `-----BEGIN PGP SIGNED MESSAGE-----` block and its signature check.
/// Checks the first cleartext-signed block in `text`. Returns only the signed text (what the
/// signature covers), the report, and whether `text` had anything else around the block.
pub fn verify_cleartext(
    text: &str,
    keys: &[&SignedPublicKey],
) -> Option<(String, SignatureReport, bool)> {
    let start = text.find("-----BEGIN PGP SIGNED MESSAGE-----")?;
    let end_marker = "-----END PGP SIGNATURE-----";
    let end = text[start..].find(end_marker)? + start + end_marker.len();
    let block = &text[start..end];
    let outside = super::has_text_outside(text, start, end);
    let (msg, _) = match CleartextSignedMessage::from_string(block) {
        Ok(m) => m,
        Err(e) => {
            return Some((
                text.to_string(),
                SignatureReport {
                    status: SigStatus::Error,
                    detail: format!("nie można odczytać podpisu: {e}"),
                    ..Default::default()
                },
                false,
            ))
        }
    };
    let sig = msg.signatures().first()?;
    let created = sig.created().map(|t| t.as_secs() as i64).unwrap_or(0);
    let report = check_signature(issuers(sig), created, keys, &|key| {
        msg.verify(&key.primary_key).is_ok()
            || key
                .public_subkeys
                .iter()
                .any(|s| msg.verify(&s.key).is_ok())
    });
    // Text around the block is not covered by the signature: anyone could have added it to a
    // copy of a signed message, so it is never shown as if it were signed.
    Some((msg.text().to_string(), report, outside))
}

pub enum Decrypted {
    Plain {
        data: Vec<u8>,
        signatures: Vec<SignatureReport>,
    },
    NeedsPassphrase(NeedsPassphrase),
}

/// Secret keys the message is encrypted to, in the order of its recipient list.
pub fn recipients_of<'k>(
    armored_or_binary: &[u8],
    secrets: &'k [(String, SignedSecretKey)],
) -> Result<Vec<&'k (String, SignedSecretKey)>> {
    let msg = parse_message(armored_or_binary)?;
    let Message::Encrypted { esk, .. } = &msg else {
        return Err(Error::Invalid(
            "to nie jest zaszyfrowana wiadomość OpenPGP".into(),
        ));
    };
    let mut out = Vec::new();
    for e in esk {
        let Esk::PublicKeyEncryptedSessionKey(pkesk) = e else {
            continue;
        };
        for entry in secrets {
            let key = &entry.1;
            let matches = pkesk.match_identity(&key.primary_key)
                || key
                    .secret_subkeys
                    .iter()
                    .any(|s| pkesk.match_identity(&s.key));
            if matches
                && !out
                    .iter()
                    .any(|o: &&(String, SignedSecretKey)| o.0 == entry.0)
            {
                out.push(entry);
            }
        }
    }
    Ok(out)
}

fn parse_message(data: &[u8]) -> Result<Message<'_>> {
    let text = std::str::from_utf8(data).ok();
    match text.filter(|t| t.contains("-----BEGIN PGP MESSAGE")) {
        Some(t) => {
            let start = t.find("-----BEGIN PGP MESSAGE").unwrap_or(0);
            Message::from_string(&t[start..])
                .map(|(m, _)| m)
                .map_err(|e| err("uszkodzona wiadomość OpenPGP", e))
        }
        None => Message::from_bytes(data).map_err(|e| err("uszkodzona wiadomość OpenPGP", e)),
    }
}

/// Decrypts with the first of `secrets` the message is addressed to whose passphrase is known.
pub fn decrypt(
    data: &[u8],
    secrets: &[(String, SignedSecretKey)],
    passphrase: &dyn Fn(&str) -> Option<String>,
    verify_keys: &[&SignedPublicKey],
) -> Result<Decrypted> {
    let candidates = recipients_of(data, secrets)?;
    if candidates.is_empty() {
        return Err(Error::Invalid(
            "wiadomość nie jest zaszyfrowana do żadnego z Twoich kluczy prywatnych".into(),
        ));
    }
    let Some((key, pass)) = candidates
        .iter()
        .find_map(|(fp, key)| passphrase(fp).map(|p| (key, p)))
    else {
        let (fp, key) = candidates[0];
        return Ok(Decrypted::NeedsPassphrase(NeedsPassphrase {
            kind: "pgp".into(),
            fingerprint: fp.clone(),
            label: describe(&key.to_public_key()).label,
        }));
    };
    if !check_passphrase(key, &pass) {
        return Err(Error::Invalid(
            "nieprawidłowe hasło do klucza prywatnego".into(),
        ));
    }
    let msg = parse_message(data)?;
    let mut msg = msg
        .decrypt(&Password::from(pass.as_str()), key)
        .map_err(|e| err("odszyfrowanie nie powiodło się", e))?;
    for _ in 0..4 {
        if msg.is_compressed() {
            msg = msg
                .decompress()
                .map_err(|e| err("rozpakowanie wiadomości", e))?;
        }
    }
    let data = msg
        .as_data_vec()
        .map_err(|e| err("odszyfrowanie nie powiodło się", e))?;
    let mut signatures = Vec::new();
    if let Message::Signed { reader, .. } = &msg {
        let count = reader.num_signatures().unwrap_or(0);
        for i in 0..count {
            let Ok(Some(sig)) = reader.signature(i) else {
                continue;
            };
            let created = sig.created().map(|t| t.as_secs() as i64).unwrap_or(0);
            signatures.push(check_signature(
                issuers(sig),
                created,
                verify_keys,
                &|key| {
                    msg.verify_nested_explicit(i, &key.primary_key).is_ok()
                        || key
                            .public_subkeys
                            .iter()
                            .any(|s| msg.verify_nested_explicit(i, &s.key).is_ok())
                },
            ));
        }
    }
    Ok(Decrypted::Plain { data, signatures })
}
