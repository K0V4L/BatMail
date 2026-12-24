//! Sync engine: pulls new messages from a `MailServer` into the `Store`.
//! The transport (IMAP + XOAUTH2) implements `MailServer`; tests use an in-memory fake.

use crate::{
    changes::{ChangeAction, ServerChange},
    parse::parse_message,
    store::{GmailMeta, Store, Upserted},
    Error, Result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderStatus {
    pub uidvalidity: u32,
    pub uid_next: u32,
    /// Number of messages in the folder (`* N EXISTS`), when the server reported it.
    pub exists: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct FetchedMessage {
    pub meta: GmailMeta,
    pub raw: Vec<u8>,
}

pub trait MailServer {
    fn select(&mut self, folder: &str) -> Result<FolderStatus>;
    /// Messages with `uid > after_uid`, oldest first, at most `limit`.
    fn fetch_after(
        &mut self,
        folder: &str,
        after_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>>;
    /// The newest messages with `above_uid < uid <= up_to_uid`, at most `limit`, oldest first.
    /// Empty only when there are none.
    fn fetch_newest(
        &mut self,
        folder: &str,
        above_uid: u32,
        up_to_uid: u32,
        limit: u32,
    ) -> Result<Vec<FetchedMessage>>;
    /// Current flags and labels of messages with `uid <= up_to_uid` (to pick up read/starred/label changes).
    fn fetch_state(&mut self, folder: &str, up_to_uid: u32) -> Result<Vec<GmailMeta>>;
    /// Adds `\Seen` to these messages on the server. Never deletes or moves anything.
    fn mark_seen(&mut self, _folder: &str, _uids: &[u32]) -> Result<()> {
        Ok(())
    }
    /// Applies a change the user made in StormBox to these messages of the selected folder.
    /// Only ever called for changes the user asked for (deleting included).
    fn apply_change(&mut self, _folder: &str, _action: ChangeAction, _uids: &[u32]) -> Result<()> {
        Err(Error::Server("this server does not accept changes".into()))
    }
    /// Gmail: adds or removes one label on these messages of the selected folder.
    fn change_label(
        &mut self,
        _folder: &str,
        _add: bool,
        _label: &str,
        _uids: &[u32],
    ) -> Result<()> {
        Err(Error::Server("this server does not accept labels".into()))
    }
    /// Moves these messages to the folder with the local label `label` (created if missing).
    fn move_to(&mut self, _folder: &str, _label: &str, _uids: &[u32]) -> Result<Moved> {
        Err(Error::Server("this server does not accept moves".into()))
    }
    /// Copies these messages to the folder with the local label `label` (created if missing).
    fn copy_to(&mut self, _folder: &str, _label: &str, _uids: &[u32]) -> Result<()> {
        Err(Error::Server("this server does not accept copies".into()))
    }
}

/// Where a server move put the messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moved {
    /// Server name of the target folder.
    pub folder: String,
    pub uidvalidity: u32,
    /// Old UID, new UID; empty when the server did not report them (`COPYUID`).
    pub uids: Vec<(u32, u32)>,
}

/// What a sync may change on the server.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncOptions {
    /// Mark newly downloaded unread messages as read on the server (like Gmail's POP option
    /// "keep Gmail's copy and mark it as read"). Not applied to the first full download, so an
    /// existing unread backlog is left as it is.
    pub mark_seen_on_server: bool,
    /// Older mail of a first download is fetched until then (at least one portion), and the rest
    /// by the next call. `None`: all of it now.
    pub older_until: Option<std::time::Instant>,
    /// Go on with that older mail only.
    pub only_older: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub added: u32,
    pub refreshed: u32,
    pub skipped_unparsable: u32,
    pub uidvalidity_reset: bool,
    /// Messages marked read on the server by this sync.
    pub marked_seen: u32,
    /// Changes made in StormBox (flags, deleting) that reached the server.
    pub pushed: u32,
    /// Local copies removed because the message is gone from the server folder.
    pub removed: u32,
    /// Changes that could not be pushed stay queued; this is the server's reply.
    pub push_error: Option<String>,
    /// Older mail is still to be downloaded.
    pub more: bool,
}

/// Order in which queued changes are sent: flags and labels, then moves, then deleting.
const PUSH_ORDER: [ChangeAction; 10] = [
    ChangeAction::Seen,
    ChangeAction::Unseen,
    ChangeAction::Flag,
    ChangeAction::Unflag,
    ChangeAction::Label,
    ChangeAction::Unlabel,
    // Before the original leaves the folder.
    ChangeAction::Copy,
    ChangeAction::Move,
    ChangeAction::Trash,
    ChangeAction::Delete,
];

/// Sends the folder's queued changes. Changes for an older UIDVALIDITY are dropped (their UIDs
/// may now name other messages). Returns how many were applied; on a server error the rest stay
/// queued and the error is returned with the count.
pub fn push_changes(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    status: FolderStatus,
) -> Result<(u32, Option<String>)> {
    let pending = store.pending_server_changes(account_id, Some(folder))?;
    let (current, stale): (Vec<ServerChange>, Vec<ServerChange>) = pending
        .into_iter()
        .partition(|c| c.uidvalidity == status.uidvalidity && c.uid != 0);
    store.finish_server_changes(&stale.iter().map(|c| c.id).collect::<Vec<_>>())?;
    let mut pushed = 0;
    // One command per action and label, in PUSH_ORDER.
    let mut groups: Vec<(ChangeAction, &str, Vec<&ServerChange>)> = Vec::new();
    for action in PUSH_ORDER {
        for c in current.iter().filter(|c| c.action == action) {
            match groups
                .iter_mut()
                .find(|(a, arg, _)| *a == action && *arg == c.arg)
            {
                Some(g) => g.2.push(c),
                None => groups.push((action, &c.arg, vec![c])),
            }
        }
    }
    let mut refused: Option<String> = None;
    let mut done: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for (action, arg, group) in &groups {
        let action = *action;
        for chunk in group.chunks(BATCH as usize) {
            let uids: Vec<u32> = chunk.iter().map(|c| c.uid).collect();
            let ids: Vec<i64> = chunk.iter().map(|c| c.id).collect();
            let mut moved = Moved::default();
            let result = match action {
                ChangeAction::Label | ChangeAction::Unlabel => {
                    server.change_label(folder, action == ChangeAction::Label, arg, &uids)
                }
                ChangeAction::Move => server.move_to(folder, arg, &uids).map(|m| moved = m),
                ChangeAction::Copy => server.copy_to(folder, arg, &uids),
                _ => server.apply_change(folder, action, &uids),
            };
            if let Err(e) = result {
                let msg = e.to_string();
                let rest: Vec<i64> = current
                    .iter()
                    .map(|c| c.id)
                    .filter(|id| !done.contains(id))
                    .collect();
                // A label or folder the server refuses must not hold up the other changes.
                if matches!(
                    action,
                    ChangeAction::Label
                        | ChangeAction::Unlabel
                        | ChangeAction::Move
                        | ChangeAction::Copy
                ) && !e.is_connection()
                {
                    store.fail_server_changes(&ids, &msg)?;
                    refused.get_or_insert(msg);
                    continue;
                }
                store.fail_server_changes(&rest, &msg)?;
                return Ok((pushed, Some(msg)));
            }
            store.finish_server_changes(&ids)?;
            done.extend(&ids);
            for c in chunk {
                match action {
                    ChangeAction::Seen | ChangeAction::Unseen => store.set_remote_seen_to(
                        account_id,
                        c.gm_msgid,
                        action == ChangeAction::Seen,
                    )?,
                    ChangeAction::Trash | ChangeAction::Delete => {
                        store.delete_by_msgid(account_id, c.gm_msgid)?
                    }
                    // Already in the target folder: nothing moved.
                    ChangeAction::Move if moved.folder == folder => {}
                    ChangeAction::Move => {
                        let new = moved.uids.iter().find(|(old, _)| *old == c.uid);
                        store.relocate(
                            account_id,
                            c.gm_msgid,
                            &moved.folder,
                            new.map(|(_, uid)| (moved.uidvalidity, *uid)),
                        )?
                    }
                    _ => {}
                }
            }
            pushed += chunk.len() as u32;
        }
    }
    Ok((pushed, refused))
}

/// Selects the folder and sends only its queued changes, without downloading anything
/// (used right after the user acts, so the server does not wait for the next mail check).
pub fn push_folder(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
) -> Result<(u32, Option<String>)> {
    let status = server.select(folder)?;
    push_changes(store, server, account_id, folder, status)
}

pub const BATCH: u32 = 200;

/// Thread of a message from a server without thread ids (plain IMAP): the first entry of
/// `References` (the thread's root), else `In-Reply-To`, else the message's own Message-ID.
/// Replies filed in other folders (Sent) land in the same thread. Always positive as i64.
pub fn header_thread_id(msg: &crate::parse::ParsedMessage, fallback: u64) -> u64 {
    let root = msg
        .references
        .iter()
        .find(|r| !r.trim().is_empty())
        .or(Some(&msg.in_reply_to).filter(|r| !r.trim().is_empty()))
        .or(Some(&msg.message_id).filter(|r| !r.trim().is_empty()));
    let Some(root) = root else { return fallback };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root
        .trim()
        .trim_matches(['<', '>'])
        .to_ascii_lowercase()
        .bytes()
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & 0x7fff_ffff_ffff_ffff).max(1)
}

/// Called during a folder's first download with the messages stored so far and the number in the
/// folder.
pub type Progress<'a> = &'a mut dyn FnMut(u32, u32);

/// Waits before the next connection after one breaks. Counted anew once a connection has brought
/// at least one message, so a long first download survives any number of breaks.
pub const RECONNECT_WAITS: [std::time::Duration; 3] = [
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(10),
    std::time::Duration::from_secs(30),
];

/// `sync_folder_with` that carries on over a new connection when the current one breaks or the
/// server stops answering. Stored messages are kept and not downloaded again. After a success
/// `server` is a working connection, possibly a new one.
#[allow(clippy::too_many_arguments)]
pub fn sync_folder_resuming<S: MailServer>(
    store: &mut Store,
    server: &mut S,
    reconnect: &mut dyn FnMut() -> Result<S>,
    wait: &mut dyn FnMut(std::time::Duration),
    account_id: i64,
    folder: &str,
    opts: SyncOptions,
    progress: Progress,
) -> Result<SyncReport> {
    let mut report = SyncReport::default();
    let mut failures = 0;
    loop {
        let before = report.added + report.skipped_unparsable;
        let mut error = match sync_folder_into(
            store,
            server,
            account_id,
            folder,
            opts,
            &mut report,
            progress,
        ) {
            Ok(()) => return Ok(report),
            Err(e) if e.is_connection() => e,
            Err(e) => return Err(e),
        };
        if report.added + report.skipped_unparsable > before {
            failures = 0;
        }
        loop {
            let Some(pause) = RECONNECT_WAITS.get(failures) else {
                return Err(error);
            };
            failures += 1;
            wait(*pause);
            match reconnect() {
                Ok(new) => {
                    *server = new;
                    break;
                }
                Err(e) => error = e,
            }
        }
    }
}

/// Incremental sync of one folder (Gmail: `[Gmail]/All Mail`, which holds every message once).
/// Read-only on the server.
pub fn sync_folder(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
) -> Result<SyncReport> {
    sync_folder_with(store, server, account_id, folder, SyncOptions::default())
}

pub fn sync_folder_with(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    opts: SyncOptions,
) -> Result<SyncReport> {
    let mut report = SyncReport::default();
    sync_folder_into(
        store,
        server,
        account_id,
        folder,
        opts,
        &mut report,
        &mut |_, _| {},
    )?;
    Ok(report)
}

/// Stores one downloaded message. Returns its UID and id when it should be marked read on the
/// server; `mark_from`: the first UID to mark, if any.
fn store_fetched(
    store: &mut Store,
    account_id: i64,
    folder_id: i64,
    f: FetchedMessage,
    mark_from: Option<u32>,
    report: &mut SyncReport,
) -> Result<Option<(u32, u64)>> {
    if store.is_deleted_here(account_id, f.meta.gm_msgid)? {
        // Deleted here by the user: not downloaded again.
        return Ok(None);
    }
    let Ok(parsed) = parse_message(&f.raw) else {
        report.skipped_unparsable += 1;
        return Ok(None);
    };
    let mut meta = f.meta;
    if meta.gm_thrid == 0 {
        meta.gm_thrid = header_thread_id(&parsed, meta.gm_msgid);
    }
    store.adopt_moved(folder_id, &meta, &parsed.message_id)?;
    match store.upsert_message(account_id, folder_id, &meta, &parsed)? {
        Upserted::Inserted(_) => {
            report.added += 1;
            if !meta.seen && mark_from.is_some_and(|from| meta.uid >= from) {
                return Ok(Some((meta.uid, meta.gm_msgid)));
            }
        }
        Upserted::Updated(_) => report.refreshed += 1,
    }
    Ok(None)
}

/// Marks new messages read on the server, after each batch, so an interrupted sync leaves at most
/// one batch unmarked.
fn mark_downloaded(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    to_mark: Vec<(u32, u64)>,
    report: &mut SyncReport,
) -> Result<()> {
    if to_mark.is_empty() {
        return Ok(());
    }
    let (uids, ids): (Vec<u32>, Vec<u64>) = to_mark.into_iter().unzip();
    server.mark_seen(folder, &uids)?;
    store.set_remote_seen(account_id, &ids)?;
    report.marked_seen += uids.len() as u32;
    Ok(())
}

/// Adds to `report` as it goes, so what was done before an error is still counted.
fn sync_folder_into(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    opts: SyncOptions,
    report: &mut SyncReport,
    progress: Progress,
) -> Result<()> {
    let folder_id = store.ensure_folder(account_id, folder)?;
    let status = server.select(folder)?;
    let (known_validity, mut last_uid) = store.folder_state(folder_id)?;

    // UIDs only grow: a next UID at or below one already seen means another mailbox under the same
    // UIDVALIDITY (e.g. the account moved to another server).
    let went_back = status.uid_next != 0 && last_uid >= status.uid_next;
    if known_validity != 0 && (known_validity != status.uidvalidity || went_back) {
        store.reset_folder(folder_id)?;
        last_uid = 0;
        report.uidvalidity_reset = true;
    }

    // Mail that was in the folder before its first download began. Remembered, because that
    // download may be cut short and finished by a later sync.
    let backlog_end = match store.first_download_end(folder_id)? {
        Some(end) if last_uid > 0 => end,
        _ => {
            store.set_first_download_end(folder_id, status.uid_next)?;
            status.uid_next
        }
    };

    // The first download goes from the newest message down, so new mail shows at once however large
    // the mailbox is. Also one that an older version began from the oldest message and left
    // unfinished.
    if status.uid_next != 0
        && store.gap(folder_id)?.is_none()
        && last_uid.saturating_add(1) < backlog_end
    {
        let newest = status.uid_next - 1;
        store.set_gap(folder_id, last_uid, newest)?;
        store.set_folder_state(folder_id, status.uidvalidity, newest)?;
        // Nothing of a first download is here yet to be refreshed below.
        last_uid = if last_uid == 0 { 0 } else { newest };
    }
    let mark_from = opts.mark_seen_on_server.then_some(backlog_end);
    if opts.only_older {
        return fetch_gap(
            store, server, account_id, folder, folder_id, status, opts, mark_from, report, progress,
        );
    }

    // Changes made here go to the server first, so the refresh below does not undo them.
    let (pushed, push_error) = push_changes(store, server, account_id, folder, status)?;
    report.pushed += pushed;
    report.push_error = push_error;
    // Still queued (the server refused or was unreachable): the local state wins for now.
    let pending: std::collections::HashSet<u64> = store
        .pending_server_changes(account_id, Some(folder))?
        .iter()
        .map(|c| c.gm_msgid)
        .collect();

    // Refresh mutable state of what we already have before fetching new mail.
    if last_uid > 0 {
        let state = server.fetch_state(folder, last_uid)?;
        let present: std::collections::HashSet<u32> = state.iter().map(|m| m.uid).collect();
        for meta in &state {
            if pending.contains(&meta.gm_msgid) {
                continue;
            }
            if store.update_state(account_id, meta)? {
                report.refreshed += 1;
            }
        }
        // Gone from the server (deleted or moved elsewhere): drop the local copy too. An empty
        // answer only counts when the server also said the folder is empty.
        if !state.is_empty() || status.exists == Some(0) {
            report.removed += store.prune_vanished(folder_id, last_uid, &present)?;
        }
    }

    last_uid = last_uid.max(store.folder_state(folder_id)?.1);
    loop {
        let batch = server.fetch_after(folder, last_uid, BATCH)?;
        if batch.is_empty() {
            break;
        }
        let mut to_mark: Vec<(u32, u64)> = Vec::new();
        for f in batch {
            if f.meta.uid <= last_uid {
                return Err(Error::Server(format!(
                    "server returned uid {} <= {last_uid}",
                    f.meta.uid
                )));
            }
            last_uid = f.meta.uid;
            to_mark.extend(store_fetched(
                store, account_id, folder_id, f, mark_from, report,
            )?);
            // Persist progress per message so an interrupted sync resumes where it stopped.
            store.set_folder_state(folder_id, status.uidvalidity, last_uid)?;
        }
        mark_downloaded(store, server, account_id, folder, to_mark, report)?;
    }
    store.set_folder_state(folder_id, status.uidvalidity, last_uid)?;
    fetch_gap(
        store, server, account_id, folder, folder_id, status, opts, mark_from, report, progress,
    )
}

/// Downloads the older mail still missing (see [`Store::gap`]), the newest first, until
/// `opts.older_until`.
#[allow(clippy::too_many_arguments)]
fn fetch_gap(
    store: &mut Store,
    server: &mut dyn MailServer,
    account_id: i64,
    folder: &str,
    folder_id: i64,
    status: FolderStatus,
    opts: SyncOptions,
    mark_from: Option<u32>,
    report: &mut SyncReport,
    progress: Progress,
) -> Result<()> {
    report.more = false;
    while let Some((low, high)) = store.gap(folder_id)? {
        let batch = server.fetch_newest(folder, low, high, BATCH)?;
        if batch.is_empty() {
            store.set_gap(folder_id, 0, 0)?;
            break;
        }
        let mut to_mark: Vec<(u32, u64)> = Vec::new();
        let mut above = high.saturating_add(1);
        for f in batch.into_iter().rev() {
            let uid = f.meta.uid;
            if uid <= low || uid >= above {
                return Err(Error::Server(format!(
                    "server returned uid {uid} outside {low}..{above}"
                )));
            }
            above = uid;
            to_mark.extend(store_fetched(
                store, account_id, folder_id, f, mark_from, report,
            )?);
            store.set_gap(folder_id, low, uid - 1)?;
        }
        mark_downloaded(store, server, account_id, folder, to_mark, report)?;
        if let Some(total) = status.exists {
            progress(store.folder_message_count(folder_id)?.min(total), total);
        }
        if opts
            .older_until
            .is_some_and(|t| std::time::Instant::now() >= t)
        {
            report.more = store.gap(folder_id)?.is_some();
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    #[derive(Default)]
    pub struct FakeServer {
        pub validity: u32,
        pub messages: Vec<FetchedMessage>,
        /// UIDNEXT; never falls, also when the newest message is deleted.
        pub next: u32,
        /// Changes StormBox pushed, in order.
        pub applied: Vec<(ChangeAction, Vec<u32>)>,
        /// Refuse every change (server error).
        pub refuse: bool,
        /// Refuse only label changes.
        pub refuse_labels: bool,
        /// Report new UIDs of moved messages (`COPYUID`).
        pub report_uids: bool,
        /// Messages moved out, with the UID they got in the target folder.
        pub moved: Vec<FetchedMessage>,
        /// Folder and UID of messages copied.
        pub copied: Vec<(String, u32)>,
    }

    impl MailServer for FakeServer {
        fn select(&mut self, _: &str) -> Result<FolderStatus> {
            let above = self.messages.iter().map(|m| m.meta.uid).max().unwrap_or(0) + 1;
            self.next = self.next.max(above);
            Ok(FolderStatus {
                uidvalidity: self.validity,
                uid_next: self.next,
                exists: Some(self.messages.len() as u32),
            })
        }
        fn fetch_after(
            &mut self,
            _: &str,
            after_uid: u32,
            limit: u32,
        ) -> Result<Vec<FetchedMessage>> {
            let mut v: Vec<_> = self
                .messages
                .iter()
                .filter(|m| m.meta.uid > after_uid)
                .cloned()
                .collect();
            v.sort_by_key(|m| m.meta.uid);
            v.truncate(limit as usize);
            Ok(v)
        }
        fn fetch_newest(
            &mut self,
            _: &str,
            above_uid: u32,
            up_to_uid: u32,
            limit: u32,
        ) -> Result<Vec<FetchedMessage>> {
            let mut v: Vec<_> = self
                .messages
                .iter()
                .filter(|m| m.meta.uid > above_uid && m.meta.uid <= up_to_uid)
                .cloned()
                .collect();
            v.sort_by_key(|m| m.meta.uid);
            Ok(v.split_off(v.len().saturating_sub(limit as usize)))
        }
        fn fetch_state(&mut self, _: &str, up_to_uid: u32) -> Result<Vec<GmailMeta>> {
            Ok(self
                .messages
                .iter()
                .filter(|m| m.meta.uid <= up_to_uid)
                .map(|m| m.meta.clone())
                .collect())
        }
        fn mark_seen(&mut self, _: &str, uids: &[u32]) -> Result<()> {
            for m in self
                .messages
                .iter_mut()
                .filter(|m| uids.contains(&m.meta.uid))
            {
                m.meta.seen = true;
            }
            Ok(())
        }
        fn change_label(&mut self, _: &str, add: bool, label: &str, uids: &[u32]) -> Result<()> {
            if self.refuse || self.refuse_labels {
                return Err(Error::Server("NO [CANNOT] label refused".into()));
            }
            for m in self
                .messages
                .iter_mut()
                .filter(|m| uids.contains(&m.meta.uid))
            {
                m.meta.labels.retain(|l| l != label);
                if add {
                    m.meta.labels.push(label.into());
                }
            }
            Ok(())
        }
        fn copy_to(&mut self, _: &str, label: &str, uids: &[u32]) -> Result<()> {
            for uid in uids {
                self.copied.push((label.into(), *uid));
            }
            Ok(())
        }
        fn move_to(&mut self, _: &str, label: &str, uids: &[u32]) -> Result<Moved> {
            let mut out = Moved {
                folder: label.into(),
                uidvalidity: 9,
                uids: Vec::new(),
            };
            for uid in uids {
                let i = self
                    .messages
                    .iter()
                    .position(|m| m.meta.uid == *uid)
                    .unwrap();
                let mut m = self.messages.remove(i);
                let new = 77 + self.moved.len() as u32;
                m.meta.uid = new;
                m.meta.gm_msgid = crate::imap::synthetic_msgid(label, new);
                m.meta.labels = vec![label.into()];
                if self.report_uids {
                    out.uids.push((*uid, new));
                }
                self.moved.push(m);
            }
            Ok(out)
        }
        fn apply_change(&mut self, _: &str, action: ChangeAction, uids: &[u32]) -> Result<()> {
            if self.refuse {
                return Err(Error::Server("NO [CANNOT] refused".into()));
            }
            self.applied.push((action, uids.to_vec()));
            if action.removes() {
                self.messages.retain(|m| !uids.contains(&m.meta.uid));
            }
            for m in self
                .messages
                .iter_mut()
                .filter(|m| uids.contains(&m.meta.uid))
            {
                match action {
                    ChangeAction::Seen => m.meta.seen = true,
                    ChangeAction::Unseen => m.meta.seen = false,
                    ChangeAction::Flag => m.meta.starred = true,
                    ChangeAction::Unflag => m.meta.starred = false,
                    _ => {}
                }
            }
            Ok(())
        }
    }

    pub fn msg(
        uid: u32,
        thrid: u64,
        subject: &str,
        body: &str,
        labels: &[&str],
        seen: bool,
    ) -> FetchedMessage {
        let raw = format!(
            "Message-ID: <m{uid}@klient.pl>\r\nDate: Sat, 19 Dec 2026 12:{:02}:00 +0000\r\nFrom: Anna <anna@klient.pl>\r\nTo: jan@firma.pl\r\nSubject: {subject}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{body}\r\n",
            uid % 60
        );
        FetchedMessage {
            meta: GmailMeta {
                uid,
                gm_msgid: 1000 + uid as u64,
                gm_thrid: thrid,
                labels: labels.iter().map(|s| s.to_string()).collect(),
                seen,
                starred: false,
            },
            raw: raw.into_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    const ALL_MAIL: &str = "[Gmail]/All Mail";

    fn setup() -> (Store, i64) {
        let s = Store::open_in_memory().unwrap();
        let a = s.ensure_account("jan@firma.pl", "Jan").unwrap();
        (s, a)
    }

    #[test]
    fn first_sync_then_incremental() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 7,
            messages: vec![
                msg(
                    1,
                    10,
                    "Zapytanie ofertowe",
                    "Prosimy o wycenę wdrożenia",
                    &["INBOX"],
                    false,
                ),
                msg(
                    2,
                    10,
                    "Re: Zapytanie ofertowe",
                    "Dziękujemy",
                    &["INBOX"],
                    true,
                ),
                msg(
                    3,
                    20,
                    "Faktura",
                    "Termin płatności 14 dni",
                    &["INBOX", "Faktury"],
                    true,
                ),
            ],
            ..Default::default()
        };
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 3);
        let threads = store.list_threads(acc, "INBOX", None, 50).unwrap();
        assert_eq!(threads.len(), 2, "uids 1 and 2 share a thread");
        let t10 = threads.iter().find(|t| t.gm_thrid == 10).unwrap();
        assert_eq!(t10.message_count, 2);
        assert!(t10.unread, "one message in the thread is unread");

        srv.messages
            .push(msg(4, 20, "Re: Faktura", "Opłacone", &["INBOX"], false));
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(store.message_count().unwrap(), 4);
        // Nothing new: no duplicates.
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.added, 0);
        assert_eq!(store.message_count().unwrap(), 4);
    }

    #[test]
    fn flag_and_label_changes_are_picked_up() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Temat", "treść", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 1)]
        );

        srv.messages[0].meta.seen = true;
        srv.messages[0].meta.labels = vec!["Archiwum".into()];
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.refreshed, 1);
        assert!(store
            .list_threads(acc, "INBOX", None, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            store.list_threads(acc, "Archiwum", None, 10).unwrap().len(),
            1
        );
        assert!(store.unread_counts(acc).unwrap().is_empty());
    }

    #[test]
    fn uidvalidity_change_resets_the_folder() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Stary", "a", &["INBOX"], true)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.validity = 2;
        srv.messages = vec![msg(1, 30, "Nowy", "b", &["INBOX"], true)];
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(r.uidvalidity_reset);
        let threads = store.list_threads(acc, "INBOX", None, 10).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].subject, "Nowy");
    }

    #[test]
    fn unparsable_messages_are_skipped_not_fatal() {
        let (mut store, acc) = setup();
        let mut bad = msg(1, 10, "x", "y", &["INBOX"], true);
        bad.raw = Vec::new();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![bad, msg(2, 11, "Dobry", "ok", &["INBOX"], true)],
            ..Default::default()
        };
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!((r.added, r.skipped_unparsable), (1, 1));
    }

    #[test]
    fn search_ignores_polish_diacritics_and_matches_prefixes() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![
                msg(
                    1,
                    10,
                    "Zapytanie ofertowe",
                    "Prosimy o wycenę wdrożenia",
                    &["INBOX"],
                    true,
                ),
                msg(2, 11, "Faktura", "Termin płatności", &["INBOX"], true),
            ],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let hit = |q: &str| store.list_threads(acc, "INBOX", Some(q), 10).unwrap().len();
        assert_eq!(hit("wdrozenia"), 1);
        assert_eq!(hit("platnosci"), 1);
        assert_eq!(hit("zapyt"), 1);
        assert_eq!(hit("nieistnieje"), 0);
        assert_eq!(
            hit("\"; DROP TABLE messages; --"),
            0,
            "hostile input is just text"
        );
        assert_eq!(hit("   "), 2, "blank query means no filter");
    }

    #[test]
    fn starred_view_and_thread_messages() {
        let (mut store, acc) = setup();
        let mut m = msg(1, 10, "Ważne", "treść", &["INBOX"], true);
        m.meta.starred = true;
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![m],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.list_threads(acc, "STARRED", None, 10).unwrap().len(),
            1
        );
        let msgs = store.thread_messages(acc, 10).unwrap();
        assert_eq!(msgs[0].to, vec!["jan@firma.pl"]);
        assert_eq!(msgs[0].rfc_message_id, "<m1@klient.pl>");
    }

    #[test]
    fn new_mail_is_marked_read_on_server_but_stays_unread_here() {
        let (mut store, acc) = setup();
        let opts = SyncOptions {
            mark_seen_on_server: true,
            ..Default::default()
        };
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Stara", "treść", &["INBOX"], false)],
            ..Default::default()
        };
        // First full download: the existing unread backlog is left alone on the server.
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!((r.added, r.marked_seen), (1, 0));
        assert!(!srv.messages[0].meta.seen);

        srv.messages
            .push(msg(2, 20, "Nowa", "treść", &["INBOX"], false));
        srv.messages
            .push(msg(3, 30, "Już przeczytana", "treść", &["INBOX"], true));
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!((r.added, r.marked_seen), (2, 1));
        assert!(srv.messages[1].meta.seen, "new mail marked read on Gmail");
        assert_eq!(srv.messages.len(), 3, "nothing removed from the server");
        // Locally both unread messages are still unread, also after the next refresh.
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!(r.marked_seen, 0);
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 2)]
        );

        // A change made on Gmail later is still copied here.
        srv.messages[1].meta.seen = false;
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.messages[1].meta.seen = true;
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(
            store.unread_counts(acc).unwrap(),
            vec![("INBOX".to_string(), 1)]
        );
    }

    #[test]
    fn local_read_state_survives_a_sync_without_server_changes() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "Temat", "treść", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store.set_seen(id, true).unwrap();
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(store.unread_counts(acc).unwrap().is_empty());
    }

    #[test]
    fn default_sync_never_changes_the_server() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.messages.push(msg(2, 20, "B", "b", &["INBOX"], false));
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.marked_seen, 0);
        assert!(srv.messages.iter().all(|m| !m.meta.seen));
    }

    #[test]
    fn local_flag_changes_reach_the_server_before_the_refresh() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store.set_seen(id, true).unwrap();
        store.set_message_starred(id, true).unwrap();
        store
            .queue_server_change(acc, id, ChangeAction::Seen)
            .unwrap();
        store
            .queue_server_change(acc, id, ChangeAction::Flag)
            .unwrap();
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.pushed, 2);
        assert!(srv.messages[0].meta.seen && srv.messages[0].meta.starred);
        assert!(store.pending_server_changes(acc, None).unwrap().is_empty());
        let m = store.get_message(acc, id).unwrap().unwrap();
        assert!(m.seen && m.starred);
    }

    #[test]
    fn refused_changes_stay_queued_and_local_state_wins_meanwhile() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], false)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store.set_message_starred(id, true).unwrap();
        store
            .queue_server_change(acc, id, ChangeAction::Flag)
            .unwrap();
        srv.refuse = true;
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(r.push_error.unwrap().contains("refused"));
        assert!(store.get_message(acc, id).unwrap().unwrap().starred);
        let p = store.pending_server_changes(acc, None).unwrap();
        assert_eq!((p.len(), p[0].attempts), (1, 1));
        srv.refuse = false;
        assert_eq!(
            sync_folder(&mut store, &mut srv, acc, ALL_MAIL)
                .unwrap()
                .pushed,
            1
        );
        assert!(srv.messages[0].meta.starred);
    }

    #[test]
    fn deleting_on_the_server_only_when_asked_and_only_that_message() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![
                msg(1, 10, "Usuń", "a", &["INBOX"], true),
                msg(2, 20, "Zostaw", "b", &["INBOX"], true),
            ],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let rows = store.list_messages(acc, "INBOX", None, 10).unwrap();
        let id = rows.iter().find(|m| m.subject == "Usuń").unwrap().id;
        store
            .queue_server_change(acc, id, ChangeAction::Trash)
            .unwrap();
        store.delete_local_message(acc, id).unwrap();
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.pushed, 1);
        assert_eq!(srv.applied, vec![(ChangeAction::Trash, vec![1])]);
        assert_eq!(srv.messages.len(), 1);
        assert_eq!(store.message_count().unwrap(), 1);
    }

    #[test]
    fn emptying_trash_also_removes_messages_from_the_servers_trash() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![
                msg(1, 10, "Kosz na serwerze", "a", &["TRASH"], true),
                msg(2, 20, "Usunięta lokalnie", "b", &["INBOX"], true),
                msg(3, 30, "Zostaje", "c", &["INBOX"], true),
            ],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let rows = store.list_messages(acc, "INBOX", None, 10).unwrap();
        let id = rows
            .iter()
            .find(|m| m.subject == "Usunięta lokalnie")
            .unwrap()
            .id;
        store.trash_local_message(acc, id).unwrap();
        assert_eq!(
            store.list_messages(acc, "TRASH", None, 10).unwrap().len(),
            2
        );

        assert_eq!(store.empty_trash(acc).unwrap(), 2);
        // The next mail check neither brings them back nor deletes anything on the server.
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(store
            .list_messages(acc, "TRASH", None, 10)
            .unwrap()
            .is_empty());
        assert_eq!(store.message_count().unwrap(), 1);
        assert_eq!(srv.messages.len(), 3);
        assert!(srv.applied.is_empty());
    }

    #[test]
    fn a_local_delete_is_not_undone_by_a_full_download() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], true)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store.delete_local_message(acc, id).unwrap();
        // New UIDVALIDITY: everything is downloaded again, except what was deleted here.
        srv.validity = 2;
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(r.uidvalidity_reset);
        assert_eq!(store.message_count().unwrap(), 0);
        assert_eq!(srv.messages.len(), 1, "the server copy is untouched");
    }

    #[test]
    fn mail_deleted_elsewhere_disappears_here() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![
                msg(1, 10, "A", "a", &["INBOX"], true),
                msg(2, 20, "B", "b", &["INBOX"], true),
            ],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        srv.messages.remove(0);
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.removed, 1);
        assert_eq!(store.message_count().unwrap(), 1);
        srv.messages.clear();
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!(r.removed, 1, "an empty folder the server reports as empty");
        assert_eq!(store.message_count().unwrap(), 0);
    }

    #[test]
    fn changes_for_an_old_uidvalidity_are_dropped() {
        let (mut store, acc) = setup();
        let mut srv = FakeServer {
            validity: 1,
            messages: vec![msg(1, 10, "A", "a", &["INBOX"], true)],
            ..Default::default()
        };
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        let id = store.list_messages(acc, "INBOX", None, 10).unwrap()[0].id;
        store
            .queue_server_change(acc, id, ChangeAction::Trash)
            .unwrap();
        srv.validity = 9;
        sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert!(srv.applied.is_empty(), "UID 1 may now be another message");
        assert!(store.pending_server_changes(acc, None).unwrap().is_empty());
    }

    /// Hands out at most `batch` messages at a time and breaks after `left` such answers.
    struct Flaky {
        inner: FakeServer,
        batch: u32,
        left: u32,
    }

    impl MailServer for Flaky {
        fn select(&mut self, f: &str) -> Result<FolderStatus> {
            self.inner.select(f)
        }
        fn fetch_after(&mut self, f: &str, after: u32, _: u32) -> Result<Vec<FetchedMessage>> {
            self.inner.fetch_after(f, after, self.batch)
        }
        fn fetch_newest(
            &mut self,
            f: &str,
            above: u32,
            up_to: u32,
            _: u32,
        ) -> Result<Vec<FetchedMessage>> {
            if self.left == 0 {
                return Err(Error::Server(
                    "read: Resource temporarily unavailable (os error 35)".into(),
                ));
            }
            self.left -= 1;
            self.inner.fetch_newest(f, above, up_to, self.batch)
        }
        fn fetch_state(&mut self, f: &str, up_to: u32) -> Result<Vec<GmailMeta>> {
            self.inner.fetch_state(f, up_to)
        }
        fn mark_seen(&mut self, f: &str, uids: &[u32]) -> Result<()> {
            self.inner.mark_seen(f, uids)
        }
    }

    fn mailbox(count: u32) -> FakeServer {
        FakeServer {
            validity: 7,
            messages: (1..=count)
                .map(|u| msg(u, u as u64, "Temat", "Treść", &["INBOX"], false))
                .collect(),
            ..Default::default()
        }
    }

    fn flaky(count: u32, left: u32) -> Flaky {
        Flaky {
            inner: mailbox(count),
            batch: 2,
            left,
        }
    }

    const MARK: SyncOptions = SyncOptions {
        mark_seen_on_server: true,
        older_until: None,
        only_older: false,
    };

    #[test]
    fn a_broken_first_download_reconnects_and_goes_on() {
        let (mut store, acc) = setup();
        let (mut waits, mut shown) = (Vec::new(), Vec::new());
        let mut srv = flaky(10, 1);
        // Every connection brings one batch, so there are more breaks than waits in a row.
        let r = sync_folder_resuming(
            &mut store,
            &mut srv,
            &mut || Ok(flaky(10, 1)),
            &mut |d| waits.push(d),
            acc,
            ALL_MAIL,
            MARK,
            &mut |done, total| shown.push((done, total)),
        )
        .unwrap();
        assert_eq!((r.added, r.marked_seen), (10, 0));
        assert_eq!(waits, [RECONNECT_WAITS[0]; 4]);
        assert_eq!(shown, [(2, 10), (4, 10), (6, 10), (8, 10), (10, 10)]);
    }

    #[test]
    fn a_dead_server_is_given_up_on_and_stored_mail_stays() {
        let (mut store, acc) = setup();
        let mut waits = Vec::new();
        let mut srv = flaky(10, 1);
        let e = sync_folder_resuming(
            &mut store,
            &mut srv,
            &mut || Err(Error::Server("connect: offline".into())),
            &mut |d| waits.push(d),
            acc,
            ALL_MAIL,
            MARK,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(e.to_string().contains("offline"));
        assert_eq!(waits, RECONNECT_WAITS);
        assert_eq!(store.message_count().unwrap(), 2);
    }

    #[test]
    fn finishing_a_first_download_later_leaves_old_unread_mail_unread() {
        let (mut store, acc) = setup();
        let mut srv = flaky(6, 1);
        assert!(sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, MARK).is_err());
        // Two new messages arrive before the next attempt.
        let mut srv = mailbox(8);
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, MARK).unwrap();
        assert_eq!((r.added, r.marked_seen), (6, 2));
        let seen: Vec<u32> = srv
            .messages
            .iter()
            .filter(|m| m.meta.seen)
            .map(|m| m.meta.uid)
            .collect();
        assert_eq!(seen, [7, 8]);
    }

    #[test]
    fn a_download_cut_short_by_an_older_version_counts_as_the_first() {
        let (mut store, acc) = setup();
        let mut srv = flaky(6, 1);
        assert!(sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, MARK).is_err());
        store
            .conn
            .execute_batch("ALTER TABLE folders DROP COLUMN backlog_uid; PRAGMA user_version=20;")
            .unwrap();
        let Store { conn, .. } = store;
        let mut store = Store::init(conn, false).unwrap();
        let mut srv = mailbox(6);
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, MARK).unwrap();
        assert_eq!((r.added, r.marked_seen), (4, 0));
    }

    fn uids(store: &Store) -> Vec<u32> {
        let mut stmt = store
            .conn
            .prepare("SELECT uid FROM messages ORDER BY uid")
            .unwrap();
        let v = stmt.query_map([], |r| r.get(0)).unwrap();
        v.map(|r| r.unwrap()).collect()
    }

    #[test]
    fn new_mail_shows_before_a_large_first_download_ends() {
        let (mut store, acc) = setup();
        let now = || SyncOptions {
            older_until: Some(std::time::Instant::now()),
            ..MARK
        };
        let mut srv = flaky(10, 100);
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, now()).unwrap();
        assert!(r.more);
        assert_eq!(uids(&store), [9, 10], "the newest come first");
        // A message sent and an answer to it, while most of the mailbox is still missing.
        for uid in [11, 12] {
            let m = msg(uid, uid as u64, "Nowa", "x", &["INBOX"], false);
            srv.inner.messages.push(m);
        }
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, now()).unwrap();
        assert_eq!((r.added, r.marked_seen, r.more), (4, 2, true));
        assert_eq!(uids(&store), [7, 8, 9, 10, 11, 12]);
        // The rest, without looking for new mail.
        let older = SyncOptions {
            only_older: true,
            ..MARK
        };
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, older).unwrap();
        assert_eq!((r.added, r.marked_seen, r.more), (6, 0, false));
        assert_eq!(uids(&store), (1..=12).collect::<Vec<_>>());
        let r = sync_folder(&mut store, &mut srv, acc, ALL_MAIL).unwrap();
        assert_eq!((r.added, r.removed), (0, 0));
    }

    #[test]
    fn a_download_begun_from_the_oldest_mail_goes_on_from_the_newest() {
        let (mut store, acc) = setup();
        sync_folder(&mut store, &mut mailbox(4), acc, ALL_MAIL).unwrap();
        // As version 0.83 left it: four of ten messages.
        let folder = store.ensure_folder(acc, ALL_MAIL).unwrap();
        store.set_first_download_end(folder, 11).unwrap();
        let opts = SyncOptions {
            older_until: Some(std::time::Instant::now()),
            ..MARK
        };
        let mut srv = flaky(12, 100);
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, opts).unwrap();
        assert_eq!((r.added, r.marked_seen, r.more), (2, 2, true));
        assert_eq!(uids(&store), [1, 2, 3, 4, 11, 12]);
        let r = sync_folder_with(&mut store, &mut srv, acc, ALL_MAIL, MARK).unwrap();
        assert_eq!((r.added, r.marked_seen, r.more), (6, 0, false));
        assert_eq!(uids(&store).len(), 12);
    }

    #[test]
    fn another_mailbox_under_the_same_address_is_downloaded_whole() {
        let plain = |uid: u32, subject: &str| {
            let mut m = msg(uid, 0, subject, "x", &["INBOX"], true);
            m.meta.gm_msgid = crate::imap::synthetic_msgid("INBOX", uid);
            m
        };
        // The new server counts UIDs from 1 again, with another UIDVALIDITY or the same one.
        for validity in [2, 1] {
            let (mut store, acc) = setup();
            let mut old = FakeServer {
                validity: 1,
                messages: (1..=5).map(|u| plain(u, "Stara")).collect(),
                ..Default::default()
            };
            sync_folder(&mut store, &mut old, acc, "INBOX").unwrap();
            for m in store.list_messages(acc, "INBOX", None, 10).unwrap() {
                store.delete_local_message(acc, m.id).unwrap();
            }
            let mut new = FakeServer {
                validity,
                messages: vec![plain(1, "Nowa"), plain(2, "Nowa")],
                ..Default::default()
            };
            let r = sync_folder(&mut store, &mut new, acc, "INBOX").unwrap();
            assert!(r.uidvalidity_reset);
            assert_eq!(r.added, 2, "UIDVALIDITY {validity}");
        }
    }
}
