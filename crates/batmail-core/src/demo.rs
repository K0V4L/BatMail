//! Demo mailbox served through the same `MailServer` interface as a real account, so the UI is
//! usable (and the sync path exercised) before Gmail login exists.

use crate::{
    store::{GmailMeta, Store},
    sync::{sync_folder, FetchedMessage, FolderStatus, MailServer},
    Result,
};

pub const ALL_MAIL: &str = "[Gmail]/All Mail";
pub const DEMO_ACCOUNT: &str = "jan.kowalski@firma.pl";
const DEMO_REMOVED: &str = "demo_removed";

/// Picks the account shown at start. With `with_demo` (development and tests) a fresh database gets
/// the demo mailbox, filled through the regular sync path; once the demo account is deleted it never
/// comes back. Returns 0 when there is no account at all.
pub fn startup_account(store: &mut Store, with_demo: bool) -> Result<i64> {
    let accounts = store.list_accounts()?;
    let has_demo = accounts.iter().any(|a| a.email == DEMO_ACCOUNT);
    if store.flag(DEMO_REMOVED)?.is_none() && (has_demo || (with_demo && accounts.is_empty())) {
        let id = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski")?;
        if store.message_count()? == 0 {
            sync_folder(store, &mut DemoServer, id, ALL_MAIL)?;
        }
        return Ok(id);
    }
    Ok(accounts.first().map_or(0, |a| a.id))
}

/// Remembers that the demo was deleted on purpose, so the next start does not bring it back.
pub fn mark_demo_removed(store: &Store) -> Result<()> {
    store.set_flag(DEMO_REMOVED, "1")
}

pub struct DemoServer;

#[allow(clippy::too_many_arguments)] // demo data helper, flat on purpose
fn raw(
    id: &str,
    date: &str,
    from: &str,
    to: &str,
    cc: Option<&str>,
    subject: &str,
    refs: Option<&str>,
    body: &str,
) -> Vec<u8> {
    let mut s = format!("Message-ID: <{id}>\r\nDate: {date}\r\nFrom: {from}\r\nTo: {to}\r\n");
    if let Some(cc) = cc {
        s.push_str(&format!("Cc: {cc}\r\n"));
    }
    if let Some(r) = refs {
        s.push_str(&format!("In-Reply-To: <{r}>\r\nReferences: <{r}>\r\n"));
    }
    s.push_str(&format!(
        "Subject: {subject}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{body}\r\n"
    ));
    s.into_bytes()
}

/// Same as [`raw`] with the body in a multipart/mixed message and the given attachments
/// (filename, MIME type, bytes), base64 encoded.
fn with_attachments(plain: Vec<u8>, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    use base64::Engine;
    let text = String::from_utf8(plain).expect("demo data is UTF-8");
    let (headers, body) = text
        .split_once("Content-Type: text/plain; charset=UTF-8\r\n\r\n")
        .expect("raw() layout");
    let mut s = format!("{headers}MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"demo-boundary\"\r\n\r\n--demo-boundary\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{body}");
    for (name, ct, data) in files {
        let b64 = base64::engine::general_purpose::STANDARD.encode(data);
        let wrapped: Vec<&str> = b64
            .as_bytes()
            .chunks(76)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect();
        s.push_str(&format!("--demo-boundary\r\nContent-Type: {ct}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", wrapped.join("\r\n")));
    }
    s.push_str("--demo-boundary--\r\n");
    s.into_bytes()
}

/// Same as [`raw`] as a multipart/alternative message: the text body, then an HTML body with
/// inline images (Content-ID, filename, MIME type, bytes) in a multipart/related part.
fn with_html(plain: Vec<u8>, html: &str, inline: &[(&str, &str, &str, &[u8])]) -> Vec<u8> {
    use base64::Engine;
    let text = String::from_utf8(plain).expect("demo data is UTF-8");
    let (headers, body) = text
        .split_once("Content-Type: text/plain; charset=UTF-8\r\n\r\n")
        .expect("raw() layout");
    let mut s = format!("{headers}MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"demo-alt\"\r\n\r\n--demo-alt\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{body}--demo-alt\r\nContent-Type: multipart/related; boundary=\"demo-rel\"\r\n\r\n--demo-rel\r\nContent-Type: text/html; charset=UTF-8\r\n\r\n{html}\r\n");
    for (cid, name, ct, data) in inline {
        let b64 = base64::engine::general_purpose::STANDARD.encode(data);
        s.push_str(&format!("--demo-rel\r\nContent-Type: {ct}; name=\"{name}\"\r\nContent-ID: <{cid}>\r\nContent-Disposition: inline; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n"));
    }
    s.push_str("--demo-rel--\r\n--demo-alt--\r\n");
    s.into_bytes()
}

/// HTML newsletter of the demo: a remote image (blocked until allowed), an inline `cid:` logo,
/// links, a script and a form that the reader must neutralise.
pub const DEMO_NEWSLETTER_HTML: &str = r#"<!DOCTYPE html>
<html lang="pl"><head><meta charset="utf-8"><title>Nowości grudnia</title>
<style>.box{border:1px solid #d0d7de;border-radius:6px;padding:12px;font-family:Helvetica,sans-serif}
.btn{display:inline-block;background:#1f6feb;color:#fff;padding:6px 12px;border-radius:4px;text-decoration:none}</style>
<script>document.title = "skrypt zadziałał";</script></head>
<body><div class="box"><p><img src="cid:logo@sklep.example" alt="Logo sklepu" width="16" height="16"> <b>Sklep Przykład</b></p>
<h2 style="color:#1f6feb">Nowości grudnia</h2>
<p><img src="https://example.invalid/banner.png" alt="Baner promocji" width="300" height="80"></p>
<p>Rabat 20% na całą zimową kolekcję do końca roku.</p>
<p><a class="btn" href="https://example.com/promocja">Zobacz ofertę</a></p>
<p>Pytania? <a href="mailto:pomoc@sklep.example">pomoc@sklep.example</a></p>
<form action="https://example.invalid/login"><input name="haslo" placeholder="hasło"></form>
<p style="font-size:11px;color:#666">Nie chcesz newslettera? <a href="https://example.com/wypisz" onclick="alert(1)">Wypisz się</a></p></div>
<img src="https://example.invalid/open-tracker.gif" width="1" height="1" alt="">
</body></html>"#;

const DEMO_INVOICE_HTML: &str = r#"<!DOCTYPE html>
<html lang="pl"><head><meta charset="utf-8"><title>Faktura VAT 12/2026</title>
<style>body{font-family:-apple-system,Helvetica,sans-serif;color:#222;margin:24px}h1{font-size:20px}
table{border-collapse:collapse;width:100%}td,th{border:1px solid #ccc;padding:6px 8px;text-align:left}
th{background:#eef3f8}.sum{font-weight:bold;text-align:right}</style></head>
<body><h1>Faktura VAT nr 12/2026</h1>
<p>Sprzedawca: Biuro Rachunkowe, ul. Przykładowa 1, 00-001 Warszawa<br>Nabywca: Jan Kowalski, Firma</p>
<table><tr><th>Usługa</th><th>Ilość</th><th>Netto</th><th>VAT</th><th>Brutto</th></tr>
<tr><td>Obsługa księgowa — grudzień 2026</td><td>1</td><td>800,00 zł</td><td>23%</td><td>984,00 zł</td></tr>
<tr><td colspan="4" class="sum">Razem do zapłaty</td><td class="sum">984,00 zł</td></tr></table>
<p>Termin płatności: 14 dni. <img src="https://example.invalid/tracker.png" alt="(zdalny obrazek zablokowany)"></p>
<script>document.body.append("Ten skrypt nie powinien się wykonać w podglądzie.")</script>
</body></html>"#;

const DEMO_NOTE_TXT: &str =
    "Uwagi do faktury 12/2026\n\n- płatność przelewem\n- w tytule podaj numer faktury\n";

/// 16×16 PNG (blue square), the smallest picture that shows image preview works.
const DEMO_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x91, 0x68,
    0x36, 0x00, 0x00, 0x00, 0x16, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xb0, 0x6e, 0xfa, 0x46,
    0x12, 0x62, 0x18, 0xd5, 0x30, 0xaa, 0x61, 0xf8, 0x6a, 0x00, 0x00, 0x87, 0x07, 0xb3, 0x10, 0xb6,
    0x9f, 0xfd, 0x97, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn meta(uid: u32, thrid: u64, labels: &[&str], seen: bool, starred: bool) -> GmailMeta {
    GmailMeta {
        uid,
        gm_msgid: 5000 + uid as u64,
        gm_thrid: thrid,
        labels: labels.iter().map(|s| s.to_string()).collect(),
        seen,
        starred,
    }
}

impl MailServer for DemoServer {
    fn select(&mut self, _: &str) -> Result<FolderStatus> {
        Ok(FolderStatus {
            uidvalidity: 1,
            uid_next: 7,
            exists: None,
        })
    }

    fn fetch_after(&mut self, _: &str, after_uid: u32, limit: u32) -> Result<Vec<FetchedMessage>> {
        let all = vec![
            FetchedMessage {
                meta: meta(1, 101, &["INBOX"], false, true),
                raw: raw("abc101@klient.pl", "Sat, 19 Dec 2026 14:20:00 +0100", "Anna Nowak <anna.nowak@klient.pl>", "oferta@firma.pl", Some("Marek Wiśniewski <marek.wisniewski@klient.pl>"), "Zapytanie ofertowe — wdrożenie", None,
                    "Dzień dobry,\n\nprosimy o przygotowanie wyceny wdrożenia na Q1 2027. Czy możemy umówić się na krótką rozmowę w przyszłym tygodniu?\n\nPozdrawiam,\nAnna Nowak"),
            },
            FetchedMessage {
                meta: meta(2, 102, &["INBOX", "Faktury"], true, false),
                raw: with_attachments(raw("inv102@ksiegowosc.pl", "Sat, 19 Dec 2026 11:05:00 +0100", "Biuro Rachunkowe <faktury@ksiegowosc.pl>", DEMO_ACCOUNT, None, "Faktura VAT 12/2026", None,
                    "W załączeniu przesyłamy fakturę za grudzień. Termin płatności: 14 dni."),
                    &[("Faktura_12_2026.html", "text/html; charset=UTF-8", DEMO_INVOICE_HTML.as_bytes()),
                      ("uwagi.txt", "text/plain; charset=UTF-8", DEMO_NOTE_TXT.as_bytes()),
                      ("logo.png", "image/png", DEMO_PNG)]),
            },
            FetchedMessage {
                meta: meta(3, 103, &["INBOX"], true, false),
                raw: raw("int103@firma.pl", "Fri, 18 Dec 2026 16:40:00 +0100", "Piotr Zieliński <piotr@firma.pl>", DEMO_ACCOUNT, None, "Status projektu wewnętrznego", None,
                    "Hej, wrzuciłem poprawki do repozytorium. Daj znać, czy wszystko buduje się lokalnie. <b>to nie jest pogrubienie</b>"),
            },
            FetchedMessage {
                meta: meta(4, 103, &["INBOX"], false, false),
                raw: raw("int103b@firma.pl", "Sat, 19 Dec 2026 09:10:00 +0100", DEMO_ACCOUNT, "piotr@firma.pl", None, "Re: Status projektu wewnętrznego", Some("int103@firma.pl"),
                    "Buduje się, dzięki. Jutro scalę gałąź."),
            },
            FetchedMessage {
                meta: meta(5, 104, &["SENT"], true, false),
                raw: raw("sent104@firma.pl", "Thu, 17 Dec 2026 10:00:00 +0100", DEMO_ACCOUNT, "anna.nowak@klient.pl", None, "Oferta wstępna", None,
                    "Dzień dobry, przesyłam ofertę wstępną. Pozdrawiam, Jan Kowalski"),
            },
            FetchedMessage {
                meta: meta(6, 105, &["INBOX"], false, false),
                raw: with_html(raw("news105@sklep.example", "Fri, 18 Dec 2026 08:30:00 +0100", "Sklep Przykład <newsletter@sklep.example>", DEMO_ACCOUNT, None, "Nowości grudnia", None,
                    "Sklep Przykład: nowości grudnia. Rabat 20% na całą zimową kolekcję do końca roku. Zobacz ofertę: https://example.com/promocja"),
                    DEMO_NEWSLETTER_HTML,
                    &[("logo@sklep.example", "logo.png", "image/png", DEMO_PNG)]),
            },
        ];
        Ok(all
            .into_iter()
            .filter(|m| m.meta.uid > after_uid)
            .take(limit as usize)
            .collect())
    }

    fn fetch_newest(
        &mut self,
        folder: &str,
        above_uid: u32,
        up_to_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>> {
        let mut all = self.fetch_after(folder, above_uid, u32::MAX)?;
        all.retain(|m| m.meta.uid <= up_to_uid);
        Ok(all.split_off(all.len().saturating_sub(limit as usize)))
    }
    fn fetch_state(&mut self, _: &str, _: u32) -> Result<Vec<GmailMeta>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_demo_does_not_come_back() {
        let mut store = Store::open_in_memory().unwrap();
        let demo = startup_account(&mut store, true).unwrap();
        assert_eq!(store.message_count().unwrap(), 6);
        let gmail = store.ensure_account("me@gmail.com", "").unwrap();
        let book = store.main_book(demo).unwrap();
        store.save_contact(book, None, "", "x@y.pl", "").unwrap();
        store.queue_outbox(demo, "send_message", "{}").unwrap();
        // A restart with both accounts keeps showing the demo first.
        assert_eq!(startup_account(&mut store, true).unwrap(), demo);

        mark_demo_removed(&store).unwrap();
        assert!(store.delete_account(demo).unwrap());
        assert!(!store.delete_account(demo).unwrap());
        assert_eq!(store.message_count().unwrap(), 0);
        let fts: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM messages_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fts, 0);
        assert!(store.list_contacts(book).unwrap().is_empty());
        assert_eq!(startup_account(&mut store, true).unwrap(), gmail);
        assert_eq!(store.list_accounts().unwrap().len(), 1);

        // Even with no account left, the demo is not recreated.
        assert!(store.delete_account(gmail).unwrap());
        assert_eq!(startup_account(&mut store, true).unwrap(), 0);
        assert!(store.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn a_released_app_starts_empty_but_keeps_an_existing_demo() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(startup_account(&mut store, false).unwrap(), 0);
        assert!(store.list_accounts().unwrap().is_empty());
        let demo = startup_account(&mut store, true).unwrap();
        assert_eq!(startup_account(&mut store, false).unwrap(), demo);
    }

    #[test]
    fn demo_mailbox_syncs() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        let r = sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 6);
        assert_eq!(store.list_threads(acc, "INBOX", None, 50).unwrap().len(), 4);
        assert_eq!(store.list_threads(acc, "SENT", None, 50).unwrap().len(), 1);
        assert_eq!(
            store.list_threads(acc, "STARRED", None, 50).unwrap().len(),
            1
        );
        // Thread 103 holds the original and the reply, oldest first.
        let msgs = store.thread_messages(acc, 103).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].references, vec!["<int103@firma.pl>"]);
    }

    #[test]
    fn local_deletion_removes_inbox_and_sent_without_refetching_on_incremental_sync() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store.ensure_account(DEMO_ACCOUNT, "Jan").unwrap();
        let other = store.ensure_account("other@example.org", "").unwrap();
        sync_folder(&mut store, &mut DemoServer, account, ALL_MAIL).unwrap();
        let inbox = store
            .list_messages(account, "INBOX", Some("Faktura"), 50)
            .unwrap()[0]
            .id;
        let sent = store.list_messages(account, "SENT", None, 50).unwrap()[0].id;

        assert!(store.delete_local_message(other, inbox).is_err());
        assert!(store.get_message(account, inbox).unwrap().is_some());
        store.delete_local_message(account, inbox).unwrap();
        store.delete_local_message(account, sent).unwrap();
        assert!(store.get_message(account, inbox).unwrap().is_none());
        assert!(store
            .list_messages(account, "INBOX", Some("Faktura"), 50)
            .unwrap()
            .is_empty());
        assert!(store
            .list_messages(account, "SENT", None, 50)
            .unwrap()
            .is_empty());
        assert!(store.attachments(account, inbox).unwrap().is_none());

        sync_folder(&mut store, &mut DemoServer, account, ALL_MAIL).unwrap();
        assert!(store.get_message(account, inbox).unwrap().is_none());
        assert!(store
            .list_messages(account, "SENT", None, 50)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn local_deletion_failure_keeps_message_and_search_index_for_retry() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store.ensure_account(DEMO_ACCOUNT, "Jan").unwrap();
        sync_folder(&mut store, &mut DemoServer, account, ALL_MAIL).unwrap();
        let message = store
            .list_messages(account, "INBOX", Some("Faktura"), 50)
            .unwrap()[0]
            .id;
        store
            .conn
            .execute_batch("ALTER TABLE messages_fts RENAME TO hidden_messages_fts")
            .unwrap();
        assert!(store.delete_local_message(account, message).is_err());
        assert!(store.get_message(account, message).unwrap().is_some());
        store
            .conn
            .execute_batch("ALTER TABLE hidden_messages_fts RENAME TO messages_fts")
            .unwrap();
        assert_eq!(
            store
                .list_messages(account, "INBOX", Some("Faktura"), 50)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .attachments(account, message)
                .unwrap()
                .unwrap()
                .items
                .len(),
            3
        );
        store.delete_local_message(account, message).unwrap();
        assert!(store.get_message(account, message).unwrap().is_none());
    }

    #[test]
    fn demo_invoice_has_attachments_that_can_be_read_and_deleted() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let other = store.ensure_account("other@example.org", "").unwrap();
        let invoice = store.thread_messages(acc, 102).unwrap().remove(0);
        assert!(invoice.has_attachments);
        assert!(invoice.body_text.contains("fakturę za grudzień"));
        let list = store.attachments(acc, invoice.id).unwrap().unwrap();
        assert_eq!(list.state, "ready");
        let names: Vec<_> = list.items.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, ["Faktura_12_2026.html", "uwagi.txt", "logo.png"]);
        assert!(list.items.iter().all(|a| a.available && !a.risky));
        let (name, ct, bytes) = store
            .attachment_file(acc, list.items[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(name, "Faktura_12_2026.html");
        assert!(ct.starts_with("text/html"));
        assert_eq!(bytes, DEMO_INVOICE_HTML.as_bytes());
        assert_eq!(
            store
                .attachment_file(acc, list.items[2].id)
                .unwrap()
                .unwrap()
                .2,
            DEMO_PNG
        );
        assert!(store
            .attachment_file(other, list.items[0].id)
            .unwrap()
            .is_none());
        assert_eq!(
            store
                .message_attachment_files(acc, invoice.id)
                .unwrap()
                .len(),
            3
        );
        assert!(store
            .message_attachment_files(other, invoice.id)
            .unwrap()
            .is_empty());

        assert!(!store
            .delete_attachment_content(other, list.items[1].id)
            .unwrap());
        assert!(store
            .delete_attachment_content(acc, list.items[1].id)
            .unwrap());
        let after = store.attachments(acc, invoice.id).unwrap().unwrap();
        assert!(!after.items[1].available);
        assert!(after.items[0].available);
        assert_eq!(
            store
                .message_attachment_files(acc, invoice.id)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn outbox_round_trip_and_state_changes() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        store
            .queue_outbox(acc, "send_message", r#"{"subject":"x"}"#)
            .unwrap();
        assert_eq!(
            store.outbox().unwrap(),
            vec![(
                1,
                "send_message".to_string(),
                r#"{"subject":"x"}"#.to_string()
            )]
        );

        store.set_thread_seen(acc, 101, true).unwrap();
        assert!(!store
            .list_threads(acc, "INBOX", None, 10)
            .unwrap()
            .iter()
            .any(|t| t.gm_thrid == 101 && t.unread));
        store.set_thread_starred(acc, 102, true).unwrap();
        assert_eq!(
            store.list_threads(acc, "STARRED", None, 10).unwrap().len(),
            2
        );
    }

    #[test]
    fn message_rows_labels_and_single_message() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();

        let rows = store.list_messages(acc, "INBOX", None, 50).unwrap();
        assert_eq!(rows.len(), 5, "one row per message, not per thread");
        assert!(
            rows.windows(2).all(|w| w[0].date_ts >= w[1].date_ts),
            "newest first"
        );
        assert_eq!(
            store
                .list_messages(acc, "INBOX", Some("wycen"), 50)
                .unwrap()
                .len(),
            1
        );

        let labels = store.list_labels(acc).unwrap();
        let inbox = labels.iter().find(|l| l.label == "INBOX").unwrap();
        assert_eq!((inbox.total, inbox.unread), (5, 3));
        assert_eq!(
            labels.iter().find(|l| l.label == "STARRED").unwrap().total,
            1
        );

        let id = rows[0].id;
        let msg = store.get_message(acc, id).unwrap().unwrap();
        assert_eq!(msg.id, id);
        assert!(store.get_message(acc, 9999).unwrap().is_none());
        store.set_seen(id, true).unwrap();
        store.set_message_starred(id, true).unwrap();
        let again = store.list_messages(acc, "STARRED", None, 50).unwrap();
        assert!(again.iter().any(|r| r.id == id && r.seen));
    }

    #[test]
    fn sorting_office_labels_colours_and_is_idempotent() {
        use crate::filters::{Action, Condition, Field, Filter, MatchMode, Op};
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();

        let clients = Filter {
            manual: false,
            id: "klienci".into(),
            name: "Klienci".into(),
            enabled: true,
            mode: MatchMode::All,
            conditions: vec![Condition::Text {
                field: Field::From,
                op: Op::EndsWith,
                value: "@klient.pl".into(),
                negate: false,
                header: String::new(),
            }],
            actions: vec![
                Action::AddLabel {
                    label: "Klienci".into(),
                },
                Action::SetColor {
                    color: "green".into(),
                },
                Action::MarkRead,
            ],
            stop: false,
            category: Default::default(),
        };
        let r = store
            .run_filters(acc, std::slice::from_ref(&clients))
            .unwrap();
        assert_eq!((r.processed, r.changed), (6, 1));
        let rows = store.list_messages(acc, "Klienci", None, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].color.as_deref(), Some("green"));
        assert!(rows[0].seen);

        let again = store.run_filters(acc, &[clients]).unwrap();
        assert_eq!(again.changed, 0, "second run changes nothing");
    }

    #[test]
    fn v1_database_is_migrated() {
        let dir = std::env::temp_dir().join(format!("batmail-mig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.sqlite");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE accounts (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, display_name TEXT NOT NULL DEFAULT '');
                 CREATE TABLE folders (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, name TEXT NOT NULL, uidvalidity INTEGER NOT NULL DEFAULT 0, last_uid INTEGER NOT NULL DEFAULT 0, UNIQUE (account_id, name));
                 CREATE TABLE messages (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, folder_id INTEGER NOT NULL, uid INTEGER NOT NULL, gm_msgid INTEGER NOT NULL, gm_thrid INTEGER NOT NULL,
                    rfc_message_id TEXT NOT NULL DEFAULT '', in_reply_to TEXT NOT NULL DEFAULT '', references_json TEXT NOT NULL DEFAULT '[]', subject TEXT NOT NULL DEFAULT '',
                    from_name TEXT NOT NULL DEFAULT '', from_email TEXT NOT NULL DEFAULT '', date_ts INTEGER NOT NULL DEFAULT 0, snippet TEXT NOT NULL DEFAULT '',
                    body_text TEXT NOT NULL DEFAULT '', body_html TEXT, has_attachments INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0, starred INTEGER NOT NULL DEFAULT 0,
                    UNIQUE (account_id, gm_msgid));
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert!(store
            .list_messages(1, "INBOX", None, 10)
            .unwrap()
            .is_empty());
        drop(store);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn address_book_from_mail() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let own = vec![DEMO_ACCOUNT.to_string(), "oferta@firma.pl".to_string()];

        let by_name = store.suggest_contacts(acc, "ann", &own, 5).unwrap();
        assert_eq!(by_name[0].email, "anna.nowak@klient.pl");
        assert_eq!(by_name[0].name, "Anna Nowak");
        assert!(
            by_name[0].count >= 2,
            "sender of one message and recipient of another"
        );

        assert_eq!(
            store
                .suggest_contacts(acc, "wisniew", &own, 5)
                .unwrap()
                .len(),
            1,
            "Cc recipient, accents folded"
        );
        assert_eq!(
            store.suggest_contacts(acc, "Zielin", &own, 5).unwrap()[0].email,
            "piotr@firma.pl"
        );
        let all = store.suggest_contacts(acc, "", &own, 50).unwrap();
        assert!(
            all.iter().all(|c| !own.contains(&c.email)),
            "own addresses excluded"
        );
        assert!(
            store
                .suggest_contacts(acc, "klient.pl", &own, 5)
                .unwrap()
                .len()
                >= 2
        );
        assert!(store
            .suggest_contacts(acc, "zzz", &own, 5)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn virtual_folders_follow_message_state() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let count = |s: &Store, l: &str| s.list_messages(acc, l, None, 50).unwrap().len() as i64;
        let info = |s: &Store, l: &str| {
            s.list_labels(acc)
                .unwrap()
                .into_iter()
                .find(|x| x.label == l)
                .unwrap()
        };
        let unread = count(&store, "UNREAD");
        assert!(unread > 0);
        assert_eq!(info(&store, "UNREAD").total, unread);
        let first = store.list_messages(acc, "UNREAD", None, 50).unwrap()[0].id;
        store.set_seen(first, true).unwrap();
        assert_eq!(count(&store, "UNREAD"), unread - 1);
        assert_eq!(count(&store, "PARKED"), 0);
        store.set_message_parked(first, true).unwrap();
        assert_eq!(count(&store, "PARKED"), 1);
        assert_eq!(info(&store, "PARKED").total, 1);
        assert_eq!(
            count(&store, "ATTACHMENTS"),
            info(&store, "ATTACHMENTS").total
        );
    }

    #[test]
    fn parking_and_size_in_message_rows() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let rows = store.list_messages(acc, "INBOX", None, 50).unwrap();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| !r.parked && r.size > 0));
        let id = rows[0].id;
        store.set_message_parked(id, true).unwrap();
        let rows = store.list_messages(acc, "INBOX", None, 50).unwrap();
        assert_eq!(
            rows.iter()
                .filter(|r| r.parked)
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            vec![id]
        );
        store.set_message_parked(id, false).unwrap();
        let rows = store.list_messages(acc, "INBOX", None, 50).unwrap();
        assert!(rows.iter().all(|r| !r.parked));
    }

    #[test]
    fn local_delete_goes_to_trash_and_can_be_restored_or_emptied() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let ids = |s: &Store, l: &str| {
            s.list_messages(acc, l, None, 50)
                .unwrap()
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        let total = |s: &Store, l: &str| {
            s.list_labels(acc)
                .unwrap()
                .into_iter()
                .find(|x| x.label == l)
                .map_or(0, |x| x.total)
        };
        let inbox = ids(&store, "INBOX");
        let inbox_total = total(&store, "INBOX");
        assert!(ids(&store, "TRASH").is_empty());
        let id = inbox[0];
        store.set_message_parked(id, true).unwrap();
        store.trash_local_message(acc, id).unwrap();
        assert!(!ids(&store, "INBOX").contains(&id));
        assert!(!ids(&store, "PARKED").contains(&id));
        assert_eq!(ids(&store, "TRASH"), vec![id]);
        assert_eq!(total(&store, "TRASH"), 1);
        assert_eq!(total(&store, "INBOX"), inbox_total - 1);
        assert!(store.list_messages(acc, "TRASH", None, 50).unwrap()[0].trashed);
        // A sync does not bring it back out of Trash.
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        assert_eq!(ids(&store, "TRASH"), vec![id]);

        store.restore_from_trash(acc, id).unwrap();
        assert_eq!(ids(&store, "INBOX"), inbox);
        assert!(ids(&store, "PARKED").contains(&id));
        assert!(ids(&store, "TRASH").is_empty());

        let count = store.message_count().unwrap();
        store.trash_local_message(acc, id).unwrap();
        assert_eq!(store.empty_trash(acc).unwrap(), 1);
        assert_eq!(store.message_count().unwrap(), count - 1);
        assert!(ids(&store, "TRASH").is_empty());
        // Emptied Trash is not downloaded again.
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        assert_eq!(store.message_count().unwrap(), count - 1);
    }

    #[test]
    fn saved_contacts_crud_and_suggestions() {
        let mut store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account(DEMO_ACCOUNT, "Jan Kowalski").unwrap();
        sync_folder(&mut store, &mut DemoServer, acc, ALL_MAIL).unwrap();
        let own = vec![DEMO_ACCOUNT.to_string()];

        let c = store
            .save_contact(
                store.main_book(acc).unwrap(),
                None,
                " Ania N. ",
                "ANNA.NOWAK@klient.pl",
                "kluczowa klientka",
            )
            .unwrap();
        assert_eq!(c.name, "Ania N.");
        // The same address as seen in mail: one entry, saved name wins, saved ranks first.
        let sug = store.suggest_contacts(acc, "anna", &own, 10).unwrap();
        assert_eq!(
            sug.iter()
                .filter(|s| s.email.eq_ignore_ascii_case("anna.nowak@klient.pl"))
                .count(),
            1
        );
        assert!(sug[0].saved && sug[0].name == "Ania N.");

        // A contact nobody wrote to yet is suggested too.
        store
            .save_contact(
                store.main_book(acc).unwrap(),
                None,
                "Zenon Nowy",
                "zenon@nowy.pl",
                "",
            )
            .unwrap();
        assert_eq!(
            store.suggest_contacts(acc, "zen", &own, 10).unwrap()[0].email,
            "zenon@nowy.pl"
        );

        // Validation and uniqueness (case-insensitive).
        assert!(store
            .save_contact(store.main_book(acc).unwrap(), None, "x", "bez-malpy", "")
            .is_err());
        assert!(store
            .save_contact(store.main_book(acc).unwrap(), None, "x", "a b@c.pl", "")
            .is_err());
        assert!(store
            .save_contact(
                store.main_book(acc).unwrap(),
                None,
                "Dup",
                "anna.nowak@KLIENT.pl",
                ""
            )
            .is_err());

        // Edit keeps the id; renaming onto another contact's address is refused.
        let edited = store
            .save_contact(
                store.main_book(acc).unwrap(),
                Some(c.id),
                "Anna Nowak",
                "anna.nowak@klient.pl",
                "",
            )
            .unwrap();
        assert_eq!(edited.id, c.id);
        assert!(store
            .save_contact(
                store.main_book(acc).unwrap(),
                Some(c.id),
                "Anna",
                "zenon@nowy.pl",
                ""
            )
            .is_err());
        assert!(store
            .save_contact(
                store.main_book(acc).unwrap(),
                Some(9999),
                "?",
                "kto@gdzies.pl",
                ""
            )
            .is_err());

        let list = store.list_contacts(store.main_book(acc).unwrap()).unwrap();
        assert_eq!(list.len(), 2);
        store
            .delete_contact(store.main_book(acc).unwrap(), c.id)
            .unwrap();
        assert_eq!(
            store
                .list_contacts(store.main_book(acc).unwrap())
                .unwrap()
                .len(),
            1
        );
    }
}
