//! Settings of the desktop app on this device only (`desktop.toml` in the configuration folder, next to the
//! 1.x `config.toml`, which stays untouched): the colour theme.

use std::path::PathBuf;

use dienstwerk_core::config::{TomlValue, config_dir, read_toml, write_toml};
use tauri::{Manager, Runtime, Theme};

use crate::error::{ApiError, ApiResult, guarded};

const THEMES: [&str; 3] = ["auto", "light", "dark"];

fn path() -> std::io::Result<PathBuf> {
    Ok(config_dir()?.join("desktop.toml"))
}

/// `auto` (follows the system), `light` or `dark`; `auto` when unset or unreadable.
pub fn theme() -> String {
    path()
        .and_then(|p| read_toml(&p))
        .ok()
        .and_then(|t| t.get("theme").and_then(|v| v.as_str()).map(str::to_owned))
        .filter(|t| THEMES.contains(&t.as_str()))
        .unwrap_or_else(|| "auto".to_owned())
}

/// The window frame follows the chosen theme (`None` = the system's).
pub fn apply_to_window<R: Runtime>(app: &impl Manager<R>, theme: &str) {
    let wanted = match theme {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    if let Some(window) = app.get_webview_window("main")
        && let Err(e) = window.set_theme(wanted)
    {
        log::warn!("Fensterdesign konnte nicht gesetzt werden: {e}");
    }
}

#[tauri::command]
pub fn get_theme() -> String {
    theme()
}

#[tauri::command]
pub fn set_theme(app: tauri::AppHandle, theme: String) -> ApiResult<String> {
    // (the app handle is only used after the file is written; a panic there can't leave it half changed)
    guarded(std::panic::AssertUnwindSafe(move || {
        if !THEMES.contains(&theme.as_str()) {
            return Err(ApiError::new("Unbekanntes Design."));
        }
        let file = path()?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_toml(
            &file,
            &[("theme", TomlValue::Text(theme.clone()))],
            "Dienstwerk – Einstellungen nur für dieses Gerät",
        )?;
        apply_to_window(&app, &theme);
        Ok(theme)
    }))
}
