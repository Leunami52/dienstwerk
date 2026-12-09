//! Settings of the desktop app on this device only (`desktop.toml` in the configuration folder, next to the
//! 1.x `config.toml`, which stays untouched): the colour theme, the window size, and whether the hint about 1.x
//! was dismissed.

use std::path::PathBuf;

use dienstwerk_core::config::{TomlValue, config_dir, read_toml, write_toml};
use tauri::{Manager, Runtime, Theme};

use crate::error::{ApiError, ApiResult, guarded};

const THEMES: [&str; 3] = ["auto", "light", "dark"];

fn path() -> std::io::Result<PathBuf> {
    Ok(config_dir()?.join("desktop.toml"))
}

pub(crate) fn get(key: &str) -> Option<String> {
    path()
        .and_then(|p| read_toml(&p))
        .ok()
        .and_then(|t| t.get(key).and_then(|v| v.as_str()).map(str::to_owned))
}

/// Store one setting; the others in the file stay.
pub(crate) fn set(key: &str, value: &str) -> std::io::Result<()> {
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

fn reviewed_key(dataset: &str) -> String {
    let clean: String = dataset
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("reviewed_{clean}")
}

/// Until which day what was entered in advance has been checked on this device ("Alles geprüft").
pub fn reviewed_until(dataset: &str) -> Option<dienstwerk_core::types::Date> {
    get(&reviewed_key(dataset)).and_then(|d| dienstwerk_core::types::Date::parse_iso(&d))
}

pub fn set_reviewed_until(dataset: &str, day: dienstwerk_core::types::Date) -> std::io::Result<()> {
    set(&reviewed_key(dataset), &day.iso())
}

/// The window as it was closed last: maximised (also the first time) or its size (`1200x820`, logical pixels).
fn saved_size() -> Option<(f64, f64)> {
    let text = get("window")?;
    let (w, h) = text.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// Restore the window (maximised unless it was closed smaller) and show it.
pub fn restore_window<R: Runtime>(app: &impl Manager<R>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if let Some((width, height)) = saved_size() {
        let _ = window.unmaximize();
        let _ = window.set_size(tauri::LogicalSize::new(width.max(760.0), height.max(520.0)));
        let _ = window.center();
    } else {
        let _ = window.maximize();
    }
    if let Err(e) = window.show() {
        log::error!("Fenster konnte nicht angezeigt werden: {e}");
    }
}

/// Remember how the window is closed: maximised (or full screen), else its size.
pub fn remember_window<R: Runtime>(window: &tauri::Window<R>) {
    let big = window.is_maximized().unwrap_or(true) || window.is_fullscreen().unwrap_or(false);
    let value = match (big, window.inner_size(), window.scale_factor()) {
        (false, Ok(size), Ok(scale)) => {
            let size = size.to_logical::<f64>(scale);
            format!("{:.0}x{:.0}", size.width, size.height)
        }
        _ => "maximized".to_owned(),
    };
    if let Err(e) = set("window", &value) {
        log::warn!("Fenstergröße konnte nicht gespeichert werden: {e}");
    }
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
