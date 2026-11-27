//! Several data sets (ROADMAP.md C3): list, switch, add, rename, remove from the list (the data stays on disk).

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use dienstwerk_core::datasets::{self, Entry, MAIN_KEY, Registry};
use dienstwerk_core::setup::{self, InitError, InitOutcome, InitRequest};
use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::api::{Status, status_of};
use crate::error::{ApiError, ApiResult, guarded};
use crate::session::{AppState, Session};
use crate::wizard::resolve;

/// A data set as shown in the list.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct DatasetInfo {
    pub key: String,
    pub label: String,
    pub data_dir: String,
    pub test: bool,
    /// UTC time it was last opened.
    pub last_used: Option<String>,
    /// The one the 1.x program and the command line use.
    pub main: bool,
    /// Its folder exists right now (a USB disk may be unplugged).
    pub available: bool,
}

pub fn info(e: &Entry) -> DatasetInfo {
    DatasetInfo {
        key: e.key.clone(),
        label: e.label.clone(),
        data_dir: e.data_dir.display().to_string(),
        test: e.test,
        last_used: e.last_used.clone(),
        main: e.key == MAIN_KEY,
        available: e.data_dir.is_dir(),
    }
}

#[tauri::command]
pub fn list_datasets() -> ApiResult<Vec<DatasetInfo>> {
    guarded(|| Ok(Registry::load()?.entries().iter().map(info).collect()))
}

#[tauri::command]
pub fn switch_dataset(state: State<'_, AppState>, key: String) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if Registry::load()?.get(&key).is_none() {
            return Err(ApiError::new("Diesen Datenbestand gibt es nicht in der Liste."));
        }
        state.switch(&key);
        status_of(state)
    }))
}

/// Set up a further data set (new or existing folder) and switch to it.
#[tauri::command]
pub fn add_dataset(
    state: State<'_, AppState>,
    path: String,
    new: bool,
    label: String,
    test: bool,
    replace_local: bool,
) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if path.trim().is_empty() {
            return Err(ApiError::with_code("Bitte einen Ordner angeben.", "no_folder"));
        }
        let data_dir = resolve(&path);
        let mut registry = Registry::load()?;
        if let Some(known) = registry.entries().iter().find(|e| e.data_dir == data_dir) {
            return Err(ApiError::with_code(
                format!("Dieser Ordner ist schon als „{}“ in der Liste.", known.label),
                "already_listed",
            ));
        }
        let key = Registry::new_key();
        let state_dir = datasets::state_dir_for(&key)?;
        let request = InitRequest {
            data_dir: &data_dir,
            new,
            device_name: None,
            replace_local,
            state_dir: Some(&state_dir),
        };
        let previous = state.lock().key.clone();
        state.close();
        match setup::init(&request) {
            Ok((mut store, outcome)) => {
                if outcome != InitOutcome::AlreadySetUp {
                    store.open()?;
                }
                let label = Some(label.trim().to_owned())
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| datasets::default_label(&data_dir));
                registry.add(&key, &data_dir, &label, test);
                registry.save()?;
                log::info!("Datenbestand „{label}“ hinzugefügt: {}", data_dir.display());
                *state.lock() = Session::with(store, &key);
                status_of(state)
            }
            Err((error, _)) => {
                // back to the data set that was open before
                *state.lock() = previous.map_or_else(Session::open_recent, |k| Session::open_key(&k));
                let _ = std::fs::remove_dir_all(&state_dir);
                let code = match error {
                    InitError::DatasetExists(_) => "dataset_exists",
                    InitError::NoDataset(_) => "no_dataset",
                    _ => return Err(ApiError::new(error.to_string())),
                };
                Err(ApiError::with_code(error.to_string(), code))
            }
        }
    }))
}

/// Rename a data set or change its test mark.
#[tauri::command]
pub fn update_dataset(state: State<'_, AppState>, key: String, label: String, test: bool) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let label = label.trim();
        if label.is_empty() {
            return Err(ApiError::fields(
                [("label".to_owned(), "Bitte einen Namen angeben.".to_owned())].into(),
            ));
        }
        let mut registry = Registry::load()?;
        if !registry.update(&key, label, test) {
            return Err(ApiError::new("Diesen Datenbestand gibt es nicht in der Liste."));
        }
        registry.save()?;
        status_of(state)
    }))
}

/// Remove a data set from the list – its folder and data stay untouched.
#[tauri::command]
pub fn remove_dataset(state: State<'_, AppState>, key: String) -> ApiResult<Vec<DatasetInfo>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if state.lock().key.as_deref() == Some(key.as_str()) {
            return Err(ApiError::new(
                "Der geöffnete Datenbestand kann nicht entfernt werden – zuerst einen anderen öffnen.",
            ));
        }
        let mut registry = Registry::load()?;
        registry.remove(&key).map_err(ApiError::new)?;
        registry.save()?;
        Ok(registry.entries().iter().map(info).collect())
    }))
}
