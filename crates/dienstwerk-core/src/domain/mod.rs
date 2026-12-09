//! Business logic (port of `dienstwerk/domain`): services, payers and venues, settings, limits, quarters,
//! payment requests and their form rules, payments.

pub mod catalog;
pub mod checkouts;
pub mod entry;
pub mod filenames;
pub mod form_rules;
pub mod mail;
pub mod payments;
pub mod places;
pub mod quarters;
pub mod repo;
pub mod requests;
pub mod restore;
pub mod rules;
pub mod services;
pub mod settings;
pub mod stats;
pub mod today;

/// Errors of the business logic. `Invalid` carries a German message meant for the user.
#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Db(#[from] crate::db::DbError),
    #[error(transparent)]
    Store(#[from] crate::sync::store::StoreError),
    #[error(transparent)]
    Form(#[from] crate::forms::FormError),
    #[error("Datei kann nicht geschrieben werden: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = DomainError> = std::result::Result<T, E>;

pub(crate) fn invalid<T>(text: impl Into<String>) -> Result<T> {
    Err(DomainError::Invalid(text.into()))
}
