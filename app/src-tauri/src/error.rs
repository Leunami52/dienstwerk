//! Errors sent to the window: always a German message for the user, never a crash.

use serde::Serialize;
use ts_rs::TS;

/// A failed command, shown to the user.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ApiError {
    pub message: String,
}

impl ApiError {
    pub fn new(message: impl Into<String>) -> ApiError {
        ApiError {
            message: message.into(),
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
