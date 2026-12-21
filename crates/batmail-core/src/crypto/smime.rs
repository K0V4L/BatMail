//! S/MIME (RFC 8551) with OpenSSL: PKCS#7 signatures and enveloped data.

use super::{KeyMeta, SigStatus, SignatureReport};
use crate::{Error, Result};
use openssl::{
    asn1::Asn1Time,
    hash::MessageDigest,
    nid::Nid,
    pkcs12::Pkcs12,
    pkcs7::{Pkcs7, Pkcs7Flags},
    stack::Stack,
    symm::Cipher,
    x509::{store::X509StoreBuilder, X509StoreContext, X509},
};
use std::sync::OnceLock;

fn err(context: &str, e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{context}: {e}"))
}

/// Certificates in a PEM file (one or more) or a single DER certificate.
pub fn parse_certs(data: &[u8]) -> Result<Vec<X509>> {
    if data.windows(11).any(|w| w == b"-----BEGIN ") {
        let certs = X509::stack_from_pem(data).map_err(|e| err("nieprawidłowy certyfikat", e))?;
        if certs.is_empty() {
            return Err(Error::Invalid("plik nie zawiera certyfikatu".into()));
        }
        return Ok(certs);
    }
    X509::from_der(data)
        .map(|c| vec![c])
        .map_err(|e| err("nieprawidłowy certyfikat", e))
}

pub fn is_pkcs12(data: &[u8]) -> bool {
    Pkcs12::from_der(data).is_ok()
}

pub struct Identity {
    pub cert: X509,
    pub pkey: openssl::pkey::PKey<openssl::pkey::Private>,
    pub chain: Vec<X509>,
}

/// Opens a PKCS#12 (.p12/.pfx) file; fails on a wrong password.
pub fn open_pkcs12(data: &[u8], password: &str) -> Result<Identity> {
    let p12 = Pkcs12::from_der(data).map_err(|e| err("nieprawidłowy plik PKCS#12", e))?;
    let parsed = p12
        .parse2(password)
        .map_err(|_| Error::Invalid("nieprawidłowe hasło do certyfikatu (PKCS#12)".into()))?;
    let (Some(cert), Some(pkey)) = (parsed.cert, parsed.pkey) else {
        return Err(Error::Invalid(
            "plik PKCS#12 nie zawiera certyfikatu z kluczem prywatnym".into(),
        ));
    };
    let chain = parsed
        .ca
        .map(|s| s.into_iter().collect())
        .unwrap_or_default();
    Ok(Identity { cert, pkey, chain })
}

pub fn der(cert: &X509) -> Result<Vec<u8>> {
    cert.to_der().map_err(|e| err("zapis certyfikatu", e))
}

pub fn from_der(data: &[u8]) -> Result<X509> {
    X509::from_der(data).map_err(|e| err("uszkodzony certyfikat", e))
}

pub fn pem(cert: &X509) -> Result<String> {
    cert.to_pem()
        .map(|p| String::from_utf8_lossy(&p).into_owned())
        .map_err(|e| err("zapis certyfikatu", e))
}

pub fn fingerprint(cert: &X509) -> String {
    cert.digest(MessageDigest::sha256())
        .map(|d| d.iter().map(|b| format!("{b:02X}")).collect())
        .unwrap_or_default()
}

fn unix(t: &openssl::asn1::Asn1TimeRef) -> i64 {
    Asn1Time::from_unix(0)
        .ok()
        .and_then(|epoch| epoch.diff(t).ok())
        .map(|d| d.days as i64 * 86_400 + d.secs as i64)
        .unwrap_or(0)
}

pub fn emails(cert: &X509) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(names) = cert.subject_alt_names() {
        for n in names.iter() {
            if let Some(e) = n.email() {
                out.push(e.to_lowercase());
            }
        }
    }
    for entry in cert.subject_name().entries_by_nid(Nid::PKCS9_EMAILADDRESS) {
        if let Ok(s) = entry.data().to_string() {
            let e = s.to_lowercase();
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    out
}

fn common_name(cert: &X509) -> String {
    cert.subject_name()
        .entries_by_nid(Nid::COMMONNAME)
        .next()
        .and_then(|e| e.data().to_string().ok())
        .unwrap_or_default()
}

pub fn describe(cert: &X509) -> KeyMeta {
    let emails = emails(cert);
    let cn = common_name(cert);
    let issuer = cert
        .issuer_name()
        .entries_by_nid(Nid::COMMONNAME)
        .next()
        .and_then(|e| e.data().to_string().ok())
        .unwrap_or_default();
    let label = match (cn.is_empty(), emails.first()) {
        (false, Some(e)) if !cn.eq_ignore_ascii_case(e) => format!("{cn} <{e}>"),
        (false, _) => cn,
        (true, Some(e)) => e.clone(),
        (true, None) => "(bez nazwy)".into(),
    };
    KeyMeta {
        fingerprint: fingerprint(cert),
        emails,
        label,
        algorithm: format!(
            "{} (wystawca: {})",
            cert.public_key()
                .map(|k| format!("{:?}", k.id()))
                .unwrap_or_default(),
            if issuer.is_empty() {
                "?".into()
            } else {
                issuer
            }
        ),
        created_ts: unix(cert.not_before()),
        expires_ts: Some(unix(cert.not_after())),
        can_sign: true,
        can_encrypt: true,
        revoked: false,
    }
}

/// DER signature (`smime.p7s`) over canonical `data`.
pub fn sign_detached(id: &Identity, data: &[u8]) -> Result<Vec<u8>> {
    let mut chain = Stack::new().map_err(|e| err("podpisywanie", e))?;
    for c in &id.chain {
        chain.push(c.clone()).map_err(|e| err("podpisywanie", e))?;
    }
    let p7 = Pkcs7::sign(
        &id.cert,
        &id.pkey,
        &chain,
        data,
        Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY,
    )
    .map_err(|e| err("podpisywanie S/MIME", e))?;
    p7.to_der().map_err(|e| err("podpisywanie S/MIME", e))
}

/// DER enveloped data (`smime.p7m`), AES-256-CBC like Outlook, Apple Mail and Thunderbird.
pub fn encrypt(data: &[u8], recipients: &[X509]) -> Result<Vec<u8>> {
    let mut certs = Stack::new().map_err(|e| err("szyfrowanie", e))?;
    for c in recipients {
        certs.push(c.clone()).map_err(|e| err("szyfrowanie", e))?;
    }
    let p7 = Pkcs7::encrypt(&certs, data, Cipher::aes_256_cbc(), Pkcs7Flags::BINARY)
        .map_err(|e| err("szyfrowanie S/MIME", e))?;
    p7.to_der().map_err(|e| err("szyfrowanie S/MIME", e))
}

pub fn decrypt(der: &[u8], id: &Identity) -> Result<Vec<u8>> {
    let p7 = Pkcs7::from_der(der).map_err(|e| err("uszkodzona wiadomość S/MIME", e))?;
    p7.decrypt(&id.pkey, &id.cert, Pkcs7Flags::BINARY)
        .map_err(|_| Error::Invalid("ten certyfikat nie pasuje do adresata wiadomości".into()))
}

/// True when the message is enveloped data (as opposed to opaque signed data).
pub fn is_enveloped(der: &[u8]) -> bool {
    Pkcs7::from_der(der)
        .ok()
        .and_then(|p| p.type_().map(|t| t.nid() == Nid::PKCS7_ENVELOPED))
        .unwrap_or(false)
}

fn system_roots() -> &'static Vec<X509> {
    static ROOTS: OnceLock<Vec<X509>> = OnceLock::new();
    ROOTS.get_or_init(|| {
        rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .filter_map(|c| X509::from_der(c.as_ref()).ok())
            .collect()
    })
}

/// Checks the signer's certificate chain against system roots and certificates the user
/// imported themselves.
fn chain_status(signer: &X509, intermediates: &[X509], anchors: &[X509]) -> (bool, String) {
    let built = (|| -> std::result::Result<(bool, String), openssl::error::ErrorStack> {
        let mut store = X509StoreBuilder::new()?;
        for c in system_roots().iter().chain(anchors) {
            let _ = store.add_cert(c.clone());
        }
        let store = store.build();
        let mut chain = Stack::new()?;
        for c in intermediates {
            chain.push(c.clone())?;
        }
        let mut ctx = X509StoreContext::new()?;
        ctx.init(&store, signer, &chain, |c| {
            let ok = c.verify_cert()?;
            Ok((ok, c.error().error_string().to_string()))
        })
    })();
    built.unwrap_or_else(|e| (false, e.to_string()))
}

fn report_for(
    p7: &Pkcs7,
    ok: bool,
    error: String,
    anchors: &[X509],
) -> (SignatureReport, Vec<X509>) {
    let embedded: Vec<X509> = p7
        .signed()
        .and_then(|s| s.certificates())
        .map(|s| s.iter().map(|c| c.to_owned()).collect())
        .unwrap_or_default();
    let empty = Stack::new().expect("stack");
    let signer = p7
        .signers(&empty, Pkcs7Flags::empty())
        .ok()
        .and_then(|s| s.iter().next().map(|c| c.to_owned()));
    let Some(signer) = signer else {
        return (
            SignatureReport {
                status: SigStatus::Error,
                detail: if error.is_empty() {
                    "podpis nie zawiera certyfikatu nadawcy".into()
                } else {
                    error
                },
                ..Default::default()
            },
            embedded,
        );
    };
    let meta = describe(&signer);
    let (trusted, why) = chain_status(&signer, &embedded, anchors);
    let report = SignatureReport {
        status: if ok {
            SigStatus::Valid
        } else {
            SigStatus::Invalid
        },
        signer: meta.label,
        emails: meta.emails,
        fingerprint: meta.fingerprint,
        trusted: Some(trusted),
        detail: if !ok {
            "treść została zmieniona albo podpis jest uszkodzony".into()
        } else if !trusted {
            format!("certyfikat niezweryfikowany: {why}")
        } else {
            String::new()
        },
        ..Default::default()
    };
    let mut certs = vec![signer];
    certs.extend(embedded);
    (report, certs)
}

/// Checks a detached signature; also returns the certificates it carried (to collect them).
pub fn verify_detached(
    data: &[u8],
    sig_der: &[u8],
    anchors: &[X509],
) -> (SignatureReport, Vec<X509>) {
    let p7 = match Pkcs7::from_der(sig_der) {
        Ok(p) => p,
        Err(e) => {
            return (
                SignatureReport {
                    status: SigStatus::Error,
                    detail: format!("nie można odczytać podpisu: {e}"),
                    ..Default::default()
                },
                vec![],
            )
        }
    };
    let store = X509StoreBuilder::new().map(|b| b.build());
    let certs = Stack::new().expect("stack");
    let result = store.and_then(|store| {
        p7.verify(
            &certs,
            &store,
            Some(data),
            None,
            Pkcs7Flags::NOVERIFY | Pkcs7Flags::BINARY,
        )
    });
    let (ok, error) = match result {
        Ok(()) => (true, String::new()),
        Err(e) => (false, e.to_string()),
    };
    report_for(&p7, ok, error, anchors)
}

/// Opaque signed data (`smime-type=signed-data`): returns the content as well.
pub fn verify_opaque(
    der: &[u8],
    anchors: &[X509],
) -> Result<(Vec<u8>, SignatureReport, Vec<X509>)> {
    let p7 = Pkcs7::from_der(der).map_err(|e| err("uszkodzona wiadomość S/MIME", e))?;
    let store = X509StoreBuilder::new()
        .map(|b| b.build())
        .map_err(|e| err("S/MIME", e))?;
    let certs = Stack::new().map_err(|e| err("S/MIME", e))?;
    let mut out = Vec::new();
    let result = p7.verify(
        &certs,
        &store,
        None,
        Some(&mut out),
        Pkcs7Flags::NOVERIFY | Pkcs7Flags::BINARY,
    );
    let (ok, error) = match result {
        Ok(()) => (true, String::new()),
        Err(e) => (false, e.to_string()),
    };
    let (report, certs) = report_for(&p7, ok, error, anchors);
    Ok((out, report, certs))
}
