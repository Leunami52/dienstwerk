//! Commands the window calls. Types are exported to TypeScript (`app/src/lib/generated/`) by `cargo test`.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use dienstwerk_core::model::ServiceView;
use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::datasets::{self, DatasetInfo};
use crate::error::{ApiResult, guarded};
use crate::session::{AppState, Closed};
use dienstwerk_core::datasets::Registry;

/// Program and device facts for the footer and the About box.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct AppInfo {
    pub version: String,
    pub schema_version: u32,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        version: dienstwerk_core::VERSION.to_owned(),
        schema_version: dienstwerk_core::migrations::SCHEMA_VERSION,
    }
}

/// The German guide (PDF) of an installed Dienstwerk – `None` in a development build.
#[tauri::command]
pub fn guide_path(app: tauri::AppHandle) -> Option<String> {
    use tauri::Manager;
    let path = app.path().resource_dir().ok()?.join("Dienstwerk-Anleitung.pdf");
    path.exists().then(|| path.display().to_string())
}

/// The full text of Dienstwerk's licence (GNU GPL, version 3) for the help page.
#[tauri::command]
pub fn license_text() -> &'static str {
    include_str!("../../../LICENSE")
}

/// Whether a data set is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SessionState {
    Ready,
    /// Not set up on this device yet.
    NotConfigured,
    /// Opening failed (see `error`).
    Failed,
}

/// State of the data set and synchronisation (banners, footer).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Status {
    pub state: SessionState,
    /// Why opening failed.
    pub error: Option<String>,
    pub device: Option<String>,
    pub data_dir: Option<String>,
    pub data_dir_available: bool,
    pub dirty: bool,
    pub read_only: bool,
    pub merge_notices: u32,
    pub services: u32,
    /// The open data set (name, test mark …).
    pub dataset: Option<DatasetInfo>,
    /// The running quarter and reminders about finished ones (banners).
    pub quarter: Option<crate::misc::QuarterInfo>,
    /// Leftovers of Dienstwerk 1.x on this device (hint with the way to remove them).
    pub legacy: Option<crate::legacy::LegacyInfo>,
    /// Notes collected since the last call (e.g. about merges), German.
    pub messages: Vec<String>,
}

pub fn status_of(state: &AppState) -> ApiResult<Status> {
    let mut session = state.lock();
    let dataset = session
        .key
        .as_deref()
        .and_then(|k| Registry::load().ok().and_then(|r| r.get(k).map(datasets::info)));
    let store = match &mut session.store {
        Ok(store) => store,
        Err(closed) => {
            let (state, error) = match closed {
                Closed::NotConfigured => (SessionState::NotConfigured, None),
                Closed::Failed(message) => (SessionState::Failed, Some(message.clone())),
            };
            return Ok(Status {
                state,
                error,
                device: None,
                data_dir: None,
                data_dir_available: false,
                dirty: false,
                read_only: false,
                merge_notices: 0,
                services: 0,
                dataset,
                quarter: None,
                legacy: crate::legacy::info(),
                messages: Vec::new(),
            });
        }
    };
    let conn = store.read()?;
    let merge_notices: u32 = conn.query_row("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0", [], |r| {
        r.get(0)
    })?;
    let services = u32::try_from(ServiceView::all(&conn)?.len()).unwrap_or(u32::MAX);
    Ok(Status {
        state: SessionState::Ready,
        error: None,
        device: Some(store.device().name.clone()),
        data_dir: Some(store.data_dir().display().to_string()),
        data_dir_available: store.data_dir_available(),
        dirty: store.dirty(),
        read_only: store.read_only,
        merge_notices,
        services,
        dataset,
        quarter: Some(crate::misc::quarter_info(&conn)?),
        legacy: crate::legacy::info(),
        // the "data folder unreachable" notice is already a permanent banner
        messages: std::mem::take(&mut store.messages)
            .into_iter()
            .filter(|m| !m.ends_with("ist nicht erreichbar – Änderungen bleiben vorerst lokal gespeichert."))
            .collect(),
    })
}

#[tauri::command]
pub fn status(state: State<'_, AppState>) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| status_of(state)))
}

/// Integrate changes from other devices and publish pending ones.
#[tauri::command]
pub fn sync_now(state: State<'_, AppState>) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| Ok(store.sync()?))?;
        status_of(state)
    }))
}
