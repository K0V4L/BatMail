//! Address books: the account's own, shared ones, and LDAP directories that are only searched.

use crate::{acc, accounts::secret, err, AppState, CmdResult};
use batmail_core::{
    addressbook::{Card, ContactDetails, ContactGroup},
    books::{AddressBook, Directory},
    ldap,
    store::{ContactInput, SavedContact, Store},
};
use serde::Serialize;
use std::path::Path;
use tauri::{Manager, State};

/// The book a command works on: the given one, if this account sees it, or the account's own.
pub fn chosen(store: &Store, account_id: i64, book: Option<i64>) -> CmdResult<i64> {
    match book {
        None => store.main_book(account_id).map_err(err),
        Some(id) => {
            let books = store.visible_books(account_id).map_err(err)?;
            let known = books.iter().any(|b| b.id == id);
            known.then_some(id).ok_or("nie ma takiej książki".into())
        }
    }
}

#[tauri::command]
pub fn list_books(state: State<AppState>) -> CmdResult<Vec<AddressBook>> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    if account != 0 {
        store.main_book(account).map_err(err)?;
    }
    store.visible_books(account).map_err(err)
}

#[tauri::command]
pub fn save_book(state: State<AppState>, id: Option<i64>, name: String) -> CmdResult<i64> {
    let store = state.store.lock().map_err(err)?;
    store.save_book(id, &name).map_err(err)
}

#[tauri::command]
pub fn delete_book(state: State<AppState>, id: i64) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.delete_book(id).map_err(err)
}

#[tauri::command]
pub fn transfer_contact(state: State<AppState>, id: i64, to: i64, keep: bool) -> CmdResult<i64> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    let from = store.book_of_contact(id).map_err(err)?;
    chosen(&store, account, from)?;
    let to = chosen(&store, account, Some(to))?;
    store.transfer_contact(id, to, keep).map_err(err)
}

// ---------- contacts and groups ----------

/// Contacts of one book, or of every book the account sees (`book` None).
#[tauri::command]
pub fn list_contacts(state: State<AppState>, book: Option<i64>) -> CmdResult<Vec<SavedContact>> {
    from_books(&state, book, Store::list_contacts)
}

#[tauri::command]
pub fn list_contact_groups(
    state: State<AppState>,
    book: Option<i64>,
) -> CmdResult<Vec<ContactGroup>> {
    from_books(&state, book, Store::list_groups)
}

fn from_books<T>(
    state: &State<AppState>,
    book: Option<i64>,
    list: impl Fn(&Store, i64) -> batmail_core::Result<Vec<T>>,
) -> CmdResult<Vec<T>> {
    let account = acc(state)?;
    let store = state.store.lock().map_err(err)?;
    let books = match book {
        Some(_) => vec![chosen(&store, account, book)?],
        None => {
            let all = store.visible_books(account).map_err(err)?;
            all.iter().map(|b| b.id).collect()
        }
    };
    let mut out = Vec::new();
    for b in books {
        out.extend(list(&store, b).map_err(err)?);
    }
    Ok(out)
}

/// Adds a contact to `book`, or changes one where it is.
#[tauri::command]
pub fn save_contact(
    state: State<AppState>,
    book: Option<i64>,
    id: Option<i64>,
    contact: ContactInput,
) -> CmdResult<SavedContact> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    let book = match id {
        Some(id) => store.book_of_contact(id).map_err(err)?,
        None => book,
    };
    let book = chosen(&store, account, book)?;
    store.save_contact_full(book, id, &contact).map_err(err)
}

#[tauri::command]
pub fn delete_contact(state: State<AppState>, id: i64) -> CmdResult<()> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    let Some(book) = store.book_of_contact(id).map_err(err)? else {
        return Ok(());
    };
    let book = chosen(&store, account, Some(book))?;
    store.delete_contact(book, id).map_err(err)
}

#[tauri::command]
pub fn save_contact_group(
    state: State<AppState>,
    book: Option<i64>,
    id: Option<i64>,
    name: String,
    note: String,
    hidden: bool,
    members: Option<Vec<i64>>,
) -> CmdResult<ContactGroup> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    let book = match id {
        Some(id) => store.book_of_group(id).map_err(err)?,
        None => book,
    };
    let book = chosen(&store, account, book)?;
    store
        .save_group(book, id, &name, &note, hidden, members.as_deref())
        .map_err(err)
}

#[tauri::command]
pub fn delete_contact_group(state: State<AppState>, id: i64) -> CmdResult<()> {
    let account = acc(&state)?;
    let store = state.store.lock().map_err(err)?;
    let Some(book) = store.book_of_group(id).map_err(err)? else {
        return Ok(());
    };
    let book = chosen(&store, account, Some(book))?;
    store.delete_group(book, id).map_err(err)
}

// ---------- LDAP ----------

/// Name under which the directory's password is kept next to the passwords of mail accounts.
fn secret_name(id: i64) -> String {
    format!("ldap:{id}")
}

fn password(dir: &Path, d: &Directory) -> String {
    if d.user.is_empty() {
        return String::new();
    }
    secret::load(dir, &secret_name(d.id)).unwrap_or_default()
}

#[derive(Serialize)]
pub struct Found {
    name: String,
    email: String,
    note: String,
    details: ContactDetails,
}

impl From<Card> for Found {
    fn from(c: Card) -> Self {
        Found {
            name: c.name,
            email: c.email,
            note: c.note,
            details: c.details,
        }
    }
}

#[tauri::command]
pub fn list_directories(state: State<AppState>) -> CmdResult<Vec<Directory>> {
    let store = state.store.lock().map_err(err)?;
    store.list_directories().map_err(err)
}

/// Checks the connection with a small search first; an empty password keeps the saved one.
#[tauri::command]
pub async fn save_directory(
    app: tauri::AppHandle,
    directory: Directory,
    password: String,
) -> CmdResult<i64> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        crate::applock::ensure_open(&state)?;
        let used = if password.is_empty() && directory.id != 0 {
            // The saved password goes only to the server it was given for.
            let store = state.store.lock().map_err(err)?;
            let old = store.list_directories().map_err(err)?;
            let same = old.iter().any(|o| {
                o.id == directory.id && o.host.eq_ignore_ascii_case(directory.host.trim())
            });
            if same {
                self::password(&state.data_dir, &directory)
            } else {
                String::new()
            }
        } else {
            password.clone()
        };
        ldap::find(&directory, &used, "batmail").map_err(err)?;
        let store = state.store.lock().map_err(err)?;
        let id = store.save_directory(&directory).map_err(err)?;
        if directory.user.trim().is_empty() {
            secret::delete(&state.data_dir, &secret_name(id));
        } else if !password.is_empty() {
            secret::store(&state.data_dir, &secret_name(id), &password)?;
        }
        Ok(id)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn delete_directory(state: State<AppState>, id: i64) -> CmdResult<()> {
    let store = state.store.lock().map_err(err)?;
    store.delete_directory(id).map_err(err)?;
    secret::delete(&state.data_dir, &secret_name(id));
    Ok(())
}

async fn search(
    app: tauri::AppHandle,
    query: String,
    wanted: impl Fn(&Directory) -> bool + Send + 'static,
    tolerant: bool,
) -> CmdResult<Vec<Found>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let directories = {
            let store = state.store.lock().map_err(err)?;
            store.list_directories().map_err(err)?
        };
        let mut out = Vec::new();
        for d in directories.iter().filter(|d| wanted(d)) {
            match ldap::find(d, &password(&state.data_dir, d), &query) {
                Ok(cards) => out.extend(cards.into_iter().map(Found::from)),
                Err(e) if tolerant => eprintln!("LDAP {}: {e}", d.name),
                Err(e) => return Err(err(e)),
            }
        }
        Ok(out)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn search_directory(
    app: tauri::AppHandle,
    id: i64,
    query: String,
) -> CmdResult<Vec<Found>> {
    search(app, query, move |d| d.id == id, false).await
}

/// People from the directories that may be asked while a recipient is typed.
#[tauri::command]
pub async fn suggest_from_directories(
    app: tauri::AppHandle,
    query: String,
) -> CmdResult<Vec<Found>> {
    search(app, query, |d| d.suggest, true).await
}
