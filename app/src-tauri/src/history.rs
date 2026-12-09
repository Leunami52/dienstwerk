//! Undo and redo of this session's changes (the store keeps the steps, `dienstwerk_core::sync::undo`).

#![allow(clippy::needless_pass_by_value)] // Tauri hands the state over by value

use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiResult, guarded};
use crate::services::Note;
use crate::session::AppState;

/// What undo and redo would do now (German descriptions; `None` = nothing).
#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export)]
pub struct UndoState {
    pub undo: Option<String>,
    pub redo: Option<String>,
}

#[tauri::command]
pub fn undo_state(state: State<'_, AppState>) -> UndoState {
    let session = state.lock();
    session.store.as_ref().map_or_else(
        |_| UndoState::default(),
        |store| UndoState {
            undo: store.undo_label().map(str::to_owned),
            redo: store.redo_label().map(str::to_owned),
        },
    )
}

#[tauri::command]
pub fn undo(state: State<'_, AppState>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            Ok(match store.undo()? {
                Some(label) => Note::new("info", format!("Rückgängig gemacht: {label}.")),
                None => Note::new("warning", "Nichts mehr rückgängig zu machen."),
            })
        })
    }))
}

#[tauri::command]
pub fn redo(state: State<'_, AppState>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            Ok(match store.redo()? {
                Some(label) => Note::new("info", format!("Wiederhergestellt: {label}.")),
                None => Note::new("warning", "Nichts zu wiederholen."),
            })
        })
    }))
}
