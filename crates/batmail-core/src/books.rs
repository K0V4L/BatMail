//! Address books. Every account has its own book; further books are shared by all accounts.
//! LDAP directories, which are only searched, are listed here too.

use crate::{
    imap::Security,
    store::{ContactInput, Store},
    Error, Result,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressBook {
    pub id: i64,
    /// Empty for the account's own book.
    pub name: String,
    pub shared: bool,
    pub contacts: i64,
}

/// An LDAP directory. The password is kept in the Keychain, not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Directory {
    /// 0: not saved yet.
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Where the search starts, e.g. `ou=people,dc=example,dc=com`.
    pub base: String,
    /// Empty: anonymous.
    pub user: String,
    /// Also asked while a recipient is being typed.
    pub suggest: bool,
}

/// v20: contacts belong to a book instead of an account. Runs after the older migrations.
pub(crate) fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS directories (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             name TEXT NOT NULL,
             host TEXT NOT NULL,
             port INTEGER NOT NULL,
             security TEXT NOT NULL,
             base TEXT NOT NULL DEFAULT '',
             user TEXT NOT NULL DEFAULT '',
             suggest INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    let old = conn
        .prepare("SELECT 1 FROM pragma_table_info('contacts') WHERE name = 'account_id'")?
        .exists([])?;
    if !old {
        return Ok(());
    }
    // The tables are rebuilt with the same ids. Without this, dropping the old ones would empty
    // `contact_group_members`, which refers to them.
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let done = conn.execute_batch(
        "BEGIN IMMEDIATE;
         INSERT OR IGNORE INTO address_books(account_id) SELECT id FROM accounts;
         CREATE TABLE contacts_v20 (
             id INTEGER PRIMARY KEY,
             book_id INTEGER NOT NULL REFERENCES address_books(id) ON DELETE CASCADE,
             email TEXT NOT NULL COLLATE NOCASE,
             name TEXT NOT NULL DEFAULT '',
             note TEXT NOT NULL DEFAULT '',
             details_json TEXT NOT NULL DEFAULT '{}',
             photo TEXT NOT NULL DEFAULT '',
             UNIQUE (book_id, email)
         );
         INSERT INTO contacts_v20
             SELECT c.id, b.id, c.email, c.name, c.note, c.details_json, c.photo
             FROM contacts c JOIN address_books b ON b.account_id = c.account_id;
         DROP TABLE contacts;
         ALTER TABLE contacts_v20 RENAME TO contacts;
         CREATE TABLE contact_groups_v20 (
             id INTEGER PRIMARY KEY,
             book_id INTEGER NOT NULL REFERENCES address_books(id) ON DELETE CASCADE,
             name TEXT NOT NULL COLLATE NOCASE,
             note TEXT NOT NULL DEFAULT '',
             hidden INTEGER NOT NULL DEFAULT 1,
             UNIQUE (book_id, name)
         );
         INSERT INTO contact_groups_v20
             SELECT g.id, b.id, g.name, g.note, g.hidden
             FROM contact_groups g JOIN address_books b ON b.account_id = g.account_id;
         DROP TABLE contact_groups;
         ALTER TABLE contact_groups_v20 RENAME TO contact_groups;
         COMMIT;",
    );
    if done.is_err() {
        let _ = conn.execute_batch("ROLLBACK");
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(done?)
}

/// The account's own book, created when it has none yet.
pub(crate) fn main_book(conn: &Connection, account_id: i64) -> Result<i64> {
    let find = || {
        conn.query_row(
            "SELECT id FROM address_books WHERE account_id = ?1",
            [account_id],
            |r| r.get(0),
        )
        .optional()
    };
    if let Some(id) = find()? {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO address_books(account_id) SELECT id FROM accounts WHERE id = ?1",
        [account_id],
    )?;
    find()?.ok_or_else(|| Error::Invalid("nie ma takiego konta".into()))
}

fn security_text(s: Security) -> &'static str {
    match s {
        Security::Tls => "tls",
        Security::Starttls => "starttls",
    }
}

impl Store {
    pub fn main_book(&self, account_id: i64) -> Result<i64> {
        main_book(&self.conn, account_id)
    }

    /// The account's own book first, then the shared ones by name.
    pub fn visible_books(&self, account_id: i64) -> Result<Vec<AddressBook>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.name, b.account_id IS NULL,
                    (SELECT COUNT(*) FROM contacts c WHERE c.book_id = b.id)
             FROM address_books b WHERE b.account_id = ?1 OR b.account_id IS NULL
             ORDER BY b.account_id IS NULL, b.name COLLATE NOCASE",
        )?;
        let books = stmt
            .query_map([account_id], |r| {
                Ok(AddressBook {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    shared: r.get(2)?,
                    contacts: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(books)
    }

    /// Adds (`id` None) or renames a shared book.
    pub fn save_book(&self, id: Option<i64>, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("podaj nazwę książki".into()));
        }
        let taken: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM address_books WHERE account_id IS NULL AND name = ?1 COLLATE NOCASE",
                [name],
                |r| r.get(0),
            )
            .optional()?;
        if taken.is_some_and(|t| Some(t) != id) {
            return Err(Error::Invalid(format!("książka „{name}” już istnieje")));
        }
        let Some(id) = id else {
            self.conn
                .execute("INSERT INTO address_books(name) VALUES (?1)", [name])?;
            return Ok(self.conn.last_insert_rowid());
        };
        let changed = self.conn.execute(
            "UPDATE address_books SET name = ?2 WHERE id = ?1 AND account_id IS NULL",
            params![id, name],
        )?;
        if changed == 0 {
            return Err(Error::Invalid("nie ma takiej książki".into()));
        }
        Ok(id)
    }

    /// Deletes a shared book with its contacts and groups. An account's own book stays.
    pub fn delete_book(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM address_books WHERE id = ?1 AND account_id IS NULL",
            [id],
        )?;
        Ok(())
    }

    /// The book a contact is in.
    pub fn book_of_contact(&self, id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT book_id FROM contacts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn book_of_group(&self, id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT book_id FROM contact_groups WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Puts a contact into another book, without its groups; `keep` leaves the original too.
    pub fn transfer_contact(&self, id: i64, to: i64, keep: bool) -> Result<i64> {
        let from = self
            .book_of_contact(id)?
            .filter(|from| *from != to)
            .ok_or_else(|| Error::Invalid("nie ma takiego kontaktu".into()))?;
        let c = self
            .list_contacts(from)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| Error::Invalid("nie ma takiego kontaktu".into()))?;
        let input = ContactInput {
            name: c.name,
            email: c.email,
            note: c.note,
            details: c.details,
            photo: c.photo,
            groups: Vec::new(),
        };
        self.atomic(|| {
            let new = self.save_contact_full(to, None, &input)?;
            if !keep {
                self.delete_contact(from, id)?;
            }
            Ok(new.id)
        })
    }

    pub fn list_directories(&self) -> Result<Vec<Directory>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, host, port, security, base, user, suggest FROM directories
             ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Directory {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    host: r.get(2)?,
                    port: r.get(3)?,
                    security: match r.get::<_, String>(4)?.as_str() {
                        "starttls" => Security::Starttls,
                        _ => Security::Tls,
                    },
                    base: r.get(5)?,
                    user: r.get(6)?,
                    suggest: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(rows)
    }

    pub fn save_directory(&self, d: &Directory) -> Result<i64> {
        let (name, host) = (d.name.trim(), d.host.trim());
        if host.is_empty() || d.port == 0 {
            return Err(Error::Invalid("podaj serwer LDAP i port".into()));
        }
        let name = if name.is_empty() { host } else { name };
        self.conn.execute(
            "INSERT INTO directories(id, name, host, port, security, base, user, suggest)
             VALUES (NULLIF(?1, 0), ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, host = excluded.host,
                 port = excluded.port, security = excluded.security, base = excluded.base,
                 user = excluded.user, suggest = excluded.suggest",
            params![
                d.id,
                name,
                host,
                d.port,
                security_text(d.security),
                d.base.trim(),
                d.user.trim(),
                d.suggest
            ],
        )?;
        Ok(if d.id == 0 {
            self.conn.last_insert_rowid()
        } else {
            d.id
        })
    }

    pub fn delete_directory(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM directories WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_books_are_seen_by_every_account_and_outlive_them() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.ensure_account("a@x.pl", "").unwrap();
        let b = store.ensure_account("b@x.pl", "").unwrap();
        let own = store.main_book(a).unwrap();
        assert_eq!(store.main_book(a).unwrap(), own);
        let shared = store.save_book(None, "Firma").unwrap();
        assert!(store.save_book(None, "firma").is_err());
        store
            .save_contact(own, None, "Ala Prywatna", "ala@dom.pl", "")
            .unwrap();
        let c = store
            .save_contact(shared, None, "Ala Firmowa", "ala@firma.pl", "")
            .unwrap();

        let seen = |store: &Store, acc| {
            let s = store.suggest_contacts(acc, "ala", &[], 9).unwrap();
            let mut s: Vec<_> = s.into_iter().map(|c| c.email).collect();
            s.sort();
            s
        };
        assert_eq!(seen(&store, a), ["ala@dom.pl", "ala@firma.pl"]);
        assert_eq!(seen(&store, b), ["ala@firma.pl"]);

        // The same address may be in two books; a move takes it out of the first one.
        let copy = store.transfer_contact(c.id, own, true).unwrap();
        assert_eq!(store.list_contacts(own).unwrap().len(), 2);
        assert!(store.transfer_contact(c.id, own, true).is_err());
        store.delete_contact(own, copy).unwrap();
        store.transfer_contact(c.id, own, false).unwrap();
        assert!(store.list_contacts(shared).unwrap().is_empty());

        store
            .save_contact(shared, None, "Ola", "ola@firma.pl", "")
            .unwrap();
        store.delete_account(a).unwrap();
        assert_eq!(store.list_contacts(shared).unwrap().len(), 1);
        store.delete_book(shared).unwrap();
        assert!(store.list_contacts(shared).unwrap().is_empty());
        let own_b = store.main_book(b).unwrap();
        store.delete_book(own_b).unwrap();
        assert_eq!(store.main_book(b).unwrap(), own_b);
    }

    #[test]
    fn contacts_and_groups_survive_the_move_to_books() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, name TEXT NOT NULL DEFAULT '');
             INSERT INTO accounts(id, email) VALUES (3, 'a@x.pl'), (8, 'b@x.pl');
             CREATE TABLE contacts (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                 email TEXT NOT NULL COLLATE NOCASE, name TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '', UNIQUE (account_id, email));
             INSERT INTO contacts VALUES (5, 8, 'ola@x.pl', 'Ola', 'n'), (6, 3, 'ola@x.pl', 'Inna Ola', '');
             CREATE TABLE contact_groups (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                 name TEXT NOT NULL COLLATE NOCASE, note TEXT NOT NULL DEFAULT '', hidden INTEGER NOT NULL DEFAULT 1, UNIQUE (account_id, name));
             INSERT INTO contact_groups VALUES (2, 8, 'Klub', '', 0);
             CREATE TABLE contact_group_members (group_id INTEGER NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
                 contact_id INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE, PRIMARY KEY (group_id, contact_id));
             INSERT INTO contact_group_members VALUES (2, 5);",
        )
        .unwrap();
        let store = Store::init(conn, false).unwrap();
        let book = store.main_book(8).unwrap();
        let c = &store.list_contacts(book).unwrap()[0];
        assert_eq!((c.id, c.name.as_str(), &c.groups[..]), (5, "Ola", &[2][..]));
        assert_eq!(store.list_groups(book).unwrap()[0].members, [5]);
        assert_eq!(
            store.list_contacts(store.main_book(3).unwrap()).unwrap()[0].id,
            6
        );
        // Deleting a contact still takes it out of its group, and nothing refers to a lost table.
        store.delete_contact(book, 5).unwrap();
        assert!(store.list_groups(book).unwrap()[0].members.is_empty());
        let broken: i64 = store
            .conn
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(broken, 0);
    }

    #[test]
    fn directories_are_saved_changed_and_deleted() {
        let store = Store::open_in_memory().unwrap();
        let mut d = Directory {
            id: 0,
            name: "".into(),
            host: "ldap.firma.pl".into(),
            port: 636,
            security: Security::Starttls,
            base: "dc=firma,dc=pl".into(),
            user: "".into(),
            suggest: true,
        };
        d.id = store.save_directory(&d).unwrap();
        d.name = "ldap.firma.pl".into();
        assert_eq!(store.list_directories().unwrap(), [d.clone()]);
        d.name = "Firma".into();
        assert_eq!(store.save_directory(&d).unwrap(), d.id);
        assert_eq!(store.list_directories().unwrap(), [d.clone()]);
        store.delete_directory(d.id).unwrap();
        assert!(store.list_directories().unwrap().is_empty());
    }
}
