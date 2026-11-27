//! Errors sent to the window: always a German message for the user, never a crash.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

/// A failed command, shown to the user.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ApiError {
    pub message: String,
    /// For errors the window reacts to specifically (e.g. `local_mismatch`).
    pub code: Option<String>,
    /// Field → message, for errors in a form.
    pub fields: BTreeMap<String, String>,
}

impl ApiError {
    pub fn new(message: impl Into<String>) -> ApiError {
        ApiError {
            message: message.into(),
            code: None,
            fields: BTreeMap::new(),
        }
    }

    pub fn with_code(message: impl Into<String>, code: &str) -> ApiError {
        ApiError {
            code: Some(code.to_owned()),
            ..ApiError::new(message)
        }
    }

    pub fn fields(fields: BTreeMap<String, String>) -> ApiError {
        ApiError {
            fields,
            ..ApiError::new("Bitte die markierten Felder prüfen.")
        }
    }
}

impl<E: std::fmt::Display> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError::new(e.to_string())
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Run a command body; a panic becomes an error message instead of taking the app down.
pub fn guarded<T>(f: impl FnOnce() -> ApiResult<T> + std::panic::UnwindSafe) -> ApiResult<T> {
    std::panic::catch_unwind(f).unwrap_or_else(|panic| {
        let detail = panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        log::error!("Interner Fehler: {detail}");
        Err(ApiError::new(format!(
            "Interner Fehler – bitte die Protokolldatei an die Entwicklung schicken. ({detail})"
        )))
    })
}
