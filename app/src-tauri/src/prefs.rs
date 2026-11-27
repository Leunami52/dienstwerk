//! Settings of the desktop app on this device only (`desktop.toml` in the configuration folder, next to the
//! 1.x `config.toml`, which stays untouched): the colour theme, and whether the hint about 1.x was dismissed.

use std::path::PathBuf;

use dienstwerk_core::config::{TomlValue, config_dir, read_toml, write_toml};
use tauri::{Manager, Runtime, Theme};

use crate::error::{ApiError, ApiResult, guarded};

const THEMES: [&str; 3] = ["auto", "light", "dark"];

fn path() -> std::io::Result<PathBuf> {
    Ok(config_dir()?.join("desktop.toml"))
}

fn get(key: &str) -> Option<String> {
    path()
        .and_then(|p| read_toml(&p))
        .ok()
        .and_then(|t| t.get(key).and_then(|v| v.as_str()).map(str::to_owned))
}

/// Store one setting; the others in the file stay.
fn set(key: &str, value: &str) -> std::io::Result<()> {
    let file = path()?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut entries: Vec<(String, String)> = read_toml(&file)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned())))
        .filter(|(k, _)| k != key)
        .collect();
    entries.push((key.to_owned(), value.to_owned()));
    entries.sort();
    let entries: Vec<(&str, TomlValue)> = entries
        .iter()
        .map(|(k, v)| (k.as_str(), TomlValue::Text(v.clone())))
        .collect();
    write_toml(&file, &entries, "Dienstwerk – Einstellungen nur für dieses Gerät")
}

/// `auto` (follows the system), `light` or `dark`; `auto` when unset or unreadable.
pub fn theme() -> String {
    get("theme")
        .filter(|t| THEMES.contains(&t.as_str()))
        .unwrap_or_else(|| "auto".to_owned())
}

/// The hint about Dienstwerk 1.x was dismissed ("Nicht mehr anzeigen").
pub fn legacy_hint_dismissed() -> bool {
    get("legacy_hint").as_deref() == Some("dismissed")
}

pub fn dismiss_legacy_hint() -> std::io::Result<()> {
    set("legacy_hint", "dismissed")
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
        set("theme", &theme)?;
        apply_to_window(&app, &theme);
        Ok(theme)
    }))
}
