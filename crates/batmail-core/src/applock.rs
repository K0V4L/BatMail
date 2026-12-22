//! Application password. The key of the encrypted database is kept wrapped with a key derived
//! from the password (scrypt, AES-256-GCM), so without the password the mail cannot be opened,
//! whoever can read the Keychain. The password itself is stored nowhere.

use crate::{
    dbcrypt::{key_from_hex, key_to_hex, Key},
    Error, Result,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use openssl::symm::{decrypt_aead, encrypt_aead, Cipher};

const PREFIX: &str = "batmail-lock-1";
/// Shorter passwords are refused.
pub const MIN_PASSWORD: usize = 8;
const SALT: usize = 16;
const NONCE: usize = 12;
const TAG: usize = 16;

fn derive(password: &str, salt: &[u8]) -> Result<[u8; 32]> {
    // N = 2^17, r = 8, p = 1: about 128 MB and a fraction of a second per attempt.
    let mut out = [0u8; 32];
    openssl::pkcs5::scrypt(
        password.as_bytes(),
        salt,
        1 << 17,
        8,
        1,
        160 * 1024 * 1024,
        &mut out,
    )
    .map_err(|e| Error::Invalid(format!("scrypt: {e}")))?;
    Ok(out)
}

/// Whether a stored key is wrapped with a password.
pub fn is_wrapped(stored: &str) -> bool {
    stored.starts_with(PREFIX)
}

pub fn wrap(key: &Key, password: &str) -> Result<String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(Error::Invalid(format!(
            "Hasło musi mieć co najmniej {MIN_PASSWORD} znaków"
        )));
    }
    let mut random = [0u8; SALT + NONCE];
    getrandom::fill(&mut random).map_err(|e| Error::Invalid(format!("random: {e}")))?;
    let (salt, nonce) = random.split_at(SALT);
    let mut tag = [0u8; TAG];
    let sealed = encrypt_aead(
        Cipher::aes_256_gcm(),
        &derive(password, salt)?,
        Some(nonce),
        PREFIX.as_bytes(),
        key_to_hex(key).as_bytes(),
        &mut tag,
    )
    .map_err(|e| Error::Invalid(format!("szyfrowanie klucza: {e}")))?;
    let packed = [&random[..], &tag[..], &sealed[..]].concat();
    Ok(format!("{PREFIX}:{}", B64.encode(packed)))
}

/// The key, or `None` when the password is wrong.
pub fn unwrap(stored: &str, password: &str) -> Result<Option<Key>> {
    let damaged = || Error::Invalid("Klucz bazy w Pęku kluczy jest uszkodzony".into());
    let packed = stored
        .strip_prefix(PREFIX)
        .and_then(|s| s.strip_prefix(':'))
        .and_then(|s| B64.decode(s.trim()).ok())
        .filter(|p| p.len() > SALT + NONCE + TAG)
        .ok_or_else(damaged)?;
    let (salt, rest) = packed.split_at(SALT);
    let (nonce, rest) = rest.split_at(NONCE);
    let (tag, sealed) = rest.split_at(TAG);
    let opened = decrypt_aead(
        Cipher::aes_256_gcm(),
        &derive(password, salt)?,
        Some(nonce),
        PREFIX.as_bytes(),
        sealed,
        tag,
    );
    match opened {
        Err(_) => Ok(None),
        Ok(hex) => String::from_utf8(hex)
            .ok()
            .and_then(|h| key_from_hex(&h))
            .map(Some)
            .ok_or_else(damaged),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_password_gives_the_key_back() {
        let key = [7u8; 32];
        let stored = wrap(&key, "zażółć gęślą").unwrap();
        assert!(is_wrapped(&stored));
        assert!(!stored.contains(&key_to_hex(&key)));
        assert_eq!(unwrap(&stored, "zażółć gęślą").unwrap(), Some(key));
        assert_eq!(unwrap(&stored, "zazolc gesla").unwrap(), None);
        // The same password never gives the same record twice.
        assert_ne!(stored, wrap(&key, "zażółć gęślą").unwrap());
        assert!(wrap(&key, "krótkie").is_err());
        assert!(unwrap("batmail-lock-1:AAAA", "zażółć gęślą").is_err());
        assert!(!is_wrapped(&key_to_hex(&key)));
    }
}
