//! The diocese's form templates: not distributed with Dienstwerk, added once by the user (into `vorlagen/` of
//! the data folder, so every device has them).

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::path::Path;

use dienstwerk_core::forms;
use dienstwerk_core::types::FormType;
use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::services::Note;
use crate::session::AppState;

/// Names of the forms (of these types) whose file is missing.
pub fn missing(data_dir: &Path, types: impl IntoIterator<Item = FormType>) -> ApiResult<Vec<String>> {
    let wanted: Vec<&str> = types.into_iter().map(forms::template_for).collect();
    Ok(forms::template_status(&forms::template_dirs(data_dir))?
        .into_iter()
        .filter(|t| t.found.is_none() && wanted.contains(&t.id.as_str()))
        .map(|t| t.name)
        .collect())
}

/// Refuse with code `templates_missing` if a form of these types is missing.
pub fn require(data_dir: &Path, types: impl IntoIterator<Item = FormType>) -> ApiResult<()> {
    let missing = missing(data_dir, types)?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::with_code(
        format!(
            "Es fehlen Formularvorlagen: {}. Die Formulare der Diözese werden nicht mitgeliefert – bitte einmal unter \
             Einstellungen → Formularvorlagen hinzufügen.",
            missing.join("; ")
        ),
        "templates_missing",
    ))
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    /// Where the file was found (empty: missing).
    pub found: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct TemplateList {
    pub templates: Vec<TemplateInfo>,
    /// The folder imports go to (`vorlagen/` of the data folder).
    pub folder: String,
}

#[tauri::command]
pub fn template_status(state: State<'_, AppState>) -> ApiResult<TemplateList> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            Ok(TemplateList {
                templates: forms::template_status(&forms::template_dirs(&data_dir))?
                    .into_iter()
                    .map(|t| TemplateInfo {
                        found: t.found.map(|p| p.display().to_string()).unwrap_or_default(),
                        id: t.id,
                        name: t.name,
                    })
                    .collect(),
                folder: data_dir.join(forms::TEMPLATE_FOLDER).display().to_string(),
            })
        })
    }))
}

/// Add form files (each recognised by its checksum, whatever its name).
#[tauri::command]
pub fn import_templates(state: State<'_, AppState>, paths: Vec<String>) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            Ok(paths
                .iter()
                .map(|p| match forms::import_template(Path::new(p), &data_dir) {
                    Ok(name) => Note::new("success", format!("Formularvorlage hinzugefügt: {name}.")),
                    Err(e) => Note::new("error", e.to_string()),
                })
                .collect())
        })
    }))
}
