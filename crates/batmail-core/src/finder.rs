//! Message Finder and virtual folders of The Bat!: a search over chosen fields in every account
//! and folder. A virtual folder is a saved search; the unified Inbox is one too.

use crate::{
    store::{fts_query, ListView, MessageRow, Store},
    Result,
};
use rusqlite::ToSql;
use serde::Deserialize;

/// Every condition given has to hold; empty ones are left out. Local Trash is never searched,
/// Spam and the server's Trash only when `label` names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Finder {
    /// `None`: all accounts.
    pub account: Option<i64>,
    /// Folder, by its label; `None`: all folders.
    pub label: Option<String>,
    /// Words anywhere: subject, sender or text.
    pub text: String,
    pub from: String,
    /// To or Cc.
    pub to: String,
    /// Address of the sender or of a recipient: all mail exchanged with it.
    pub party: String,
    pub subject: String,
    pub body: String,
    /// Unix time, from and up to (not including).
    pub since: Option<i64>,
    pub until: Option<i64>,
    /// Bytes, of the message text.
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    /// Only messages with attachments / unread / starred.
    pub attachments: bool,
    pub unread: bool,
    pub starred: bool,
    /// With a reminder set.
    pub reminder: bool,
}

pub(crate) const SIZE: &str =
    "length(CAST(m.body_text AS BLOB)) + length(CAST(COALESCE(m.body_html, '') AS BLOB))";

/// Text for LIKE with `\` as the escape character, matching anywhere.
fn like(text: &str) -> String {
    let mut out = String::from("%");
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl Finder {
    fn conditions(&self, extra: &str) -> (String, Vec<Box<dyn ToSql>>) {
        let mut sql = vec!["m.trashed = 0".to_string()];
        let mut params: Vec<Box<dyn ToSql>> = Vec::new();
        let mut add = |condition: &str, value: Box<dyn ToSql>| {
            params.push(value);
            sql.push(condition.replace('$', &format!("?{}", params.len())));
        };
        if let Some(id) = self.account {
            add("m.account_id = $", Box::new(id));
        }
        match self.label.as_deref().filter(|l| !l.is_empty()) {
            Some(label) => add(
                "EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id AND ml.label = $)",
                Box::new(label.to_string()),
            ),
            None => add(
                "NOT EXISTS (SELECT 1 FROM message_labels ml
                    WHERE ml.message_id = m.id AND ml.label IN ('SPAM', $))",
                Box::new("TRASH"),
            ),
        }
        let words: Vec<String> = [
            ("", self.text.as_str()),
            ("", extra),
            ("sender : ", &self.from),
            ("subject : ", &self.subject),
            ("body : ", &self.body),
        ]
        .iter()
        .filter_map(|(column, text)| fts_query(text).map(|q| format!("{column}({q})")))
        .collect();
        if !words.is_empty() {
            add(
                "m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH $)",
                Box::new(words.join(" AND ")),
            );
        }
        // Recipients are not in the text index.
        for word in self.to.split_whitespace() {
            add(
                "EXISTS (SELECT 1 FROM message_recipients r WHERE r.message_id = m.id
                    AND (r.email LIKE $ ESCAPE '\\' OR r.name LIKE $ ESCAPE '\\'))",
                Box::new(like(word)),
            );
        }
        if !self.party.trim().is_empty() {
            add(
                "(m.from_email LIKE $ ESCAPE '\\' OR EXISTS (SELECT 1 FROM message_recipients r
                    WHERE r.message_id = m.id AND r.email LIKE $ ESCAPE '\\'))",
                // A whole address means just that one, a part of it (a domain) any that has it.
                Box::new(match self.party.trim().split_once('@') {
                    Some((user, host)) if !user.is_empty() && !host.is_empty() => {
                        let any = like(self.party.trim());
                        any[1..any.len() - 1].to_string()
                    }
                    _ => like(self.party.trim()),
                }),
            );
        }
        for (condition, value) in [
            ("m.date_ts >= $", self.since),
            ("m.date_ts < $", self.until),
        ] {
            if let Some(v) = value {
                add(condition, Box::new(v));
            }
        }
        if let Some(v) = self.min_size {
            add(&format!("{SIZE} >= $"), Box::new(v));
        }
        if let Some(v) = self.max_size {
            add(&format!("{SIZE} <= $"), Box::new(v));
        }
        for (on, condition) in [
            (self.attachments, "m.has_attachments = 1"),
            (self.unread, "m.seen = 0"),
            (self.starred, "m.starred = 1"),
            (
                self.reminder,
                "EXISTS (SELECT 1 FROM reminders r WHERE r.message_id = m.id)",
            ),
        ] {
            if on {
                sql.push(condition.into());
            }
        }
        (format!("WHERE {}", sql.join(" AND ")), params)
    }
}

/// Number of messages a search finds, and of unread ones among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Found {
    pub total: i64,
    pub unread: i64,
}

impl Store {
    /// `extra`: words from the quick search box over the results.
    pub fn find_messages(
        &self,
        finder: &Finder,
        extra: &str,
        view: ListView,
        limit: u32,
    ) -> Result<Vec<MessageRow>> {
        let (condition, params) = finder.conditions(extra);
        let params: Vec<&dyn ToSql> = params.iter().map(|p| p.as_ref()).collect();
        self.select_rows(&condition, &params, view, limit)
    }

    pub fn count_found(&self, finder: &Finder) -> Result<Found> {
        let (condition, params) = finder.conditions("");
        let params: Vec<&dyn ToSql> = params.iter().map(|p| p.as_ref()).collect();
        Ok(self.conn.query_row(
            &format!("SELECT COUNT(*), COALESCE(SUM(m.seen = 0), 0) FROM messages m {condition}"),
            params.as_slice(),
            |r| {
                Ok(Found {
                    total: r.get(0)?,
                    unread: r.get(1)?,
                })
            },
        )?)
    }

    /// The account a message belongs to: a search shows messages of several accounts at once.
    pub fn message_account(&self, message_id: i64) -> Result<i64> {
        self.owner("SELECT account_id FROM messages WHERE id = ?1", message_id)
    }

    pub fn attachment_account(&self, attachment_id: i64) -> Result<i64> {
        self.owner(
            "SELECT m.account_id FROM message_attachments a JOIN messages m ON m.id = a.message_id
             WHERE a.id = ?1",
            attachment_id,
        )
    }

    pub fn delivery_account(&self, id: i64) -> Result<i64> {
        self.owner("SELECT account_id FROM outbox_mutations WHERE id = ?1", id)
    }

    fn owner(&self, sql: &str, id: i64) -> Result<i64> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(sql, [id], |r| r.get(0))
            .optional()?
            .ok_or_else(|| crate::Error::Invalid("wiadomość nie istnieje".into()))
    }

    /// Ids grouped by the account they belong to; unknown ids are left out.
    pub fn by_account(&self, ids: &[i64]) -> Result<Vec<(i64, Vec<i64>)>> {
        let mut out: Vec<(i64, Vec<i64>)> = Vec::new();
        for &id in ids {
            let Ok(account) = self.message_account(id) else {
                continue;
            };
            match out.iter_mut().find(|(a, _)| *a == account) {
                Some((_, list)) => list.push(id),
                None => out.push((account, vec![id])),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        parse::parse_message,
        store::{GmailMeta, Upserted},
    };

    fn add(s: &mut Store, account: i64, n: u64, labels: &[&str], headers: &str, body: &str) -> i64 {
        let folder = s.ensure_folder(account, "All").unwrap();
        let raw = format!("{headers}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}");
        let meta = GmailMeta {
            uid: n as u32,
            gm_msgid: n,
            gm_thrid: n,
            labels: labels.iter().map(|l| l.to_string()).collect(),
            ..Default::default()
        };
        match s
            .upsert_message(
                account,
                folder,
                &meta,
                &parse_message(raw.as_bytes()).unwrap(),
            )
            .unwrap()
        {
            Upserted::Inserted(id) | Upserted::Updated(id) => id,
        }
    }

    fn setup() -> (Store, i64, i64, [i64; 4]) {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("a@x.pl", "").unwrap();
        let b = s.ensure_account("b@x.pl", "").unwrap();
        let ids = [
            add(&mut s, a, 1, &["INBOX"], "From: Łucja <lucja@klient.pl>\r\nTo: a@x.pl\r\nSubject: Oferta\r\nDate: Tue, 01 Dec 2026 10:00:00 +0000", "wycena okien"),
            add(&mut s, b, 2, &["INBOX", "Faktury"], "From: biuro@firma.pl\r\nTo: b@x.pl\r\nCc: Jan_K <jan_k@firma.pl>\r\nSubject: Faktura\r\nDate: Thu, 10 Dec 2026 10:00:00 +0000", "oferta w treści"),
            add(&mut s, a, 3, &["SPAM"], "From: spam@zly.example\r\nTo: a@x.pl\r\nSubject: Oferta życia\r\nDate: Fri, 11 Dec 2026 10:00:00 +0000", "x"),
            add(&mut s, b, 4, &["SENT"], "From: b@x.pl\r\nTo: lucja@klient.pl\r\nSubject: Re\r\nDate: Sat, 12 Dec 2026 10:00:00 +0000", &"długa ".repeat(500)),
        ];
        (s, a, b, ids)
    }

    #[test]
    fn finds_by_field_in_every_account_but_not_in_spam() {
        let (s, a, b, ids) = setup();
        let find = |f: Finder| {
            let mut v: Vec<i64> = s
                .find_messages(&f, "", ListView::default(), 50)
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect();
            assert_eq!(s.count_found(&f).unwrap().total, v.len() as i64);
            v.sort();
            v
        };
        let text = |t: &str| t.to_string();
        assert_eq!(
            find(Finder {
                text: text("oferta"),
                ..Default::default()
            }),
            [ids[0], ids[1]]
        );
        assert_eq!(
            find(Finder {
                subject: text("ofer"),
                ..Default::default()
            }),
            [ids[0]]
        );
        assert_eq!(
            find(Finder {
                body: text("oferta"),
                ..Default::default()
            }),
            [ids[1]]
        );
        assert_eq!(
            find(Finder {
                from: text("lucja"),
                ..Default::default()
            }),
            [ids[0]]
        );
        assert_eq!(
            find(Finder {
                to: text("lucja@klient"),
                ..Default::default()
            }),
            [ids[3]]
        );
        // `_` is a letter here, not "any character".
        assert_eq!(
            find(Finder {
                to: text("jan_k@"),
                ..Default::default()
            }),
            [ids[1]]
        );
        assert!(find(Finder {
            to: text("jan%k"),
            ..Default::default()
        })
        .is_empty());
        assert_eq!(
            find(Finder {
                label: Some("SPAM".into()),
                ..Default::default()
            }),
            [ids[2]]
        );
        assert_eq!(
            find(Finder {
                label: Some("INBOX".into()),
                ..Default::default()
            }),
            [ids[0], ids[1]]
        );
        assert_eq!(
            find(Finder {
                account: Some(b),
                ..Default::default()
            }),
            [ids[1], ids[3]]
        );
        assert_eq!(
            find(Finder {
                min_size: Some(1000),
                ..Default::default()
            }),
            [ids[3]]
        );
        let party = |p: &str| {
            find(Finder {
                party: text(p),
                ..Default::default()
            })
        };
        assert_eq!(party("LUCJA@klient.pl"), [ids[0], ids[3]]);
        assert!(party("cja@klient.pl").is_empty());
        assert_eq!(party("@firma.pl"), [ids[1]]);
        let day = 86_400;
        let first = s.get_message(a, ids[0]).unwrap().unwrap().date_ts;
        assert_eq!(
            find(Finder {
                since: Some(first - day),
                until: Some(first + day),
                ..Default::default()
            }),
            [ids[0]]
        );
        // An apostrophe or an operator in the text is just text.
        assert!(find(Finder {
            text: text("O'Neil AND NOT ("),
            ..Default::default()
        })
        .is_empty());
    }

    #[test]
    fn results_know_their_account() {
        let (s, a, b, ids) = setup();
        let rows = s
            .find_messages(&Finder::default(), "faktura", ListView::default(), 10)
            .unwrap();
        assert_eq!((rows.len(), rows[0].account_id), (1, b));
        assert_eq!(s.message_account(ids[0]).unwrap(), a);
        assert!(s.message_account(999).is_err());
        assert_eq!(
            s.by_account(&[ids[0], ids[1], ids[2], 999]).unwrap(),
            [(a, vec![ids[0], ids[2]]), (b, vec![ids[1]])]
        );
    }
}
