//! The data sets known on this device (desktop app, ROADMAP.md C3): a list with names, test marks and when each
//! was last used, in `datasets.toml` in the configuration folder (only 2.0 reads it).
//!
//! The *main* data set is the one the 1.x program knows: `config.toml` points to its folder and its local copy
//! lives directly in the state folder, so 1.x keeps working on the same computer. Every further data set has its
//! own local folder `<state folder>/datasets/<key>/`. The list is created from `config.toml` on first use.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config;
use crate::fsutil::atomic_write;
use crate::types::{Timestamp, new_id};

/// Key of the main data set.
pub const MAIN_KEY: &str = "main";

/// One known data set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    /// Shown name (e.g. "Orgeldienste" or "Test").
    pub label: String,
    pub data_dir: PathBuf,
    /// A data set for trying things out – the window marks it clearly.
    #[serde(default)]
    pub test: bool,
    /// When it was last opened (UTC, stored form).
    #[serde(default)]
    pub last_used: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ListFile {
    #[serde(default)]
    datasets: Vec<Entry>,
}

/// The list of data sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    entries: Vec<Entry>,
}

fn list_path() -> io::Result<PathBuf> {
    Ok(config::config_dir()?.join("datasets.toml"))
}

/// Default name of a data set: its folder's name.
pub fn default_label(data_dir: &Path) -> String {
    data_dir
        .file_name()
        .map_or_else(|| data_dir.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl Registry {
    /// Read the list; the main data set follows `config.toml` (added, moved or – if set up nowhere – dropped).
    pub fn load() -> io::Result<Registry> {
        let path = list_path()?;
        let mut file: ListFile = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => ListFile::default(),
            Err(e) => return Err(e),
        };
        let main_dir = config::load_config()?.data_dir;
        match (main_dir, file.datasets.iter().position(|e| e.key == MAIN_KEY)) {
            (Some(dir), Some(i)) => file.datasets[i].data_dir = dir,
            (Some(dir), None) => file.datasets.insert(
                0,
                Entry {
                    key: MAIN_KEY.to_owned(),
                    label: default_label(&dir),
                    data_dir: dir,
                    test: false,
                    last_used: None,
                },
            ),
            (None, Some(i)) => {
                file.datasets.remove(i);
            }
            (None, None) => {}
        }
        Ok(Registry { entries: file.datasets })
    }

    pub fn save(&self) -> io::Result<()> {
        let text = toml::to_string(&ListFile {
            datasets: self.entries.clone(),
        })
        .map_err(io::Error::other)?;
        let header =
            "# Dienstwerk – bekannte Datenbestände auf diesem Gerät (die Daten selbst liegen in ihren Ordnern)\n";
        atomic_write(&list_path()?, format!("{header}{text}").as_bytes())
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// The data set to open on start: the most recently used one (the main one if none was used yet).
    pub fn most_recent(&self) -> Option<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.last_used.is_some())
            .max_by(|a, b| a.last_used.cmp(&b.last_used))
            .or_else(|| self.get(MAIN_KEY))
            .or_else(|| self.entries.first())
    }

    /// Remember that a data set was opened now.
    pub fn touch(&mut self, key: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.key == key) {
            e.last_used = Some(Timestamp::now().as_str().to_owned());
        }
    }

    /// Record the main data set (after the first-run setup).
    pub fn set_main(&mut self, data_dir: &Path, label: &str, test: bool) {
        self.entries.retain(|e| e.key != MAIN_KEY);
        self.entries.insert(
            0,
            Entry {
                key: MAIN_KEY.to_owned(),
                label: label.to_owned(),
                data_dir: data_dir.to_path_buf(),
                test,
                last_used: None,
            },
        );
    }

    /// A key for a further data set (its local folder is created when it is set up).
    pub fn new_key() -> String {
        let id = new_id();
        id.chars().filter(char::is_ascii_hexdigit).collect::<String>()[..16.min(id.len())].to_owned()
    }

    /// Add a further data set; returns its key. A folder already in the list is not added twice.
    pub fn add(&mut self, key: &str, data_dir: &Path, label: &str, test: bool) -> String {
        if let Some(e) = self.entries.iter_mut().find(|e| e.data_dir == data_dir) {
            label.clone_into(&mut e.label);
            e.test = test;
            return e.key.clone();
        }
        self.entries.push(Entry {
            key: key.to_owned(),
            label: label.to_owned(),
            data_dir: data_dir.to_path_buf(),
            test,
            last_used: None,
        });
        key.to_owned()
    }

    /// Change name and test mark.
    pub fn update(&mut self, key: &str, label: &str, test: bool) -> bool {
        let Some(e) = self.entries.iter_mut().find(|e| e.key == key) else {
            return false;
        };
        label.clone_into(&mut e.label);
        e.test = test;
        true
    }

    /// Remove a further data set from the list (its data folder stays untouched). The main data set can't be
    /// removed – the 1.x program and the command line use it.
    pub fn remove(&mut self, key: &str) -> Result<(), &'static str> {
        if key == MAIN_KEY {
            return Err("Der Hauptdatenbestand kann nicht aus der Liste entfernt werden.");
        }
        let before = self.entries.len();
        self.entries.retain(|e| e.key != key);
        if self.entries.len() == before {
            return Err("Diesen Datenbestand gibt es nicht in der Liste.");
        }
        Ok(())
    }
}

/// The local folder (working copy, sync state) of a data set.
pub fn state_dir_for(key: &str) -> io::Result<PathBuf> {
    let root = config::state_dir()?;
    Ok(if key == MAIN_KEY {
        root
    } else {
        root.join("datasets").join(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_recent_add_update_remove() {
        let mut r = Registry::default();
        assert_eq!(r.most_recent(), None);
        r.set_main(Path::new("/d/main"), "Orgeldienste", false);
        let key = Registry::new_key();
        assert_eq!(key.len(), 16);
        assert_eq!(r.add(&key, Path::new("/d/test"), "Test", true), key);
        assert_eq!(
            r.add("other", Path::new("/d/test"), "Spielwiese", true),
            key,
            "same folder, same entry"
        );
        assert_eq!(r.most_recent().unwrap().key, MAIN_KEY);
        r.touch(&key);
        assert_eq!(r.most_recent().unwrap().label, "Spielwiese");
        assert!(r.update(&key, "Probe", false) && !r.get(&key).unwrap().test);
        assert!(r.remove(MAIN_KEY).is_err());
        assert!(r.remove(&key).is_ok() && r.remove(&key).is_err());
        assert_eq!(r.entries().len(), 1);
        assert_eq!(default_label(Path::new("/home/x/Dienstwerk")), "Dienstwerk");
    }

    #[test]
    fn list_file_round_trip() {
        let file = ListFile {
            datasets: vec![Entry {
                key: MAIN_KEY.into(),
                label: "Orgel „Dienste“".into(),
                data_dir: "/d/main".into(),
                test: false,
                last_used: Some("2026-11-27T10:00:00.000Z".into()),
            }],
        };
        let text = toml::to_string(&file).unwrap();
        assert_eq!(toml::from_str::<ListFile>(&text).unwrap(), file);
    }
}
