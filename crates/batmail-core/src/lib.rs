//! BatMail core. Kept free of any Tauri/GUI dependency so it builds and tests on every platform.

pub mod addressbook;
pub mod attachments;
pub mod backup;
pub mod changes;
pub mod crypto;
pub mod dbcrypt;
pub mod demo;
pub mod export;
pub mod filters;
pub mod images;
pub mod imap;
pub mod import;
pub mod oauth;
pub mod parse;
pub mod pop3;
pub mod providers;
pub mod signatures;
pub mod smtp;
pub mod sorting;
pub mod store;
pub mod sync;
pub mod templates;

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

pub type Result<T> = std::result::Result<T, Error>;
