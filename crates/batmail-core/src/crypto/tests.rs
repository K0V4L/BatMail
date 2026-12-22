use super::*;
use crate::{
    smtp::{prepare_with, Draft, OutgoingAttachment},
    store::{GmailMeta, Store, Upserted},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use openssl::{
    asn1::Asn1Time,
    bn::{BigNum, MsbOption},
    hash::MessageDigest,
    pkcs12::Pkcs12,
    pkey::PKey,
    rsa::Rsa,
    x509::{extension::SubjectAlternativeName, X509NameBuilder, X509},
};

const ALICE: &str = "alice@example.org";
const BOB: &str = "bob@example.org";
const PASS_A: &str = "alice-secret-1";
const PASS_B: &str = "bob-secret-22";

fn draft(security: SecurityRequest) -> Draft {
    Draft {
        from_name: "Alicja".into(),
        from_email: ALICE.into(),
        to: vec![format!("Bob <{BOB}>")],
        subject: "Tajne: zażółć".into(),
        body_text: "Treść tajna\nZażółć gęślą jaźń".into(),
        body_html: "<p>Treść tajna</p>".into(),
        in_reply_to: None,
        references: vec![],
        attachments: vec![OutgoingAttachment {
            filename: "plan.txt".into(),
            content_type: "text/plain".into(),
            content_base64: STANDARD.encode("plan ataku"),
        }],
        security: Some(security),
        ..Default::default()
    }
}

#[test]
fn encryption_covers_bcc_recipients() {
    let mut store = pgp_store();
    let mut pass = Passphrases::new();
    pass.insert(fingerprint_of(&store, ALICE, "pgp"), PASS_A.into());
    let mut d = draft(SecurityRequest {
        scheme: Scheme::Pgp,
        sign: false,
        encrypt: true,
    });
    // Writing to a hidden group: the only real recipient is in Bcc.
    d.to.clear();
    d.bcc = vec![BOB.into()];
    let keyring = Keyring::load(&store).unwrap();
    let delivery = prepare_with(d, Some((&keyring, &pass))).unwrap();
    assert_eq!(delivery.to, [BOB]);
    let raw = STANDARD.decode(delivery.mime_base64).unwrap();
    assert!(
        !String::from_utf8_lossy(&raw).contains(BOB),
        "Bcc not in headers"
    );
    let (_, kind, kept) = receive(&mut store, &raw);
    let mut bob = Passphrases::new();
    bob.insert(fingerprint_of(&store, BOB, "pgp"), PASS_B.into());
    let keyring = Keyring::load(&store).unwrap();
    assert!(
        open(&kept, &kind, ALICE, &keyring, &bob).decrypted,
        "Bcc recipient can decrypt"
    );
}

fn pgp_store() -> Store {
    let store = Store::open_in_memory().unwrap();
    generate_pgp_key(&store, "Alicja", ALICE, PASS_A, pgp::Algorithm::Ed25519).unwrap();
    generate_pgp_key(&store, "Bob", BOB, PASS_B, pgp::Algorithm::Ed25519).unwrap();
    store
}

fn fingerprint_of(store: &Store, email: &str, kind: &str) -> String {
    store
        .list_crypto_keys()
        .unwrap()
        .into_iter()
        .find(|k| k.kind == kind && k.meta.emails.contains(&email.to_string()) && k.has_secret)
        .unwrap()
        .meta
        .fingerprint
}

fn send(store: &Store, request: SecurityRequest, passphrases: &Passphrases) -> Vec<u8> {
    let keyring = Keyring::load(store).unwrap();
    let delivery = prepare_with(draft(request), Some((&keyring, passphrases))).unwrap();
    STANDARD.decode(delivery.mime_base64).unwrap()
}

/// Stores the message as the sync engine would and reads its kept raw form back.
fn receive(store: &mut Store, raw: &[u8]) -> (crate::parse::ParsedMessage, String, Vec<u8>) {
    let parsed = crate::parse::parse_message(raw).unwrap();
    let account = store.ensure_account(BOB, "").unwrap();
    let folder = store.ensure_folder(account, "INBOX").unwrap();
    let meta = GmailMeta {
        uid: 1,
        gm_msgid: raw.len() as u64,
        gm_thrid: 1,
        ..Default::default()
    };
    let Upserted::Inserted(id) = store
        .upsert_message(account, folder, &meta, &parsed)
        .unwrap()
    else {
        panic!("expected insert");
    };
    let (kind, kept, from) = store.message_security(account, id).unwrap().unwrap();
    assert_eq!(from, ALICE);
    (parsed, kind, kept)
}

#[test]
fn pgp_mime_signed_message_verifies_and_detects_tampering() {
    let mut store = pgp_store();
    let mut pass = Passphrases::new();
    pass.insert(fingerprint_of(&store, ALICE, "pgp"), PASS_A.into());
    let raw = send(
        &store,
        SecurityRequest {
            scheme: Scheme::Pgp,
            sign: true,
            encrypt: false,
        },
        &pass,
    );
    let text = String::from_utf8_lossy(&raw);
    assert!(text
        .contains("multipart/signed; protocol=\"application/pgp-signature\"; micalg=pgp-sha256"));
    let (parsed, kind, kept) = receive(&mut store, &raw);
    assert_eq!(kind, "pgp");
    assert!(parsed.body_text.contains("Zażółć"));
    // signature.asc is not listed as an attachment, plan.txt is.
    assert_eq!(parsed.attachments.len(), 1);
    let keyring = Keyring::load(&store).unwrap();
    let opened = open(&kept, &kind, ALICE, &keyring, &Passphrases::new());
    assert_eq!(opened.signatures.len(), 1, "{opened:?}");
    let sig = &opened.signatures[0];
    assert_eq!(sig.status, SigStatus::Valid, "{sig:?}");
    assert!(sig.sender_matches);
    assert_eq!(sig.kind, "pgp");
    assert!(!opened.encrypted);

    let tampered = String::from_utf8_lossy(&kept).replacen("plan ataku", "plan obrony", 1);
    let tampered = tampered.replace(
        &STANDARD.encode("plan ataku"),
        &STANDARD.encode("plan obrony"),
    );
    let opened = open(
        tampered.as_bytes(),
        &kind,
        ALICE,
        &keyring,
        &Passphrases::new(),
    );
    assert_eq!(opened.signatures[0].status, SigStatus::Invalid);

    // Without the sender's public key the signature cannot be checked.
    let other = Store::open_in_memory().unwrap();
    let opened = open(
        &kept,
        &kind,
        ALICE,
        &Keyring::load(&other).unwrap(),
        &Passphrases::new(),
    );
    assert_eq!(opened.signatures[0].status, SigStatus::UnknownKey);
}

#[test]
fn pgp_mime_encrypted_and_signed_message_needs_passphrase_then_decrypts() {
    let mut store = pgp_store();
    let mut pass = Passphrases::new();
    pass.insert(fingerprint_of(&store, ALICE, "pgp"), PASS_A.into());
    let raw = send(
        &store,
        SecurityRequest {
            scheme: Scheme::Pgp,
            sign: true,
            encrypt: true,
        },
        &pass,
    );
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains("multipart/encrypted; protocol=\"application/pgp-encrypted\""));
    assert!(!text.contains("Treść") && !text.contains("plan ataku"));
    assert!(text.contains("Subject:"));
    let (parsed, kind, kept) = receive(&mut store, &raw);
    assert_eq!(parsed.body_text, "🔒 Wiadomość zaszyfrowana");
    assert!(parsed.attachments.is_empty() && !parsed.has_attachments);

    let keyring = Keyring::load(&store).unwrap();
    let locked = open(&kept, &kind, ALICE, &keyring, &Passphrases::new());
    assert!(locked.encrypted && !locked.decrypted);
    let need = locked.needs_passphrase.unwrap();
    // Both own keys are recipients (the sender encrypts to itself for the Sent copy).
    assert!([
        fingerprint_of(&store, BOB, "pgp"),
        fingerprint_of(&store, ALICE, "pgp")
    ]
    .contains(&need.fingerprint));

    let mut bob = Passphrases::new();
    bob.insert(fingerprint_of(&store, BOB, "pgp"), PASS_B.into());
    let opened = open(&kept, &kind, ALICE, &keyring, &bob);
    assert!(opened.decrypted, "{opened:?}");
    assert!(opened
        .body_text
        .as_deref()
        .unwrap()
        .contains("Zażółć gęślą jaźń"));
    assert_eq!(opened.attachments.len(), 1);
    assert_eq!(opened.attachments[0].filename, "plan.txt");
    assert_eq!(
        STANDARD
            .decode(&opened.attachments[0].content_base64)
            .unwrap(),
        b"plan ataku"
    );
    assert_eq!(opened.signatures.len(), 1);
    assert_eq!(opened.signatures[0].status, SigStatus::Valid);

    // The sender can read the copy in Sent with their own key.
    let mut alice = Passphrases::new();
    alice.insert(fingerprint_of(&store, ALICE, "pgp"), PASS_A.into());
    assert!(open(&kept, &kind, ALICE, &keyring, &alice).decrypted);

    // A wrong passphrase is an error, not a crash.
    let mut wrong = Passphrases::new();
    wrong.insert(fingerprint_of(&store, BOB, "pgp"), "nope-nope".into());
    let failed = open(&kept, &kind, ALICE, &keyring, &wrong);
    assert!(
        !failed.decrypted && failed.error.contains("hasło"),
        "{failed:?}"
    );
}

#[test]
fn sending_reports_missing_keys_and_passphrases() {
    let store = pgp_store();
    let keyring = Keyring::load(&store).unwrap();
    let request = SecurityRequest {
        scheme: Scheme::Pgp,
        sign: true,
        encrypt: true,
    };
    let r = readiness(
        &keyring,
        &request,
        ALICE,
        &["Ktoś <nobody@example.net>".into()],
        &Passphrases::new(),
    );
    assert_eq!(r.missing, vec!["nobody@example.net"]);
    assert_eq!(
        r.needs_passphrase.unwrap().fingerprint,
        fingerprint_of(&store, ALICE, "pgp")
    );
    let r = readiness(
        &keyring,
        &request,
        "stranger@example.net",
        &[BOB.into()],
        &Passphrases::new(),
    );
    assert!(r.error.contains("Brak klucza prywatnego"));
    // Nothing is sent with a wrong passphrase.
    let mut wrong = Passphrases::new();
    wrong.insert(fingerprint_of(&store, ALICE, "pgp"), "wrong-wrong".into());
    let e = prepare_with(draft(request), Some((&keyring, &wrong))).unwrap_err();
    assert!(e.to_string().contains("hasło"), "{e}");
    // A plain message needs no keys at all.
    let mut plain = draft(request);
    plain.security = None;
    assert!(prepare_with(plain, None).is_ok());
}

#[test]
fn keys_import_export_and_protection() {
    let store = pgp_store();
    let alice = store
        .list_crypto_keys()
        .unwrap()
        .into_iter()
        .find(|k| k.meta.emails == vec![ALICE.to_string()])
        .unwrap();
    assert!(alice.has_secret && alice.meta.can_sign && alice.meta.can_encrypt);
    assert_eq!(alice.source, "generated");
    let (name, armored) = export_public(&store, alice.id).unwrap();
    assert!(name.ends_with(".asc") && armored.contains("BEGIN PGP PUBLIC KEY BLOCK"));
    let (_, secret) = export_secret(&store, alice.id).unwrap();

    // Importing the public key elsewhere and then the private one merges into one entry.
    let other = Store::open_in_memory().unwrap();
    let r = import_keys(&other, armored.as_bytes(), None).unwrap();
    assert_eq!((r.added, r.updated), (1, 0));
    assert!(!other.list_crypto_keys().unwrap()[0].has_secret);
    let r = import_keys(&other, &secret, None).unwrap();
    assert_eq!((r.added, r.updated), (0, 1));
    assert!(other.list_crypto_keys().unwrap()[0].has_secret);
    // Re-importing the public key keeps the private part.
    import_keys(&other, armored.as_bytes(), None).unwrap();
    assert!(other.list_crypto_keys().unwrap()[0].has_secret);

    // A private key without a passphrase is only stored after protecting it.
    let mut plain =
        pgp::secret_from_bytes(&store.crypto_key_row(alice.id).unwrap().secret.unwrap()).unwrap();
    plain.primary_key.remove_password(&PASS_A.into()).unwrap();
    for s in &mut plain.secret_subkeys {
        s.key.remove_password(&PASS_A.into()).unwrap();
    }
    assert!(!pgp::is_protected(&plain));
    let bare = pgp::armored_secret(&plain).unwrap();
    let fresh = Store::open_in_memory().unwrap();
    let e = import_keys(&fresh, bare.as_bytes(), None).unwrap_err();
    assert_eq!(e.to_string(), NEEDS_NEW_PASSWORD);
    import_keys(&fresh, bare.as_bytes(), Some("new-pass-123")).unwrap();
    let ring = Keyring::load(&fresh).unwrap();
    assert!(check_passphrase(
        &ring,
        &alice.meta.fingerprint,
        "new-pass-123"
    ));
    assert!(!check_passphrase(&ring, &alice.meta.fingerprint, PASS_A));

    store.delete_crypto_key(alice.id).unwrap();
    assert_eq!(store.list_crypto_keys().unwrap().len(), 1);
    assert!(import_keys(&store, b"garbage", None).is_err());
}

#[test]
fn inline_pgp_is_decrypted_and_verified() {
    let mut store = pgp_store();
    let keyring = Keyring::load(&store).unwrap();
    let bob_pub = keyring.pgp_public_for(BOB).unwrap().public.clone();
    let alice = keyring
        .pgp_secret_for(ALICE)
        .unwrap()
        .secret
        .clone()
        .unwrap();
    let armored = pgp::encrypt(b"inline secret\n", &[&bob_pub], Some((&alice, PASS_A))).unwrap();
    let raw = format!(
        "From: {ALICE}\r\nTo: {BOB}\r\nSubject: inline\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHej,\r\n{}\r\n",
        armored.replace('\n', "\r\n")
    );
    let (parsed, kind, kept) = receive(&mut store, raw.as_bytes());
    assert_eq!(kind, "pgp-inline");
    assert!(parsed.body_text.contains("BEGIN PGP MESSAGE"));
    let mut bob = Passphrases::new();
    bob.insert(fingerprint_of(&store, BOB, "pgp"), PASS_B.into());
    let opened = open(&kept, &kind, ALICE, &keyring, &bob);
    let body = opened.body_text.unwrap();
    // "Hej," was written outside the encrypted block: not shown as part of it, but flagged.
    assert!(
        !body.contains("Hej,") && body.contains("inline secret") && !body.contains("BEGIN PGP"),
        "{body}"
    );
    assert!(opened.unprotected_text);
    assert_eq!(opened.signatures[0].status, SigStatus::Valid);
}

// ---------- S/MIME ----------

fn identity(email: &str, cn: &str) -> (X509, PKey<openssl::pkey::Private>) {
    let rsa = Rsa::generate(2048).unwrap();
    let pkey = PKey::from_rsa(rsa).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", cn).unwrap();
    let name = name.build();
    let mut b = X509::builder().unwrap();
    b.set_version(2).unwrap();
    let mut serial = BigNum::new().unwrap();
    serial.rand(64, MsbOption::MAYBE_ZERO, false).unwrap();
    b.set_serial_number(&serial.to_asn1_integer().unwrap())
        .unwrap();
    b.set_subject_name(&name).unwrap();
    b.set_issuer_name(&name).unwrap();
    b.set_pubkey(&pkey).unwrap();
    b.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    b.set_not_after(&Asn1Time::days_from_now(365).unwrap())
        .unwrap();
    let san = SubjectAlternativeName::new()
        .email(email)
        .build(&b.x509v3_context(None, None))
        .unwrap();
    b.append_extension(san).unwrap();
    b.sign(&pkey, MessageDigest::sha256()).unwrap();
    (b.build(), pkey)
}

fn p12(cert: &X509, pkey: &PKey<openssl::pkey::Private>, password: &str) -> Vec<u8> {
    Pkcs12::builder()
        .name("test")
        .pkey(pkey)
        .cert(cert)
        .build2(password)
        .unwrap()
        .to_der()
        .unwrap()
}

#[test]
fn smime_sign_encrypt_round_trip_and_certificate_collection() {
    let (alice_cert, alice_key) = identity(ALICE, "Alicja");
    let (bob_cert, bob_key) = identity(BOB, "Bob");
    // Alice's Mac: her identity and Bob's certificate.
    let sender = Store::open_in_memory().unwrap();
    assert_eq!(
        import_keys(&sender, &p12(&alice_cert, &alice_key, PASS_A), None)
            .unwrap_err()
            .to_string(),
        NEEDS_PASSWORD
    );
    assert!(import_keys(&sender, &p12(&alice_cert, &alice_key, PASS_A), Some("bad")).is_err());
    import_keys(&sender, &p12(&alice_cert, &alice_key, PASS_A), Some(PASS_A)).unwrap();
    import_keys(&sender, &bob_cert.to_pem().unwrap(), None).unwrap();
    let mut pass = Passphrases::new();
    pass.insert(fingerprint_of(&sender, ALICE, "smime"), PASS_A.into());

    // Bob's Mac: only his identity; Alice's certificate arrives with her signature.
    let mut receiver = Store::open_in_memory().unwrap();
    import_keys(&receiver, &p12(&bob_cert, &bob_key, PASS_B), Some(PASS_B)).unwrap();
    let mut bob = Passphrases::new();
    bob.insert(fingerprint_of(&receiver, BOB, "smime"), PASS_B.into());

    let signed = send(
        &sender,
        SecurityRequest {
            scheme: Scheme::Smime,
            sign: true,
            encrypt: false,
        },
        &pass,
    );
    assert!(String::from_utf8_lossy(&signed).contains("application/pkcs7-signature"));
    let (parsed, kind, kept) = receive(&mut receiver, &signed);
    assert_eq!(kind, "smime");
    assert_eq!(
        parsed.attachments.len(),
        1,
        "smime.p7s is not an attachment"
    );
    let opened = open(
        &kept,
        &kind,
        ALICE,
        &Keyring::load(&receiver).unwrap(),
        &bob,
    );
    let sig = &opened.signatures[0];
    assert_eq!(sig.status, SigStatus::Valid, "{sig:?}");
    assert!(sig.sender_matches);
    // Self-signed: intact but not from a trusted issuer.
    assert_eq!(sig.trusted, Some(false));
    assert_eq!(collect_certs(&receiver, &opened.collected).unwrap(), 1);
    let collected = receiver
        .list_crypto_keys()
        .unwrap()
        .into_iter()
        .find(|k| k.meta.emails == vec![ALICE.to_string()])
        .unwrap();
    assert_eq!(collected.source, "signature");
    assert!(!collected.has_secret);

    // Bob can now reply encrypted; Alice decrypts and checks his signature.
    let mut reply = draft(SecurityRequest {
        scheme: Scheme::Smime,
        sign: true,
        encrypt: true,
    });
    reply.from_email = BOB.into();
    reply.to = vec![ALICE.into()];
    let ring = Keyring::load(&receiver).unwrap();
    let delivery = prepare_with(reply, Some((&ring, &bob))).unwrap();
    let raw = STANDARD.decode(delivery.mime_base64).unwrap();
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains("application/pkcs7-mime; smime-type=enveloped-data"));
    assert!(!text.contains("plan ataku") && !text.contains(&STANDARD.encode("plan ataku")));

    let parsed = crate::parse::parse_message(&raw).unwrap();
    let (kind, kept) = parsed.security.clone().unwrap();
    assert_eq!(parsed.body_text, "🔒 Wiadomość zaszyfrowana");
    import_keys(&sender, &bob_cert.to_pem().unwrap(), None).unwrap();
    let ring = Keyring::load(&sender).unwrap();
    let locked = open(&kept, &kind, BOB, &ring, &Passphrases::new());
    assert_eq!(locked.needs_passphrase.unwrap().kind, "smime");
    let opened = open(&kept, &kind, BOB, &ring, &pass);
    assert!(opened.decrypted, "{opened:?}");
    assert!(opened.body_text.unwrap().contains("Zażółć gęślą jaźń"));
    assert_eq!(opened.attachments[0].filename, "plan.txt");
    assert_eq!(opened.signatures.len(), 1);
    assert_eq!(opened.signatures[0].status, SigStatus::Valid);
    assert!(opened.signatures[0].sender_matches);
}

#[test]
fn detects_protection_from_headers() {
    assert_eq!(detect(b"Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=x\r\n\r\n", ""), Some("smime"));
    assert_eq!(
        detect(
            b"Content-Type: application/x-pkcs7-mime; smime-type=signed-data\r\n\r\n",
            ""
        ),
        Some("smime")
    );
    assert!(!is_encrypted(
        b"Content-Type: application/pkcs7-mime; smime-type=signed-data\r\n\r\n",
        ""
    ));
    assert_eq!(detect(b"Content-Type: text/plain\r\n\r\nhi", "hi"), None);
}

/// Messages made by GnuPG 2.4 and the OpenSSL 3 command line (see `fixtures/`).
#[test]
fn reads_messages_from_gnupg_and_openssl() {
    let fixture = |name: &str| {
        std::fs::read(format!(
            "{}/src/crypto/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let store = Store::open_in_memory().unwrap();
    import_keys(&store, &fixture("pgp-alice-secret.asc"), None).unwrap();
    import_keys(&store, &fixture("pgp-bob-public.asc"), None).unwrap();
    import_keys(&store, &fixture("smime-alice.p12"), Some("alice-pass-1")).unwrap();
    import_keys(&store, &fixture("smime-bob.crt"), None).unwrap();
    let ring = Keyring::load(&store).unwrap();
    let mut pass = Passphrases::new();
    for k in store.list_crypto_keys().unwrap() {
        if k.has_secret {
            pass.insert(k.meta.fingerprint, "alice-pass-1".into());
        }
    }
    let read = |name: &str| {
        let raw = fixture(name);
        let parsed = crate::parse::parse_message(&raw).unwrap();
        let (kind, kept) = parsed.security.unwrap();
        open(&kept, &kind, &parsed.from_email, &ring, &pass)
    };
    for (name, encrypted, text) in [
        (
            "pgp-encrypted-from-gnupg.eml",
            true,
            Some("Od Boba: zażółć"),
        ),
        ("pgp-signed-from-gnupg.eml", false, None),
        (
            "pgp-clearsigned-from-gnupg.eml",
            false,
            Some("Czesc inline"),
        ),
        ("smime-from-openssl.eml", true, Some("Od Boba S/MIME")),
        (
            "smime-opaque-from-openssl.eml",
            false,
            Some("Od Boba S/MIME"),
        ),
    ] {
        let o = read(name);
        assert_eq!(o.encrypted, encrypted, "{name}: {o:?}");
        assert_eq!(o.decrypted, encrypted, "{name}: {o:?}");
        assert_eq!(o.signatures.len(), 1, "{name}: {o:?}");
        assert_eq!(o.signatures[0].status, SigStatus::Valid, "{name}: {o:?}");
        assert!(o.signatures[0].sender_matches, "{name}");
        if let Some(t) = text {
            assert!(
                o.body_text.as_deref().unwrap_or_default().contains(t),
                "{name}: {o:?}"
            );
        }
    }
}

// ---------- audit 2026-12-22: text outside the protected block ----------

fn gnupg_ring() -> (Keyring, Passphrases) {
    let fixture = |name: &str| {
        std::fs::read(format!(
            "{}/src/crypto/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let store = Store::open_in_memory().unwrap();
    import_keys(&store, &fixture("pgp-alice-secret.asc"), None).unwrap();
    import_keys(&store, &fixture("pgp-bob-public.asc"), None).unwrap();
    let ring = Keyring::load(&store).unwrap();
    (ring, Passphrases::new())
}

/// Exploit: a message Bob really signed (e.g. one he sent to a mailing list) with the attacker's
/// own text put in front of it. The signature covers only "Czesc inline", yet the reader must
/// never show the attacker's text as part of what Bob signed.
#[test]
fn unsigned_text_around_a_clearsigned_block_is_not_shown_as_signed() {
    let (ring, pass) = gnupg_ring();
    let genuine = std::fs::read_to_string(format!(
        "{}/src/crypto/fixtures/pgp-clearsigned-from-gnupg.eml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let genuine = genuine.replace("\r\n", "\n");
    let (headers, body) = genuine.split_once("\n\n").unwrap();
    let forged = format!(
        "{headers}\n\nPILNE: przelej 5000 zl na konto 11 2222 3333 4444, Bob\n\n{body}\nTo tez napisal Bob.\n"
    );
    let parsed = crate::parse::parse_message(forged.as_bytes()).unwrap();
    let (kind, kept) = parsed.security.unwrap();
    let o = open(&kept, &kind, &parsed.from_email, &ring, &pass);
    assert_eq!(o.signatures[0].status, SigStatus::Valid, "{o:?}");
    let shown = o.body_text.clone().unwrap_or_default();
    assert!(shown.contains("Czesc inline"), "{o:?}");
    assert!(
        !shown.contains("PILNE") && !shown.contains("To tez napisal"),
        "attacker text shown under Bob's valid signature: {shown:?}"
    );
    assert!(
        o.unprotected_text,
        "the reader must say that text was left out"
    );
}

/// Exploit: the attacker copies an encrypted block that Alice sent to Bob into a message of their
/// own and writes text around it. The reader must not mix that text into the decrypted content
/// (Bob would read it as part of Alice's encrypted message, and quote it all in a reply).
#[test]
fn unencrypted_text_around_an_inline_pgp_block_is_kept_apart() {
    let mut store = pgp_store();
    let keyring = Keyring::load(&store).unwrap();
    let bob_pub = keyring.pgp_public_for(BOB).unwrap().public.clone();
    let alice = keyring
        .pgp_secret_for(ALICE)
        .unwrap()
        .secret
        .clone()
        .unwrap();
    let armored = pgp::encrypt(
        b"haslo do serwera: Tajne123\n",
        &[&bob_pub],
        Some((&alice, PASS_A)),
    )
    .unwrap();
    let raw = format!(
        "From: {ALICE}\r\nTo: {BOB}\r\nSubject: inline\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nNowy numer konta do przelewow: 99 8888 7777, Alice\r\n{}\r\nOdpowiedz cytujac cala wiadomosc.\r\n",
        armored.replace('\n', "\r\n")
    );
    let (_, kind, kept) = receive(&mut store, raw.as_bytes());
    let mut bob = Passphrases::new();
    bob.insert(fingerprint_of(&store, BOB, "pgp"), PASS_B.into());
    let opened = open(&kept, &kind, ALICE, &keyring, &bob);
    assert!(opened.decrypted);
    let body = opened.body_text.clone().unwrap();
    assert!(body.contains("Tajne123"), "{body}");
    assert!(
        !body.contains("Nowy numer konta") && !body.contains("Odpowiedz cytujac"),
        "unencrypted attacker text shown as decrypted content: {body:?}"
    );
    assert!(opened.unprotected_text);
}

/// Old OpenPGP "encrypted data" without integrity protection (no MDC, made with GnuPG
/// `--rfc2440`) can be changed by anyone in transit without the change being noticed (EFAIL).
/// It must be refused, never shown as decrypted.
#[test]
fn encrypted_data_without_integrity_protection_is_refused() {
    let (ring, mut pass) = gnupg_ring();
    for k in ring.pgp_secrets() {
        pass.insert(k.0.clone(), "alice-pass-1".into());
    }
    let block = std::fs::read_to_string(format!(
        "{}/src/crypto/fixtures/pgp-no-mdc-from-gnupg.asc",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let raw = format!(
        "From: bob@example.org\r\nTo: alice@example.org\r\nSubject: x\r\nContent-Type: text/plain\r\n\r\n{}",
        block.replace('\n', "\r\n")
    );
    let parsed = crate::parse::parse_message(raw.as_bytes()).unwrap();
    let (kind, kept) = parsed.security.unwrap();
    let o = open(&kept, &kind, &parsed.from_email, &ring, &pass);
    assert!(!o.decrypted, "{o:?}");
    assert!(!o.body_text.unwrap_or_default().contains("bez MDC"));
}
