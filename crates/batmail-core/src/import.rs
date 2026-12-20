//! Importing mail from `.mbox` (mboxrd/mboxo) and single `.eml` files into the local store.
//!
//! Imported messages get a stable id derived from their Message-ID, so importing the same file twice
//! adds nothing, and a thread id derived from the root of their `References` chain, so replies group.

use crate::{
    parse::{parse_message, ParsedMessage},
    store::{GmailMeta, Store, Upserted},
    Result,
};
use serde::{Deserialize, Serialize};

pub const IMPORT_FOLDER: &str = "Import";

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    /// Messages found in the file.
    pub found: u32,
    pub added: u32,
    /// Already in the store (same Message-ID), left as they were except for label.
    pub duplicates: u32,
    /// Not parsable as mail.
    pub skipped: u32,
}

/// Splits raw file contents into individual messages.
/// A file starting with an mbox `From ` line is split on such lines; anything else is one message.
pub fn split_messages(data: &[u8]) -> Vec<Vec<u8>> {
    if !data.starts_with(b"From ") {
        return if data.iter().all(|b| b.is_ascii_whitespace()) {
            Vec::new()
        } else {
            vec![data.to_vec()]
        };
    }
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut started = false;
    let mut prev_blank = true;
    for line in data.split_inclusive(|b| *b == b'\n') {
        let is_blank = line == b"\n" || line == b"\r\n";
        if prev_blank && line.starts_with(b"From ") {
            if started {
                out.push(std::mem::take(&mut cur));
            }
            started = true;
        } else {
            cur.extend_from_slice(&unescape_from(line));
        }
        prev_blank = is_blank;
    }
    if started {
        out.push(cur);
    }
    out
}

/// mboxrd: a body line `>…>From ` had one `>` added when it was written; remove it.
fn unescape_from(line: &[u8]) -> Vec<u8> {
    let gt = line.iter().take_while(|b| **b == b'>').count();
    if gt > 0 && line[gt..].starts_with(b"From ") {
        line[1..].to_vec()
    } else {
        line.to_vec()
    }
}

/// FNV-1a: stable across builds, unlike `DefaultHasher`. Masked to 63 bits to fit SQLite's integer.
fn stable_id(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h & 0x7fff_ffff_ffff_ffff
}

fn ids_for(msg: &ParsedMessage, raw: &[u8]) -> (u64, u64) {
    let own = if msg.message_id.is_empty() {
        // No Message-ID: fall back to the content, so the same bytes still dedupe.
        format!("content:{}", stable_id(&String::from_utf8_lossy(raw)))
    } else {
        msg.message_id.clone()
    };
    let root = msg
        .references
        .first()
        .cloned()
        .or_else(|| Some(msg.in_reply_to.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| own.clone());
    (stable_id(&own), stable_id(&root))
}

/// Imports every message in `data` and gives each the label `label`.
pub fn import_into(
    store: &mut Store,
    account_id: i64,
    data: &[u8],
    label: &str,
) -> Result<ImportReport> {
    let folder_id = store.ensure_folder(account_id, IMPORT_FOLDER)?;
    let (_, mut uid) = store.folder_state(folder_id)?;
    let mut report = ImportReport::default();
    for raw in split_messages(data) {
        report.found += 1;
        let Ok(msg) = parse_message(&raw) else {
            report.skipped += 1;
            continue;
        };
        // The parser is lenient: a block with no headers and no body is not a message.
        if msg.from_email.is_empty()
            && msg.subject.is_empty()
            && msg.message_id.is_empty()
            && msg.body_text.trim().is_empty()
        {
            report.skipped += 1;
            continue;
        }
        let (gm_msgid, gm_thrid) = ids_for(&msg, &raw);
        uid += 1;
        let meta = GmailMeta {
            uid,
            gm_msgid,
            gm_thrid,
            labels: vec![label.to_string()],
            seen: true,
            starred: false,
        };
        match store.upsert_message(account_id, folder_id, &meta, &msg)? {
            Upserted::Inserted(_) => report.added += 1,
            Upserted::Updated(_) => report.duplicates += 1,
        }
    }
    store.set_folder_state(folder_id, 1, uid)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, refs: Option<&str>, subject: &str, body: &str) -> String {
        let r = refs
            .map(|r| format!("In-Reply-To: <{r}>\r\nReferences: <{r}>\r\n"))
            .unwrap_or_default();
        format!(
            "Message-ID: <{id}>\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\nFrom: Anna <anna@klient.pl>\r\nTo: jan@firma.pl\r\n{r}Subject: {subject}\r\n\r\n{body}\r\n"
        )
    }

    fn mbox(parts: &[String]) -> Vec<u8> {
        parts
            .iter()
            .map(|p| format!("From anna@klient.pl Sat Dec 19 12:00:00 2026\n{p}\n"))
            .collect::<String>()
            .into_bytes()
    }

    fn store() -> (Store, i64) {
        let s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("jan@firma.pl", "Jan").unwrap();
        (s, a)
    }

    #[test]
    fn splits_mbox_and_unescapes_from_lines() {
        let data = mbox(&[
            msg("a@x", None, "Jeden", "pierwsza\r\n>From stary cytat"),
            msg("b@x", None, "Dwa", "druga"),
        ]);
        let parts = split_messages(&data);
        assert_eq!(parts.len(), 2);
        let first = String::from_utf8(parts[0].clone()).unwrap();
        assert!(
            first.contains("\nFrom stary cytat"),
            "one '>' removed: {first:?}"
        );
        assert!(
            !first.contains("From anna@klient.pl Sat"),
            "separator line dropped"
        );
    }

    #[test]
    fn a_plain_eml_is_one_message_and_blank_input_is_none() {
        assert_eq!(
            split_messages(msg("a@x", None, "S", "b").as_bytes()).len(),
            1
        );
        assert!(split_messages(b"  \n\n").is_empty());
        assert!(split_messages(b"").is_empty());
    }

    #[test]
    fn import_persists_attachment_bytes_per_account() {
        let (mut store, account) = store();
        let other = store.ensure_account("other@example.org", "").unwrap();
        let raw = b"Message-ID: <attachment@example.org>\r\nFrom: a@example.org\r\nSubject: file\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"../../evil.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAEC/w==\r\n--x--\r\n";
        assert_eq!(
            import_into(&mut store, account, raw, "Import")
                .unwrap()
                .added,
            1
        );
        let message = store
            .list_messages(account, "Import", None, 1)
            .unwrap()
            .remove(0);
        let attachments = store.attachments(account, message.id).unwrap().unwrap();
        assert_eq!(attachments.state, "ready");
        assert_eq!(attachments.items[0].filename, "evil.txt");
        let id = attachments.items[0].id;
        assert_eq!(
            store.attachment_content(account, id).unwrap().unwrap().1,
            [0, 1, 2, 255]
        );
        assert!(store.attachment_content(other, id).unwrap().is_none());
        assert_eq!(
            import_into(&mut store, account, raw, "Import")
                .unwrap()
                .duplicates,
            1
        );
        assert_eq!(
            store
                .attachments(account, message.id)
                .unwrap()
                .unwrap()
                .items
                .len(),
            1
        );
    }

    #[test]
    fn imports_groups_threads_and_is_idempotent() {
        let (mut s, acc) = store();
        let data = mbox(&[
            msg("root@x", None, "Wycena", "prosimy"),
            msg("re1@x", Some("root@x"), "Re: Wycena", "odpowiedź"),
            msg("other@x", None, "Inny", "treść"),
        ]);
        let r = import_into(&mut s, acc, &data, "Import").unwrap();
        assert_eq!((r.found, r.added, r.duplicates, r.skipped), (3, 3, 0, 0));
        let rows = s.list_messages(acc, "Import", None, 10).unwrap();
        assert_eq!(rows.len(), 3);
        let thr = |subj: &str| rows.iter().find(|m| m.subject == subj).unwrap().gm_thrid;
        assert_eq!(
            thr("Wycena"),
            thr("Re: Wycena"),
            "reply shares the thread of its root"
        );
        assert_ne!(thr("Wycena"), thr("Inny"));

        let again = import_into(&mut s, acc, &data, "Import").unwrap();
        assert_eq!((again.added, again.duplicates), (0, 3));
        assert_eq!(s.message_count().unwrap(), 3);
    }

    #[test]
    fn garbage_is_skipped_and_message_without_id_still_dedupes() {
        let (mut s, acc) = store();
        let no_id = "From: A <a@b.pl>\r\nTo: c@d.pl\r\nSubject: Bez id\r\n\r\ntreść\r\n";
        let data = [mbox(&[no_id.to_string()]), b"From x\n\n".to_vec()].concat();
        let r = import_into(&mut s, acc, &data, "Import").unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(r.found, r.added + r.skipped);
        let again = import_into(&mut s, acc, &data, "Import").unwrap();
        assert_eq!(again.added, 0);
        assert_eq!(s.message_count().unwrap(), 1);
    }

    #[test]
    fn imported_mail_is_searchable() {
        let (mut s, acc) = store();
        import_into(
            &mut s,
            acc,
            msg("a@x", None, "Zażółć", "gęślą jaźń").as_bytes(),
            "Import",
        )
        .unwrap();
        assert_eq!(
            s.list_messages(acc, "Import", Some("gesla jazn"), 10)
                .unwrap()
                .len(),
            1
        );
    }
}
