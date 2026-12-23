//! StormBox core. Kept free of any Tauri/GUI dependency so it builds and tests on every platform.

pub mod addressbook;
pub mod applock;
pub mod arrivals;
pub mod attachments;
pub mod backup;
pub mod books;
pub mod changes;
pub mod crypto;
pub mod dbcrypt;
pub mod demo;
pub mod drafts;
pub mod export;
pub mod filters;
pub mod finder;
pub mod images;
pub mod imap;
pub mod import;
pub mod ldap;
pub mod maintenance;
pub mod notes;
pub mod oauth;
pub mod parse;
pub mod pop3;
pub mod providers;
pub mod schedule;
pub mod signatures;
pub mod smtp;
pub mod sorting;
pub mod store;
pub mod sync;
pub mod templates;
pub mod tnef;

/// Errors from the store, parser and sync engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("cannot parse message: {0}")]
    Parse(String),
    #[error("mail server: {0}")]
    Server(String),
    #[error("{0}")]
    Invalid(String),
}

impl Error {
    /// The connection itself failed, so nothing more can be sent on it.
    pub fn is_connection(&self) -> bool {
        matches!(self, Error::Server(m) if ["read", "write: ", "connection closed"]
            .iter()
            .any(|p| m.starts_with(p)))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
