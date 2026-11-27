//! Dienstwerk 1.x on this device (ROADMAP F1): 2.0 has taken over its settings and data; the hint offers to remove
//! the old menu entry and says how to remove the old program.

use serde::Serialize;
use ts_rs::TS;

use crate::error::{ApiResult, guarded};
use crate::services::Note;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LegacyInfo {
    /// The 1.x menu entry (and icon) is still there.
    pub launcher: bool,
    /// 1.x is still installed as a `uv tool`.
    pub uv_tool: bool,
}

/// What of 1.x is left – only for the real setup (a test installation runs with its own settings folder,
/// `DIENSTWERK_CONFIG_DIR`, and must not offer to remove the 1.x in daily use) and until dismissed.
pub fn info() -> Option<LegacyInfo> {
    if std::env::var_os("DIENSTWERK_CONFIG_DIR").is_some() || crate::prefs::legacy_hint_dismissed() {
        return None;
    }
    let found = dienstwerk_core::legacy::find();
    (!found.is_empty()).then(|| LegacyInfo {
        launcher: !found.launcher.is_empty(),
        uv_tool: found.uv_tool.is_some(),
    })
}

#[tauri::command]
pub fn remove_legacy_launcher() -> ApiResult<Note> {
    guarded(|| {
        let removed = dienstwerk_core::legacy::remove_launcher()?;
        Ok(Note::new(
            "success",
            if removed.is_empty() {
                "Der Starter von Dienstwerk 1 war schon entfernt.".to_owned()
            } else {
                "Der Starter von Dienstwerk 1 ist entfernt – im Menü steht jetzt nur noch Dienstwerk 2.".to_owned()
            },
        ))
    })
}

#[tauri::command]
pub fn dismiss_legacy_hint() -> ApiResult<()> {
    guarded(|| Ok(crate::prefs::dismiss_legacy_hint()?))
}
