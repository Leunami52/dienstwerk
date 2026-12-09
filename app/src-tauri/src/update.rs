//! Optional notice of a newer version: whether it is switched on (per device, off by default). The window
//! itself asks GitHub (`app/src/lib/update.ts`); the program makes no internet connection.

use crate::error::ApiResult;
use crate::prefs;

const KEY: &str = "update_check";

#[tauri::command]
pub fn get_update_check() -> bool {
    prefs::get(KEY).as_deref() == Some("on")
}

#[tauri::command]
pub fn set_update_check(on: bool) -> ApiResult<bool> {
    prefs::set(KEY, if on { "on" } else { "off" })?;
    Ok(on)
}
