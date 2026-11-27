//! Setting up a device (port of `cmd_init` in `dienstwerk/cli.py`, shared by the command line and the desktop
//! app's first-run wizard): create a new data set in a folder, join the one already there, or recognise that
//! this device is already set up for it.

use std::path::{Path, PathBuf};

use crate::config::{self, Config};
use crate::db::{self, get_meta};
use crate::sync::store::{CANONICAL_NAME, Store, StoreError};

/// What `init` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    /// This device already works with the data set in that folder.
    AlreadySetUp,
    /// Joined the data set in the folder (e.g. one synced from another device).
    Joined,
    /// Created a new, empty data set.
    Created,
}

#[derive(Debug, thiserror::Error)]
pub enum InitError {
    /// Another local data set exists on this device (it is backed up and replaced with `replace_local`).
    #[error("Auf diesem Gerät existiert bereits ein lokaler Datenbestand, der nicht zu diesem Ordner passt.")]
    LocalMismatch,
    #[error("Im Ordner {0} existiert bereits ein Datenbestand – --new ist nicht möglich.")]
    DatasetExists(String),
    #[error("Im Ordner {0} wurde kein Datenbestand gefunden.")]
    NoDataset(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Db(#[from] db::DbError),
}

/// What the user chose.
#[derive(Debug, Clone)]
pub struct InitRequest<'a> {
    /// Absolute data folder.
    pub data_dir: &'a Path,
    /// Create a new data set (otherwise join the existing one).
    pub new: bool,
    /// Rename this device.
    pub device_name: Option<&'a str>,
    /// Back up and replace a local data set that belongs to another folder.
    pub replace_local: bool,
    /// Local folder of a further data set (desktop app); `None` = the main data set, which 1.x knows too: local
    /// copy in the state folder, and the configuration points to it.
    pub state_dir: Option<&'a Path>,
}

/// Set up this device; on success the configuration points to the folder and the store is returned open.
/// Notes of the store (German) are in `store.messages` – also on failure they're returned with the error.
pub fn init(req: &InitRequest<'_>) -> Result<(Store, InitOutcome), (InitError, Vec<String>)> {
    let root = config::state_dir().map_err(|e| (e.into(), Vec::new()))?;
    // the device identity belongs to the computer, shared by all data sets
    let device = config::load_or_create_device(&root, req.device_name).map_err(|e| (e.into(), Vec::new()))?;
    let state_dir = req.state_dir.map_or(root, Path::to_path_buf);
    let mut store = Store::new(req.data_dir, state_dir, device).map_err(|e| (e.into(), Vec::new()))?;
    match init_store(&mut store, req) {
        Ok(outcome) => Ok((store, outcome)),
        Err(e) => Err((e, std::mem::take(&mut store.messages))),
    }
}

fn init_store(store: &mut Store, req: &InitRequest<'_>) -> Result<InitOutcome, InitError> {
    let save_config = || {
        if req.state_dir.is_some() {
            return Ok(()); // a further data set: the list of data sets records it, not the 1.x configuration
        }
        config::save_config(&Config {
            data_dir: Some(req.data_dir.to_path_buf()),
            ..Config::default()
        })
    };
    if store.has_working() && !req.replace_local {
        let same_dataset = store.canonical_path().exists() && {
            let conn = db::connect(&store.canonical_path())?;
            get_meta(&conn, "dataset_id")? == store.dataset_id()?
        };
        if !same_dataset {
            return Err(InitError::LocalMismatch);
        }
        save_config()?;
        store.open()?;
        return Ok(InitOutcome::AlreadySetUp);
    }
    let shown = req.data_dir.display().to_string();
    let outcome = if store.canonical_path().exists() {
        if req.new {
            return Err(InitError::DatasetExists(shown));
        }
        store.join()?;
        InitOutcome::Joined
    } else {
        if !req.new {
            return Err(InitError::NoDataset(shown));
        }
        store.create_new()?;
        InitOutcome::Created
    };
    save_config()?;
    Ok(outcome)
}

/// What a chosen folder contains (for the wizard's hints).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderKind {
    /// Doesn't exist yet – it will be created.
    Missing,
    /// Exists and is empty.
    Empty,
    /// Contains a Dienstwerk data set.
    Dataset,
    /// Contains other files (a new data set can still be created there).
    Other,
    /// Not a folder.
    NotAFolder,
}

pub fn inspect_folder(path: &Path) -> FolderKind {
    if !path.exists() {
        return FolderKind::Missing;
    }
    if !path.is_dir() {
        return FolderKind::NotAFolder;
    }
    if path.join(CANONICAL_NAME).exists() {
        return FolderKind::Dataset;
    }
    match std::fs::read_dir(path) {
        Ok(mut entries) => {
            if entries.next().is_none() {
                FolderKind::Empty
            } else {
                FolderKind::Other
            }
        }
        Err(_) => FolderKind::Other,
    }
}

/// Where a new data set goes by default: `Dokumente/Dienstwerk` (the user's documents folder).
pub fn suggested_data_dir() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    let documents = dirs
        .document_dir()
        .map_or_else(|| dirs.home_dir().join("Dokumente"), Path::to_path_buf);
    Some(documents.join("Dienstwerk"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_recognised() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(inspect_folder(&dir.path().join("neu")), FolderKind::Missing);
        assert_eq!(inspect_folder(dir.path()), FolderKind::Empty);
        std::fs::write(dir.path().join("notiz.txt"), "x").unwrap();
        assert_eq!(inspect_folder(dir.path()), FolderKind::Other);
        assert_eq!(inspect_folder(&dir.path().join("notiz.txt")), FolderKind::NotAFolder);
        std::fs::write(dir.path().join(CANONICAL_NAME), "").unwrap();
        assert_eq!(inspect_folder(dir.path()), FolderKind::Dataset);
    }
}
