//! Sorting Office events, modelled on The Bat!: filters of a category run when mail arrives
//! (incoming or outgoing, by sender), when the user reads a message and when they answer it.
//!
//! Each message is processed at most once per event (`filter_events`), so effects that reach
//! outside the mailbox (sending mail, writing files, starting a program) are never repeated.
//! Safeguards for effects that send mail or start a program:
//! - never on imported mail, mail older than `MAX_OUTBOUND_AGE_SECS` or incoming mail that was
//!   already read when it arrived (a first full download of a mailbox must not answer old mail);
//! - at most `MAX_OUTBOUND_PER_RUN` per run;
//! - auto-replies never answer automated mail (`Auto-Submitted`, lists, bulk), machine addresses
//!   or the user's own addresses, and answer one sender at most once every
//!   `AUTO_REPLY_INTERVAL_SECS`; they carry `Auto-Submitted: auto-replied`.
//!
//! Files and programs are checked by the app against folders and programs the user approved.

use crate::{
    changes::{check_folder_name, ChangeAction, ServerMode},
    filters::{evaluate_by_hand, evaluate_for, Action, Category, Filter, MessageFacts, Outcome},
    import::IMPORT_FOLDER,
    smtp::{Draft, OutgoingAttachment},
    store::Store,
    templates::{self, MacroContext, Original},
    Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Mail older than this never triggers a forward, redirect, auto-reply or program.
pub const MAX_OUTBOUND_AGE_SECS: i64 = 3 * 86_400;
/// Upper bound of mail sent or programs started by one run of the filters.
pub const MAX_OUTBOUND_PER_RUN: usize = 20;
/// One auto-reply per sender in this period.
pub const AUTO_REPLY_INTERVAL_SECS: i64 = 4 * 86_400;

/// Event key for the arrival of a message (incoming or outgoing).
const ARRIVED: &str = "arrived";

pub(crate) fn init_schema(conn: &Connection) -> Result<()> {
    let existed = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'filter_events'")?
        .exists([])?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS filter_events (
            message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            event TEXT NOT NULL,
            PRIMARY KEY (message_id, event)
        );
        CREATE TABLE IF NOT EXISTS auto_replies (
            account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            sender TEXT NOT NULL COLLATE NOCASE,
            sent_ts INTEGER NOT NULL,
            PRIMARY KEY (account_id, sender)
        );
        CREATE TABLE IF NOT EXISTS filter_copies (
            account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            rfc_message_id TEXT NOT NULL,
            PRIMARY KEY (account_id, rfc_message_id)
        );",
    )?;
    for (column, ddl) in [
        (
            "automated",
            "ALTER TABLE messages ADD COLUMN automated INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "answered",
            "ALTER TABLE messages ADD COLUMN answered INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let has = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = ?1")?
            .exists([column])?;
        if !has {
            conn.execute_batch(ddl)?;
        }
    }
    if !existed {
        // Mail that was already here when Sorting Office events appeared is not "new".
        conn.execute(
            "INSERT OR IGNORE INTO filter_events(message_id, event) SELECT id, ?1 FROM messages",
            [ARRIVED],
        )?;
    }
    Ok(())
}

/// What filters see of a stored message, plus what the effects need.
#[derive(Debug, Clone, Default)]
pub struct Msg {
    pub id: i64,
    pub rfc_message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from_name: String,
    pub from_email: String,
    /// `Name <address>` or the bare address.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub date_ts: i64,
    pub body_text: String,
    pub body_html: Option<String>,
    pub has_attachments: bool,
    pub seen: bool,
    pub answered: bool,
    pub automated: bool,
    pub imported: bool,
    pub headers: String,
    pub size: u64,
}

impl Msg {
    fn facts(&self, now: i64) -> MessageFacts {
        MessageFacts {
            from_name: self.from_name.clone(),
            from_email: self.from_email.clone(),
            recipients: self.to.iter().chain(&self.cc).cloned().collect(),
            subject: self.subject.clone(),
            body: self.body_text.clone(),
            has_attachments: self.has_attachments,
            headers: self.headers.clone(),
            size: self.size,
            age_secs: now - self.date_ts,
        }
    }
}

pub(crate) fn mailbox(name: &str, email: &str) -> String {
    if name.trim().is_empty() {
        email.to_string()
    } else {
        format!("{} <{email}>", name.trim())
    }
}

/// Address part of `Name <address>`.
fn address(s: &str) -> String {
    s.rsplit_once('<')
        .and_then(|(_, r)| r.split_once('>'))
        .map(|(a, _)| a)
        .unwrap_or(s)
        .trim()
        .to_string()
}

pub fn load_message(store: &Store, account_id: i64, id: i64) -> Result<Option<Msg>> {
    let conn = &store.conn;
    let row = conn
        .query_row(
            "SELECT m.rfc_message_id, m.references_json, m.subject, m.from_name, m.from_email,
                m.date_ts, m.body_text, m.body_html, m.has_attachments, m.seen, m.answered,
                m.automated, f.name, m.in_reply_to, m.headers,
                length(CAST(m.body_text AS BLOB)) + length(CAST(COALESCE(m.body_html, '') AS BLOB))
                + COALESCE((SELECT SUM(size) FROM message_attachments a WHERE a.message_id = m.id), 0)
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.account_id = ?1 AND m.id = ?2",
            params![account_id, id],
            |r| {
                Ok(Msg {
                    id,
                    rfc_message_id: r.get(0)?,
                    references: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
                    subject: r.get(2)?,
                    from_name: r.get(3)?,
                    from_email: r.get(4)?,
                    date_ts: r.get(5)?,
                    body_text: r.get(6)?,
                    body_html: r.get(7)?,
                    has_attachments: r.get(8)?,
                    seen: r.get(9)?,
                    answered: r.get(10)?,
                    automated: r.get(11)?,
                    imported: r.get::<_, String>(12)? == IMPORT_FOLDER,
                    in_reply_to: r.get(13)?,
                    headers: r.get(14)?,
                    size: r.get::<_, i64>(15)?.max(0) as u64,
                    ..Msg::default()
                })
            },
        )
        .optional()?;
    let Some(mut msg) = row else { return Ok(None) };
    let mut stmt = conn.prepare(
        "SELECT kind, name, email FROM message_recipients WHERE message_id = ?1 ORDER BY rowid",
    )?;
    let rows = stmt.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (kind, name, email) = row?;
        match kind.as_str() {
            "to" => msg.to.push(mailbox(&name, &email)),
            "cc" => msg.cc.push(mailbox(&name, &email)),
            _ => {}
        }
    }
    Ok(Some(msg))
}

fn own_addresses(store: &Store, account_id: i64, own: &[String]) -> Result<HashSet<String>> {
    let mut set: HashSet<String> = own.iter().map(|e| address(e).to_lowercase()).collect();
    if let Some(email) = store
        .conn
        .query_row(
            "SELECT email FROM accounts WHERE id = ?1",
            [account_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        set.insert(email.to_lowercase());
    }
    set.remove("");
    Ok(set)
}

/// Applies labels, moves, flags, colour and parking here, and queues for the server what it can
/// keep, so the next sync does not undo it. Returns how many rows changed.
fn apply_local(
    store: &mut Store,
    account_id: i64,
    id: i64,
    out: &Outcome,
    mode: ServerMode,
) -> Result<usize> {
    let mut changed = 0;
    // Copies first: a moved message is no longer where the copy is taken from.
    for to in &out.copy_to {
        if check_folder_name(to).is_ok() || to == "INBOX" {
            changed += usize::from(store.copy_message(account_id, id, mode, to)?);
        }
    }
    if let Some(to) = &out.move_to {
        // A folder name that cannot be used does not stop the rest of the filters.
        if check_folder_name(to).is_ok() || matches!(to.as_str(), "INBOX" | "SPAM") {
            changed += usize::from(store.move_message(account_id, id, mode, "INBOX", to)?);
        }
    }
    changed += usize::from(store.change_labels(
        account_id,
        id,
        mode,
        &out.add_labels,
        &out.remove_labels,
    )?);
    let mut flags: Vec<ChangeAction> = Vec::new();
    for (wanted, sql, action) in [
        (
            out.mark_read,
            "UPDATE messages SET seen = 1 WHERE id = ?1 AND seen = 0",
            Some(ChangeAction::Seen),
        ),
        (
            out.mark_unread,
            "UPDATE messages SET seen = 0 WHERE id = ?1 AND seen = 1",
            (mode != ServerMode::Gmail { keep_read: true }).then_some(ChangeAction::Unseen),
        ),
        (
            out.star,
            "UPDATE messages SET starred = 1 WHERE id = ?1 AND starred = 0",
            Some(ChangeAction::Flag),
        ),
        (
            out.park,
            "UPDATE messages SET parked = 1 WHERE id = ?1 AND parked = 0",
            None,
        ),
    ] {
        if wanted && store.conn.execute(sql, [id])? > 0 {
            changed += 1;
            flags.extend(action);
        }
    }
    if let Some(color) = &out.color {
        changed += store.conn.execute(
            "UPDATE messages SET color = ?2 WHERE id = ?1 AND color IS NOT ?2",
            params![id, color],
        )?;
    }
    if out.delete {
        changed += store.conn.execute(
            "UPDATE messages SET trashed = 1 WHERE id = ?1 AND trashed = 0",
            [id],
        )?;
    }
    if mode != ServerMode::Local {
        for action in flags {
            store.queue_server_change(account_id, id, action)?;
        }
    }
    Ok(changed)
}

/// "Capture address": the sender, or the recipients of outgoing mail, join the address book.
/// Existing contacts are left as they are.
fn capture(conn: &Connection, account_id: i64, msg: &Msg, category: Category) -> Result<usize> {
    let book = crate::books::main_book(conn, account_id)?;
    let people: Vec<(String, String)> = if category == Category::Outgoing {
        msg.to
            .iter()
            .chain(&msg.cc)
            .map(|m| {
                let email = address(m);
                let name = m
                    .split_once('<')
                    .map(|(n, _)| n.trim().to_string())
                    .unwrap_or_default();
                (name, email)
            })
            .collect()
    } else {
        vec![(msg.from_name.clone(), msg.from_email.clone())]
    };
    let mut added = 0;
    for (name, email) in people {
        let valid = email
            .split_once('@')
            .is_some_and(|(l, d)| !l.is_empty() && d.contains('.'));
        // One address belongs to one contact: an extra address of someone else is not added again.
        // The same goes for someone kept in a shared book.
        let known = conn
            .prepare(
                "SELECT 1 FROM contacts c JOIN address_books b ON b.id = c.book_id
                 WHERE (b.account_id = ?1 OR b.account_id IS NULL)
                   AND (c.email = ?2 OR EXISTS (SELECT 1 FROM json_each(c.details_json, '$.emails') e
                                                WHERE lower(e.value) = lower(?2)))",
            )?
            .exists(params![account_id, email])?;
        if valid && !known && !email.contains(char::is_whitespace) {
            added += conn.execute(
                "INSERT OR IGNORE INTO contacts(book_id, email, name) VALUES (?1, ?2, ?3)",
                params![book, email, name],
            )?;
        }
    }
    Ok(added)
}

fn machine_address(email: &str) -> bool {
    let local = email
        .split('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .replace(['-', '_', '.'], "");
    [
        "noreply",
        "donotreply",
        "mailerdaemon",
        "postmaster",
        "bounce",
        "notification",
    ]
    .iter()
    .any(|m| local.starts_with(m))
}

/// An effect that the app still has to carry out (mail, files, program).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingEffect {
    pub message_id: i64,
    pub filter_id: String,
    pub action: Action,
}

/// What one Sorting Office event did.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EventRun {
    pub processed: u32,
    /// Messages whose labels, flags or colour changed.
    pub changed: u32,
    /// Addresses added to the address book.
    pub captured: u32,
    pub effects: Vec<PendingEffect>,
    /// Effects left out by the safeguards (old or imported mail, automated mail, limits).
    pub skipped: u32,
}

/// Runs the filters of an event over messages and records that they were processed.
///
/// - `Incoming`/`Outgoing` (arrival): `ids`, or when empty every message not processed yet; each
///   message goes to the incoming or outgoing filters depending on whether its sender is one of
///   `own` (or the account itself).
/// - `Read`/`Replied`: the given messages (a reply also marks the message answered).
///
/// `now` is the current Unix time (passed in, so tests are deterministic).
pub fn apply_event(
    store: &mut Store,
    account_id: i64,
    filters: &[Filter],
    event: Category,
    ids: &[i64],
    own: &[String],
    now: i64,
) -> Result<EventRun> {
    apply_event_on(
        store,
        account_id,
        filters,
        event,
        ids,
        own,
        now,
        ServerMode::Local,
    )
}

/// [`apply_event`] for an account with a server: label, folder and flag changes are also queued
/// for it (see [`Store::change_labels`]).
#[allow(clippy::too_many_arguments)]
pub fn apply_event_on(
    store: &mut Store,
    account_id: i64,
    filters: &[Filter],
    event: Category,
    ids: &[i64],
    own: &[String],
    now: i64,
    mode: ServerMode,
) -> Result<EventRun> {
    let own = own_addresses(store, account_id, own)?;
    let arrival = matches!(event, Category::Incoming | Category::Outgoing);
    let targets: Vec<i64> = if arrival && ids.is_empty() {
        let mut stmt = store.conn.prepare(
            "SELECT id FROM messages m WHERE account_id = ?1 AND NOT EXISTS
                (SELECT 1 FROM filter_events e WHERE e.message_id = m.id AND e.event = ?2)
             ORDER BY id",
        )?;
        let v = stmt
            .query_map(params![account_id, ARRIVED], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        v
    } else {
        ids.to_vec()
    };
    let key = if arrival { ARRIVED } else { event.as_str() };
    let mut run = EventRun::default();
    let mut outbound = 0usize;
    for id in targets {
        let Some(msg) = load_message(store, account_id, id)? else {
            continue;
        };
        let fresh = store.conn.execute(
            "INSERT OR IGNORE INTO filter_events(message_id, event) VALUES (?1, ?2)",
            params![id, key],
        )?;
        if fresh == 0 {
            continue;
        }
        if event == Category::Replied {
            store
                .conn
                .execute("UPDATE messages SET answered = 1 WHERE id = ?1", [id])?;
        }
        run.processed += 1;
        // Spam must never be answered, forwarded or filed; Trash and drafts are not new mail.
        if arrival
            && ["SPAM", "TRASH", "DRAFT"]
                .iter()
                .map(|l| store.message_has_label(account_id, id, l))
                .collect::<Result<Vec<_>>>()?
                .contains(&true)
        {
            continue;
        }
        // A copy the filters made themselves: handled already as the original.
        if arrival && store.is_filter_copy(account_id, &msg.rfc_message_id)? {
            continue;
        }
        let from_self = own.contains(&msg.from_email.to_lowercase());
        let category = if arrival {
            if from_self {
                Category::Outgoing
            } else {
                Category::Incoming
            }
        } else {
            event
        };
        let out = evaluate_for(filters, category, &msg.facts(now));
        if out.matched.is_empty() {
            continue;
        }
        if apply_local(store, account_id, id, &out, mode)? > 0 {
            run.changed += 1;
        }
        for (filter_id, action) in out.effects {
            if action == Action::CaptureAddress {
                run.captured += capture(&store.conn, account_id, &msg, category)? as u32;
                continue;
            }
            if action.is_outbound() {
                // Mail already read when it arrived (e.g. the first download of a mailbox) is not new.
                let stale = arrival
                    && (msg.imported
                        || msg.date_ts < now - MAX_OUTBOUND_AGE_SECS
                        || (category == Category::Incoming && msg.seen));
                if stale || outbound >= MAX_OUTBOUND_PER_RUN {
                    run.skipped += 1;
                    continue;
                }
            }
            if matches!(action, Action::AutoReply { .. }) {
                let recent: Option<i64> = store
                    .conn
                    .query_row(
                        "SELECT sent_ts FROM auto_replies WHERE account_id = ?1 AND sender = ?2",
                        params![account_id, msg.from_email],
                        |r| r.get(0),
                    )
                    .optional()?;
                let refused = category == Category::Outgoing
                    || from_self
                    || msg.automated
                    || msg.from_email.is_empty()
                    || machine_address(&msg.from_email)
                    || recent.is_some_and(|t| t > now - AUTO_REPLY_INTERVAL_SECS);
                if refused {
                    run.skipped += 1;
                    continue;
                }
                store.conn.execute(
                    "INSERT INTO auto_replies(account_id, sender, sent_ts) VALUES (?1, ?2, ?3)
                     ON CONFLICT(account_id, sender) DO UPDATE SET sent_ts = excluded.sent_ts",
                    params![account_id, msg.from_email, now],
                )?;
            }
            if action.is_outbound() {
                outbound += 1;
            }
            run.effects.push(PendingEffect {
                message_id: id,
                filter_id,
                action,
            });
        }
        // Deleting comes after everything else that needs the message.
        run.effects
            .sort_by_key(|e| e.action == Action::DeleteFromServer);
    }
    Ok(run)
}

/// "Apply filters" over the whole mailbox: local actions only (see `Store::run_filters`).
pub(crate) fn run_manual(
    store: &mut Store,
    account_id: i64,
    filters: &[Filter],
    mode: ServerMode,
    now: i64,
) -> Result<crate::store::FilterReport> {
    let own = own_addresses(store, account_id, &[])?;
    let ids: Vec<i64> = {
        let mut stmt = store
            .conn
            .prepare("SELECT id FROM messages WHERE account_id = ?1 ORDER BY id")?;
        let v = stmt
            .query_map([account_id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut report = crate::store::FilterReport::default();
    for id in ids {
        let Some(msg) = load_message(store, account_id, id)? else {
            continue;
        };
        report.processed += 1;
        let arrival = if own.contains(&msg.from_email.to_lowercase()) {
            Category::Outgoing
        } else {
            Category::Incoming
        };
        let mut categories = vec![arrival];
        if msg.seen {
            categories.push(Category::Read);
        }
        if msg.answered {
            categories.push(Category::Replied);
        }
        let mut changed = 0;
        for category in categories {
            let out = evaluate_by_hand(filters, category, &msg.facts(now));
            if out.matched.is_empty() {
                continue;
            }
            changed += apply_local(store, account_id, id, &out, mode)?;
            for (_, action) in out.effects {
                if action == Action::CaptureAddress {
                    changed += capture(&store.conn, account_id, &msg, category)?;
                } else if action == Action::DeleteFromServer {
                    if !report.to_delete.contains(&id) {
                        report.to_delete.push(id);
                    }
                } else {
                    report.skipped_effects += 1;
                }
            }
        }
        if changed > 0 {
            report.changed += 1;
        }
    }
    Ok(report)
}

/// Date and time of a Unix timestamp at a UTC offset in minutes (`YYYY-MM-DD`, `HH:MM`).
pub fn format_date(ts: i64, offset_minutes: i32) -> (String, String) {
    let t = ts + i64::from(offset_minutes) * 60;
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60),
    )
}

/// The same in English, as `%ODateEn` and `%OTimeLongEn` write it.
fn format_date_en(ts: i64, offset_minutes: i32) -> (String, String) {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    let t = ts + i64::from(offset_minutes) * 60;
    let (day, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let date = format_date(ts, offset_minutes).0;
    let mut parts = date.rsplitn(3, '-').map(|p| p.parse::<i64>().unwrap_or(1));
    let (d, m, y) = (
        parts.next().unwrap_or(1),
        parts.next().unwrap_or(1),
        parts.next().unwrap_or(1970),
    );
    let hour = secs / 3600;
    (
        format!(
            "{}, {} {d}, {y}",
            DAYS[day.rem_euclid(7) as usize],
            MONTHS[(m - 1).rem_euclid(12) as usize]
        ),
        format!(
            "{}:{:02}:{:02} {}",
            (hour + 11) % 12 + 1,
            secs / 60 % 60,
            secs % 60,
            if hour < 12 { "AM" } else { "PM" }
        ),
    )
}

/// Values for %Macros in auto-replies and forwards.
pub struct Sender<'a> {
    pub name: &'a str,
    pub email: &'a str,
    pub offset_minutes: i32,
    pub now: i64,
}

fn macro_context(msg: &Msg, from: &Sender, to: &str, subject: &str) -> MacroContext {
    let (odate, otime) = format_date(msg.date_ts, from.offset_minutes);
    let (date, time) = format_date(from.now, from.offset_minutes);
    let (odate_en, otime_en) = format_date_en(msg.date_ts, from.offset_minutes);
    let (date_en, time_en) = format_date_en(from.now, from.offset_minutes);
    MacroContext {
        original: Some(Original {
            date_en: odate_en,
            time_en: otime_en,
            from_name: if msg.from_name.is_empty() {
                msg.from_email.clone()
            } else {
                msg.from_name.clone()
            },
            from_addr: msg.from_email.clone(),
            subject: msg.subject.clone(),
            date: odate,
            time: otime,
            message_id: msg.rfc_message_id.clone(),
            body: msg.body_text.clone(),
            to: msg.to.join(", "),
            cc: msg.cc.join(", "),
        }),
        from_name: from.name.to_string(),
        from_addr: from.email.to_string(),
        to_name: to
            .split_once('<')
            .map(|(n, _)| n.trim())
            .unwrap_or(to)
            .to_string(),
        to_addr: address(to),
        subject: subject.to_string(),
        date,
        time,
        date_en,
        time_en,
        random: from.now as u32,
        // An automatic reply inserts neither files nor Quick Templates.
        files: Default::default(),
        quick_templates: Default::default(),
    }
}

fn with_prefix(prefix: &str, subject: &str) -> String {
    let lower = subject.trim_start().to_lowercase();
    if lower.starts_with(&format!("{}:", prefix.to_lowercase())) {
        subject.to_string()
    } else {
        format!("{prefix}: {subject}")
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn text_html(text: &str) -> String {
    format!("<div>{}</div>", escape_html(text).replace('\n', "<br>"))
}

fn recipients(list: &str) -> Vec<String> {
    list.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn attachments(store: &Store, id: i64) -> Result<Vec<OutgoingAttachment>> {
    let mut stmt = store.conn.prepare(
        "SELECT filename, content_type, content FROM message_attachments
         WHERE message_id = ?1 AND content IS NOT NULL ORDER BY id",
    )?;
    let rows = stmt.query_map([id], |r| {
        Ok(OutgoingAttachment {
            filename: r.get(0)?,
            content_type: r.get(1)?,
            content_base64: STANDARD.encode(r.get::<_, Vec<u8>>(2)?),
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// The message sent on to someone else unchanged, with replies going to its author.
pub fn redirect_draft(
    store: &Store,
    account_id: i64,
    id: i64,
    to: &str,
    from: &Sender,
) -> Result<Draft> {
    let encrypted = match (
        original_source(store, account_id, id)?,
        load_message(store, account_id, id)?,
    ) {
        (Some(raw), Some(msg)) => crate::crypto::is_encrypted(&raw, &msg.body_text),
        _ => false,
    };
    if encrypted {
        return Err(crate::Error::Invalid(
            "zaszyfrowanej wiadomości nie można przekierować: nowy odbiorca nie mógłby jej odczytać".into(),
        ));
    }
    if recipients(to).is_empty() {
        return Err(crate::Error::Invalid("podaj odbiorcę".into()));
    }
    let effect = PendingEffect {
        message_id: id,
        filter_id: String::new(),
        action: Action::Redirect { to: to.to_string() },
    };
    effect_draft(store, account_id, &effect, from, "")
}

/// Default text of a forward when neither the filter nor the forward template gives one.
pub const DEFAULT_FORWARD: &str = "%Cursor\n\n---------- Wiadomość przekazana ----------\nOd: %OFromName <%OFromAddr>\nData: %ODate %OTime\nTemat: %OSubj\nDo: %OTo\n\n%Text";

/// The message an effect sends: a forward, a redirect or an auto-reply.
/// `forward_template` is the user's forward template, used when the filter has no note.
pub fn effect_draft(
    store: &Store,
    account_id: i64,
    effect: &PendingEffect,
    from: &Sender,
    forward_template: &str,
) -> Result<Draft> {
    let msg = load_message(store, account_id, effect.message_id)?
        .ok_or_else(|| crate::Error::Invalid("wiadomość nie istnieje".into()))?;
    let mut draft = Draft {
        from_name: from.name.to_string(),
        from_email: from.email.to_string(),
        ..Draft::default()
    };
    match &effect.action {
        Action::Forward { to, note } => {
            draft.to = recipients(to);
            draft.subject = with_prefix("Fwd", &msg.subject);
            let template = [note.as_str(), forward_template]
                .into_iter()
                .find(|t| !t.trim().is_empty())
                .unwrap_or(DEFAULT_FORWARD);
            let ctx = macro_context(&msg, from, to, &draft.subject);
            let mut text = templates::expand(template, &ctx).text;
            text = text.replace(templates::SIGNATURE_MARKER, "");
            if !template.to_ascii_lowercase().contains("%text")
                && !template.to_ascii_lowercase().contains("%quotes")
            {
                text = format!("{}\n\n{}", text.trim_end(), msg.body_text);
            }
            draft.body_html = text_html(&text);
            draft.body_text = text;
            draft.attachments = attachments(store, msg.id)?;
        }
        Action::Redirect { to } => {
            draft.to = recipients(to);
            draft.subject = msg.subject.clone();
            draft.body_text = msg.body_text.clone();
            draft.body_html = msg
                .body_html
                .clone()
                .unwrap_or_else(|| text_html(&msg.body_text));
            draft.reply_to = Some(mailbox(&msg.from_name, &msg.from_email));
            draft.attachments = attachments(store, msg.id)?;
        }
        Action::AutoReply { subject, text } => {
            let to = mailbox(&msg.from_name, &msg.from_email);
            let ctx = macro_context(&msg, from, &to, &msg.subject);
            draft.subject = if subject.trim().is_empty() {
                with_prefix("Re", &msg.subject)
            } else {
                templates::expand(subject, &ctx).text
            };
            let body = templates::expand(text, &ctx)
                .text
                .replace(templates::SIGNATURE_MARKER, "");
            draft.body_html = text_html(&body);
            draft.body_text = body;
            draft.to = vec![to];
            draft.in_reply_to = Some(msg.rfc_message_id.clone()).filter(|s| !s.is_empty());
            draft.references = msg.references.clone();
            draft.auto_submitted = Some("auto-replied".into());
        }
        _ => return Err(crate::Error::Invalid("ta akcja nie wysyła poczty".into())),
    }
    if draft.to.is_empty() {
        return Err(crate::Error::Invalid("filtr nie podaje odbiorcy".into()));
    }
    Ok(draft)
}

/// The original bytes, kept only for signed or encrypted mail: rebuilding it would break the
/// signature.
fn stored_raw(store: &Store, id: i64) -> Result<Option<Vec<u8>>> {
    Ok(store
        .conn
        .query_row(
            "SELECT raw FROM message_security WHERE message_id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// The original bytes of a message, when they are stored here.
pub fn original_source(store: &Store, account_id: i64, id: i64) -> Result<Option<Vec<u8>>> {
    match load_message(store, account_id, id)? {
        Some(_) => stored_raw(store, id),
        None => Err(crate::Error::Invalid("wiadomość nie istnieje".into())),
    }
}

/// The stored message as an RFC 5322 `.eml` file (headers, text and HTML, stored attachments).
pub fn message_eml(store: &Store, account_id: i64, id: i64) -> Result<Vec<u8>> {
    use lettre::message::{
        header::ContentType, Attachment, Mailbox, Message, MultiPart, SinglePart,
    };
    let msg = load_message(store, account_id, id)?
        .ok_or_else(|| crate::Error::Invalid("wiadomość nie istnieje".into()))?;
    if let Some(raw) = stored_raw(store, id)? {
        return Ok(raw);
    }
    let invalid = |e: &dyn std::fmt::Display| crate::Error::Invalid(e.to_string());
    let parse = |m: &str| -> Option<Mailbox> {
        let email = address(m).parse().ok()?;
        let name = m
            .split_once('<')
            .map(|(n, _)| n.trim().trim_matches('"').to_string())
            .filter(|n| !n.is_empty());
        Some(Mailbox::new(name, email))
    };
    let from = parse(&mailbox(&msg.from_name, &msg.from_email))
        .unwrap_or_else(|| Mailbox::new(None, "unknown@localhost".parse().expect("valid")));
    let mut to: Vec<lettre::Address> = Vec::new();
    let mut b = Message::builder()
        .from(from.clone())
        .subject(msg.subject.clone())
        .date(std::time::UNIX_EPOCH + std::time::Duration::from_secs(msg.date_ts.max(0) as u64));
    for m in msg.to.iter().filter_map(|m| parse(m)) {
        to.push(m.email.clone());
        b = b.to(m);
    }
    for m in msg.cc.iter().filter_map(|m| parse(m)) {
        to.push(m.email.clone());
        b = b.cc(m);
    }
    if to.is_empty() {
        to.push(from.email.clone());
    }
    let envelope =
        lettre::address::Envelope::new(Some(from.email.clone()), to).map_err(|e| invalid(&e))?;
    b = b.envelope(envelope);
    b = b.message_id(Some(msg.rfc_message_id.clone()).filter(|s| !s.is_empty()));
    if !msg.in_reply_to.is_empty() {
        b = b.in_reply_to(msg.in_reply_to.clone());
    }
    if !msg.references.is_empty() {
        b = b.references(msg.references.join(" "));
    }
    let alternative = msg.body_html.as_ref().map(|html| {
        MultiPart::alternative()
            .singlepart(SinglePart::plain(msg.body_text.clone()))
            .singlepart(SinglePart::html(html.clone()))
    });
    let plain = || SinglePart::plain(msg.body_text.clone());
    let files = attachments(store, id)?;
    let message = if files.is_empty() {
        match alternative {
            Some(alt) => b.multipart(alt),
            None => b.singlepart(plain()),
        }
    } else {
        let mut mixed = match alternative {
            Some(alt) => MultiPart::mixed().multipart(alt),
            None => MultiPart::mixed().singlepart(plain()),
        };
        for f in files {
            let ct = ContentType::parse(&f.content_type)
                .unwrap_or(ContentType::parse("application/octet-stream").expect("valid"));
            let bytes = STANDARD
                .decode(&f.content_base64)
                .map_err(|e| invalid(&e))?;
            mixed = mixed.singlepart(Attachment::new(f.filename).body(bytes, ct));
        }
        b.multipart(mixed)
    }
    .map_err(|e| invalid(&e))?;
    Ok(message.formatted())
}

/// File name for an exported message: `YYYY-MM-DD Subject.eml`.
pub fn eml_file_name(store: &Store, account_id: i64, id: i64) -> Result<String> {
    let msg = load_message(store, account_id, id)?
        .ok_or_else(|| crate::Error::Invalid("wiadomość nie istnieje".into()))?;
    let (date, _) = format_date(msg.date_ts, 0);
    let subject: String = msg.subject.chars().take(80).collect();
    let subject = if subject.trim().is_empty() {
        format!("wiadomosc-{id}")
    } else {
        subject
    };
    Ok(crate::attachments::safe_filename(&format!(
        "{date} {}.eml",
        subject.trim()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::{Condition, Field, MatchMode, Op};
    use crate::parse::parse_message;
    use crate::store::GmailMeta;

    const NOW: i64 = 1_800_000_000;

    fn add(store: &mut Store, account: i64, folder_name: &str, raw: &str, n: u64) -> i64 {
        let folder = store.ensure_folder(account, folder_name).unwrap();
        let parsed = parse_message(raw.as_bytes()).unwrap();
        let meta = GmailMeta {
            uid: n as u32,
            gm_msgid: n,
            gm_thrid: n,
            labels: vec![folder_name.to_string()],
            ..GmailMeta::default()
        };
        match store
            .upsert_message(account, folder, &meta, &parsed)
            .unwrap()
        {
            crate::store::Upserted::Inserted(id) | crate::store::Upserted::Updated(id) => id,
        }
    }

    fn raw(from: &str, subject: &str, extra: &str) -> String {
        // 2027-01-15 08:00:00 UTC, i.e. shortly before NOW.
        format!("{extra}From: {from}\r\nTo: Jan <jan@firma.pl>\r\nSubject: {subject}\r\nMessage-ID: <{subject}@x>\r\nDate: Fri, 15 Jan 2027 08:00:00 +0000\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nTreść {subject}\r\n")
    }

    fn filter(category: Category, actions: Vec<Action>) -> Filter {
        Filter {
            manual: false,
            id: format!("{category:?}"),
            name: String::new(),
            enabled: true,
            mode: MatchMode::All,
            category,
            conditions: vec![Condition::Text {
                field: Field::Subject,
                op: Op::Contains,
                value: "".into(),
                negate: false,
                header: String::new(),
            }],
            actions,
            stop: false,
        }
    }

    fn setup() -> (Store, i64) {
        let store = Store::open_in_memory().unwrap();
        let account = store.ensure_account("jan@firma.pl", "").unwrap();
        (store, account)
    }

    #[test]
    fn existing_mail_is_not_new_after_the_upgrade() {
        let dir = std::env::temp_dir().join(format!("batmail-sorting-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        {
            let mut store = Store::open(&path).unwrap();
            let acc = store.ensure_account("jan@firma.pl", "").unwrap();
            add(
                &mut store,
                acc,
                "INBOX",
                &raw("a@klient.pl", "stara", ""),
                1,
            );
            store
                .conn
                .execute_batch("DROP TABLE filter_events")
                .unwrap();
        }
        let mut store = Store::open(&path).unwrap();
        let acc = store.list_accounts().unwrap()[0].id;
        let fwd = filter(Category::Incoming, vec![Action::Star]);
        let run = apply_event(&mut store, acc, &[fwd], Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!(run.processed, 0);
        drop(store);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn arrival_goes_to_incoming_or_outgoing_filters_once() {
        let (mut store, acc) = setup();
        let inc = add(
            &mut store,
            acc,
            "INBOX",
            &raw("Anna <anna@klient.pl>", "oferta", ""),
            1,
        );
        let out = add(
            &mut store,
            acc,
            "INBOX",
            &raw("Jan <jan@firma.pl>", "wyslana", ""),
            2,
        );
        let filters = [
            filter(
                Category::Incoming,
                vec![
                    Action::AddLabel {
                        label: "Przych".into(),
                    },
                    Action::CaptureAddress,
                ],
            ),
            filter(
                Category::Outgoing,
                vec![
                    Action::AddLabel {
                        label: "Wych".into(),
                    },
                    Action::CaptureAddress,
                ],
            ),
        ];
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!((run.processed, run.changed, run.captured), (2, 2, 2));
        assert_eq!(
            store.list_messages(acc, "Przych", None, 10).unwrap()[0].id,
            inc
        );
        assert_eq!(
            store.list_messages(acc, "Wych", None, 10).unwrap()[0].id,
            out
        );
        let emails: Vec<String> = store
            .list_contacts(store.main_book(acc).unwrap())
            .unwrap()
            .into_iter()
            .map(|c| c.email)
            .collect();
        assert!(
            emails.contains(&"anna@klient.pl".to_string())
                && emails.contains(&"jan@firma.pl".to_string())
        );
        let again =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!(again.processed, 0, "a message arrives only once");
    }

    #[test]
    fn capture_does_not_duplicate_an_extra_address_of_a_contact() {
        let (mut store, acc) = setup();
        let details = crate::addressbook::ContactDetails {
            emails: vec!["Anna@Klient.pl".into()],
            ..Default::default()
        };
        store
            .save_contact_full(
                store.main_book(acc).unwrap(),
                None,
                &crate::store::ContactInput {
                    name: "Anna".into(),
                    email: "anna@dom.pl".into(),
                    note: String::new(),
                    details,
                    photo: String::new(),
                    groups: vec![],
                },
            )
            .unwrap();
        add(
            &mut store,
            acc,
            "INBOX",
            &raw("Anna <anna@klient.pl>", "oferta", ""),
            1,
        );
        let filters = [filter(Category::Incoming, vec![Action::CaptureAddress])];
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!(run.captured, 0);
        assert_eq!(
            store
                .list_contacts(store.main_book(acc).unwrap())
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn read_and_replied_events_run_once_per_message() {
        let (mut store, acc) = setup();
        let id = add(&mut store, acc, "INBOX", &raw("anna@klient.pl", "x", ""), 1);
        let filters = [
            filter(
                Category::Read,
                vec![Action::SetColor {
                    color: "blue".into(),
                }],
            ),
            filter(Category::Replied, vec![Action::Park]),
        ];
        let r = apply_event(&mut store, acc, &filters, Category::Read, &[id], &[], NOW).unwrap();
        assert_eq!((r.processed, r.changed), (1, 1));
        assert_eq!(
            apply_event(&mut store, acc, &filters, Category::Read, &[id], &[], NOW)
                .unwrap()
                .processed,
            0
        );
        apply_event(
            &mut store,
            acc,
            &filters,
            Category::Replied,
            &[id],
            &[],
            NOW,
        )
        .unwrap();
        let row = &store.list_messages(acc, "INBOX", None, 10).unwrap()[0];
        assert!(row.parked && row.color.as_deref() == Some("blue"));
        assert!(load_message(&store, acc, id).unwrap().unwrap().answered);
    }

    #[test]
    fn outbound_effects_skip_old_imported_and_automated_mail() {
        let (mut store, acc) = setup();
        let reply = Action::AutoReply {
            subject: String::new(),
            text: "Jestem na urlopie, %OFromName.".into(),
        };
        let fwd = Action::Forward {
            to: "szef@firma.pl".into(),
            note: String::new(),
        };
        let filters = [filter(Category::Incoming, vec![reply.clone(), fwd.clone()])];
        let fresh = add(
            &mut store,
            acc,
            "INBOX",
            &raw("Anna <anna@klient.pl>", "nowa", ""),
            1,
        );
        add(
            &mut store,
            acc,
            IMPORT_FOLDER,
            &raw("b@klient.pl", "imp", ""),
            2,
        );
        add(
            &mut store,
            acc,
            "INBOX",
            &raw("c@klient.pl", "lista", "List-Id: <l.x>\r\n"),
            3,
        );
        add(
            &mut store,
            acc,
            "INBOX",
            &raw("no-reply@sklep.pl", "robot", ""),
            4,
        );
        let old = raw("d@klient.pl", "stara", "").replace("15 Jan 2027", "15 Jan 2020");
        add(&mut store, acc, "INBOX", &old, 5);
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        // fresh: reply + forward; list mail: forward only; robot: forward only; imported/old: none.
        let kinds: Vec<(i64, bool)> = run
            .effects
            .iter()
            .map(|e| (e.message_id, matches!(e.action, Action::AutoReply { .. })))
            .collect();
        assert_eq!(kinds.iter().filter(|k| k.1).count(), 1);
        assert!(kinds.contains(&(fresh, true)));
        assert_eq!(run.effects.len(), 4);
        assert_eq!(run.skipped, 2 + 2 + 2);

        // The sender is not answered again for a few days.
        let again = add(
            &mut store,
            acc,
            "INBOX",
            &raw("anna@klient.pl", "druga", ""),
            6,
        );
        let run = apply_event(
            &mut store,
            acc,
            &filters,
            Category::Incoming,
            &[again],
            &[],
            NOW + 60,
        )
        .unwrap();
        assert_eq!(run.effects.len(), 1, "forward only");

        let effect = PendingEffect {
            message_id: fresh,
            filter_id: "f".into(),
            action: reply,
        };
        let sender = Sender {
            name: "Jan",
            email: "jan@firma.pl",
            offset_minutes: 60,
            now: NOW,
        };
        let d = effect_draft(&store, acc, &effect, &sender, "").unwrap();
        assert_eq!(d.to, vec!["Anna <anna@klient.pl>"]);
        assert_eq!(d.subject, "Re: nowa");
        assert_eq!(d.body_text, "Jestem na urlopie, Anna.");
        assert_eq!(d.in_reply_to.as_deref(), Some("<nowa@x>"));
        assert_eq!(d.auto_submitted.as_deref(), Some("auto-replied"));
        let delivery = crate::smtp::prepare(d).unwrap();
        let mime = String::from_utf8(STANDARD.decode(delivery.mime_base64).unwrap()).unwrap();
        assert!(mime.contains("Auto-Submitted: auto-replied"), "{mime}");

        let effect = PendingEffect {
            message_id: fresh,
            filter_id: "f".into(),
            action: fwd,
        };
        let d = effect_draft(&store, acc, &effect, &sender, "").unwrap();
        assert_eq!(
            (d.subject.as_str(), d.to[0].as_str()),
            ("Fwd: nowa", "szef@firma.pl")
        );
        assert!(
            d.body_text.contains("Od: Anna <anna@klient.pl>") && d.body_text.contains("Treść nowa")
        );
        assert!(
            d.body_text.contains("Data: 2027-01-15 09:00"),
            "{}",
            d.body_text
        );
    }

    #[test]
    fn number_of_outbound_effects_per_run_is_limited() {
        let (mut store, acc) = setup();
        for n in 0..(MAX_OUTBOUND_PER_RUN as u64 + 5) {
            add(
                &mut store,
                acc,
                "INBOX",
                &raw("a@klient.pl", &format!("m{n}"), ""),
                n + 1,
            );
        }
        let filters = [filter(
            Category::Incoming,
            vec![Action::Redirect {
                to: "b@firma.pl".into(),
            }],
        )];
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!(run.effects.len(), MAX_OUTBOUND_PER_RUN);
        assert_eq!(run.skipped, 5);
        let effect = &run.effects[0];
        let d = effect_draft(
            &store,
            acc,
            effect,
            &Sender {
                name: "",
                email: "jan@firma.pl",
                offset_minutes: 0,
                now: NOW,
            },
            "",
        )
        .unwrap();
        assert_eq!(d.reply_to.as_deref(), Some("a@klient.pl"));
        assert_eq!(d.subject, "m0");
    }

    #[test]
    fn manual_run_changes_only_local_state() {
        let (mut store, acc) = setup();
        add(&mut store, acc, "INBOX", &raw("a@klient.pl", "x", ""), 1);
        let filters = [filter(
            Category::Incoming,
            vec![
                Action::Star,
                Action::Forward {
                    to: "b@c.pl".into(),
                    note: String::new(),
                },
            ],
        )];
        let r = store.run_filters(acc, &filters).unwrap();
        assert_eq!((r.processed, r.changed, r.skipped_effects), (1, 1, 1));
    }

    #[test]
    fn exports_eml_that_parses_back() {
        let (mut store, acc) = setup();
        let raw = "From: Anna <anna@klient.pl>\r\nTo: jan@firma.pl\r\nSubject: =?UTF-8?B?WmHFvMOzxYLEhw==?=\r\nMessage-ID: <e@x>\r\nDate: Fri, 15 Jan 2027 08:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nCześć\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAQID\r\n--b--\r\n";
        let id = add(&mut store, acc, "INBOX", raw, 1);
        let eml = message_eml(&store, acc, id).unwrap();
        let back = parse_message(&eml).unwrap();
        assert_eq!(back.subject, "Zażółć");
        assert_eq!(back.from_email, "anna@klient.pl");
        assert_eq!(back.message_id, "<e@x>");
        assert_eq!(back.date_ts, parse_message(raw.as_bytes()).unwrap().date_ts);
        assert!(back.body_text.contains("Cześć"));
        assert_eq!(
            back.attachments[0].content.as_deref(),
            Some(&[1u8, 2, 3][..])
        );
        assert_eq!(
            eml_file_name(&store, acc, id).unwrap(),
            "2027-01-15 Zażółć.eml"
        );
    }

    #[test]
    fn mail_read_before_it_arrived_is_not_answered() {
        let (mut store, acc) = setup();
        let folder = store.ensure_folder(acc, "INBOX").unwrap();
        let parsed = parse_message(raw("anna@klient.pl", "czytana", "").as_bytes()).unwrap();
        let meta = GmailMeta {
            uid: 1,
            gm_msgid: 1,
            gm_thrid: 1,
            seen: true,
            labels: vec!["INBOX".into()],
            ..GmailMeta::default()
        };
        store.upsert_message(acc, folder, &meta, &parsed).unwrap();
        let filters = [filter(
            Category::Incoming,
            vec![
                Action::Star,
                Action::AutoReply {
                    subject: String::new(),
                    text: "x".into(),
                },
            ],
        )];
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!((run.changed, run.effects.len(), run.skipped), (1, 0, 1));
    }

    #[test]
    fn deleting_comes_last_and_by_hand_is_left_to_the_caller() {
        let (mut store, acc) = setup();
        let id = add(&mut store, acc, "INBOX", &raw("anna@klient.pl", "a", ""), 1);
        let mut filters = [filter(
            Category::Incoming,
            vec![
                Action::DeleteFromServer,
                Action::Delete,
                Action::Export {
                    folder: "/x".into(),
                },
            ],
        )];
        if let Condition::Text { value, .. } = &mut filters[0].conditions[0] {
            *value = "a".into();
        }
        let run =
            apply_event(&mut store, acc, &filters, Category::Incoming, &[], &[], NOW).unwrap();
        assert_eq!(run.effects.len(), 2);
        assert_eq!(run.effects[1].action, Action::DeleteFromServer);
        assert!(store.in_trash(acc, id).unwrap());
        assert_eq!(store.run_filters(acc, &filters).unwrap().to_delete, [id]);
    }

    #[test]
    fn exports_reply_headers_and_keeps_signed_mail_byte_for_byte() {
        let (mut store, acc) = setup();
        let plain = raw("anna@klient.pl", "prosta", "In-Reply-To: <rodzic@x>\r\n");
        let id = add(&mut store, acc, "INBOX", &plain, 1);
        let eml = message_eml(&store, acc, id).unwrap();
        let back = parse_message(&eml).unwrap();
        assert_eq!(back.in_reply_to, "<rodzic@x>");
        assert!(back.body_text.contains("Treść prosta"));
        store
            .conn
            .execute(
                "INSERT INTO message_security(message_id, kind, raw) VALUES (?1, 'pgp', ?2)",
                params![id, b"ORYGINAL".to_vec()],
            )
            .unwrap();
        assert_eq!(message_eml(&store, acc, id).unwrap(), b"ORYGINAL");
    }

    #[test]
    fn formats_dates_with_offset() {
        assert_eq!(format_date(0, 0), ("1970-01-01".into(), "00:00".into()));
        assert_eq!(
            format_date_en(1_797_681_600 + 3600 + 65, 0),
            ("Saturday, December 19, 2026".into(), "1:01:05 PM".into())
        );
        assert_eq!(
            format_date(1_797_681_600, 60),
            ("2026-12-19".into(), "13:00".into())
        );
        assert_eq!(format_date(951_782_400, 0).0, "2000-02-29");
    }
}
