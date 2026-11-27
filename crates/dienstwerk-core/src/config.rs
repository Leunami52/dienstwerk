//! Per-device configuration, never synced (port of `dienstwerk/config.py`): where the data folder is, the
//! device's identity, and the folders for configuration and the local working copy.
//!
//! Same files as the Python version (`config.toml`, `device.toml`, `profile.toml`), same environment overrides
//! (`DIENSTWERK_CONFIG_DIR`, `DIENSTWERK_STATE_DIR`) and on Linux the same folders (XDG), so both versions run
//! on the same device with the same settings.

use std::io;
use std::path::{Path, PathBuf};

use crate::fsutil::atomic_write;
use crate::sync::store::Device;
use crate::types::new_id;

/// Until 1.1 the program was called "Dienstbuch".
const LEGACY_DIR_NAME: &str = "dienstbuch";
pub const DEFAULT_PORT: u16 = 8765;

/// Move the per-device folder of the old program name over to the new one (once, if nothing new exists yet).
fn adopt_legacy_dir(new: PathBuf) -> PathBuf {
    let old = new.with_file_name(LEGACY_DIR_NAME);
    if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
        return old; // keep working with the old folder rather than starting empty
    }
    new
}

fn base_dirs() -> io::Result<directories::BaseDirs> {
    directories::BaseDirs::new().ok_or_else(|| io::Error::other("Kein Benutzerverzeichnis gefunden."))
}

/// Configuration folder (`~/.config/dienstwerk` on Linux).
pub fn config_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DIENSTWERK_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(adopt_legacy_dir(base_dirs()?.config_dir().join("dienstwerk")))
}

/// Folder of the local working copy, device identity and backups (`~/.local/share/dienstwerk` on Linux).
pub fn state_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DIENSTWERK_STATE_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(adopt_legacy_dir(base_dirs()?.data_local_dir().join("dienstwerk")))
}

/// A value for [`write_toml`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TomlValue {
    Text(String),
    Int(i64),
}

/// Write a flat TOML file the way the Python version does (header comment, one `key = value` per line).
pub fn write_toml(path: &Path, entries: &[(&str, TomlValue)], header: &str) -> io::Result<()> {
    let mut text = if header.is_empty() {
        String::new()
    } else {
        format!("# {header}\n")
    };
    for (key, value) in entries {
        let shown = match value {
            TomlValue::Int(i) => i.to_string(),
            TomlValue::Text(t) => serde_json::to_string(t).map_err(io::Error::other)?, // a valid TOML basic string
        };
        text.push_str(key);
        text.push_str(" = ");
        text.push_str(&shown);
        text.push('\n');
    }
    atomic_write(path, text.as_bytes())
}

/// Read a flat TOML file (missing file = empty table).
pub fn read_toml(path: &Path) -> io::Result<toml::Table> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(e),
    }
}

fn text(table: &toml::Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Settings of this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub data_dir: Option<PathBuf>,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            data_dir: None,
            port: DEFAULT_PORT,
        }
    }
}

/// `~/…` → home folder (like Python's `expanduser`).
pub fn expand_user(path: &Path) -> PathBuf {
    let Ok(rest) = path.strip_prefix("~") else {
        return path.to_path_buf();
    };
    base_dirs().map_or_else(|_| path.to_path_buf(), |b| b.home_dir().join(rest))
}

pub fn load_config() -> io::Result<Config> {
    let table = read_toml(&config_dir()?.join("config.toml"))?;
    let port = table
        .get("port")
        .and_then(toml::Value::as_integer)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(DEFAULT_PORT);
    Ok(Config {
        data_dir: text(&table, "data_dir").map(|d| expand_user(Path::new(&d))),
        port,
    })
}

pub fn save_config(cfg: &Config) -> io::Result<()> {
    let mut entries = Vec::new();
    if let Some(dir) = &cfg.data_dir {
        entries.push(("data_dir", TomlValue::Text(dir.to_string_lossy().into_owned())));
    }
    entries.push(("port", TomlValue::Int(i64::from(cfg.port))));
    write_toml(
        &config_dir()?.join("config.toml"),
        &entries,
        "Dienstwerk – Einstellungen dieses Geräts",
    )
}

fn hostname() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

/// The identity of this device (created on first use); `name` renames it.
pub fn load_or_create_device(state_dir: &Path, name: Option<&str>) -> io::Result<Device> {
    let path = state_dir.join("device.toml");
    let table = read_toml(&path)?;
    let (id, stored_name) = (text(&table, "device_id"), text(&table, "device_name"));
    if let Some(id) = &id
        && name.is_none_or(|n| Some(n) == stored_name.as_deref())
    {
        return Ok(Device {
            id: id.clone(),
            name: stored_name.unwrap_or_else(hostname),
        });
    }
    let device = Device {
        id: id.unwrap_or_else(new_id),
        name: name.map(str::to_owned).or(stored_name).unwrap_or_else(hostname),
    };
    write_toml(
        &path,
        &[
            ("device_id", TomlValue::Text(device.id.clone())),
            ("device_name", TomlValue::Text(device.name.clone())),
        ],
        "Dienstwerk – Geräteidentität",
    )?;
    Ok(device)
}

/// Where the personal data of this device is stored.
pub fn profile_path() -> io::Result<PathBuf> {
    Ok(config_dir()?.join("profile.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_identity_is_created_once_and_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create_device(dir.path(), Some("laptop")).unwrap();
        assert_eq!(first.name, "laptop");
        let again = load_or_create_device(dir.path(), None).unwrap();
        assert_eq!(again, first);
        let renamed = load_or_create_device(dir.path(), Some("büro")).unwrap();
        assert_eq!(
            (renamed.id.as_str(), renamed.name.as_str()),
            (first.id.as_str(), "büro")
        );
        let text = std::fs::read_to_string(dir.path().join("device.toml")).unwrap();
        assert_eq!(
            text,
            format!(
                "# Dienstwerk – Geräteidentität\ndevice_id = \"{}\"\ndevice_name = \"büro\"\n",
                first.id
            )
        );
    }

    #[test]
    fn legacy_folder_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dienstbuch")).unwrap();
        assert_eq!(
            adopt_legacy_dir(dir.path().join("dienstwerk")),
            dir.path().join("dienstwerk")
        );
        assert!(dir.path().join("dienstwerk").is_dir() && !dir.path().join("dienstbuch").exists());
    }
}
