//! Optional notice of a newer version (off by default; switched on per device in the settings). Asks GitHub
//! for the latest release – with a plain user agent, nothing about the user or the data.

#![allow(clippy::needless_pass_by_value)] // Tauri hands values to commands by value

use serde::Serialize;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult};
use crate::prefs;

const LATEST: &str = "https://api.github.com/repos/Leunami52/dienstwerk/releases/latest";
const KEY: &str = "update_check";

/// A newer version than this one.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

/// `2.10.0` > `2.9.1`; a leading `v` and suffixes like `-rc1` are ignored.
fn newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    parts(candidate) > parts(current)
}

#[tauri::command]
pub fn get_update_check() -> bool {
    prefs::get(KEY).as_deref() == Some("on")
}

#[tauri::command]
pub fn set_update_check(on: bool) -> ApiResult<bool> {
    prefs::set(KEY, if on { "on" } else { "off" })?;
    Ok(on)
}

fn latest() -> Result<UpdateInfo, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .new_agent();
    let release: serde_json::Value = agent
        .get(LATEST)
        .header("User-Agent", concat!("Dienstwerk/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    let text = |key: &str| {
        release
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Ok(UpdateInfo {
        version: text("tag_name").trim_start_matches('v').to_owned(),
        url: text("html_url"),
    })
}

/// The newer version, if the check is switched on and there is one (`None` otherwise, also when offline).
/// `force`: check even when switched off (the button in the settings).
#[tauri::command]
pub async fn check_update(force: bool) -> ApiResult<Option<UpdateInfo>> {
    if !force && !get_update_check() {
        return Ok(None);
    }
    let found = tauri::async_runtime::spawn_blocking(latest)
        .await
        .map_err(|e| ApiError::new(e.to_string()))?;
    match found {
        Ok(info) if newer(&info.version, env!("CARGO_PKG_VERSION")) => Ok(Some(info)),
        Ok(_) => Ok(None),
        Err(e) if force => Err(ApiError::new(format!("Keine Verbindung zu GitHub: {e}"))),
        Err(e) => {
            log::info!("Suche nach neuer Version: {e}");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn compares_versions_by_number() {
        assert!(newer("2.10.0", "2.9.1"));
        assert!(newer("v2.2.0", "2.1.0"));
        assert!(!newer("2.1.0", "2.1.0"));
        assert!(!newer("2.1.0-rc1", "2.1.0"));
        assert!(!newer("", "2.1.0"));
    }
}
