//! First-run wizard (ROADMAP.md C2): set up a data set without the command line, enter personal data, import
//! paper records from CSV.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};

use dienstwerk_core::config;
use dienstwerk_core::datasets::MAIN_KEY;
use dienstwerk_core::io::csv_import::{ImportReport as CoreReport, import_csv};
use dienstwerk_core::profile::{self, Profile, ProfileInput};
use dienstwerk_core::setup::{self, FolderKind, InitError, InitOutcome, InitRequest};
use dienstwerk_core::types::{Date, PaymentMethod};
use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::api::{Status, status_of};
use crate::error::{ApiError, ApiResult, guarded};
use crate::session::{AppState, Session};

/// Suggestions for the wizard.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct WizardInfo {
    /// `Dokumente/Dienstwerk`.
    pub suggested_dir: Option<String>,
    /// The device's current name (computer name on first use).
    pub device_name: String,
    /// A local data set exists on this device already (e.g. the configuration was deleted).
    pub local_copy: bool,
}

fn wizard_info_inner() -> ApiResult<WizardInfo> {
    let state_dir = config::state_dir()?;
    let device = config::load_or_create_device(&state_dir, None)?;
    Ok(WizardInfo {
        suggested_dir: setup::suggested_data_dir().map(|p| p.display().to_string()),
        device_name: device.name,
        local_copy: state_dir.join("working.sqlite").exists(),
    })
}

#[tauri::command]
pub fn wizard_info() -> ApiResult<WizardInfo> {
    guarded(wizard_info_inner)
}

/// What a folder contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FolderState {
    Missing,
    Empty,
    Dataset,
    Other,
    NotAFolder,
}

/// `~/x` expanded and made absolute.
pub fn resolve(path: &str) -> PathBuf {
    let path = config::expand_user(Path::new(path.trim()));
    std::fs::canonicalize(&path).unwrap_or_else(|_| std::path::absolute(&path).unwrap_or(path))
}

#[tauri::command]
pub fn inspect_folder(path: String) -> FolderState {
    if path.trim().is_empty() {
        return FolderState::Missing;
    }
    match setup::inspect_folder(&resolve(&path)) {
        FolderKind::Missing => FolderState::Missing,
        FolderKind::Empty => FolderState::Empty,
        FolderKind::Dataset => FolderState::Dataset,
        FolderKind::Other => FolderState::Other,
        FolderKind::NotAFolder => FolderState::NotAFolder,
    }
}

/// Create a new data set (`new`) or open the one in the folder; the window then works with it.
#[tauri::command]
pub fn setup_data_set(
    state: State<'_, AppState>,
    path: String,
    new: bool,
    device_name: String,
    replace_local: bool,
) -> ApiResult<Status> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if path.trim().is_empty() {
            return Err(ApiError::with_code("Bitte einen Ordner angeben.", "no_folder"));
        }
        let data_dir = resolve(&path);
        let name = device_name.trim();
        let request = InitRequest {
            data_dir: &data_dir,
            new,
            device_name: (!name.is_empty()).then_some(name),
            replace_local,
            state_dir: None,
        };
        state.close();
        match setup::init(&request) {
            Ok((mut store, outcome)) => {
                if outcome != InitOutcome::AlreadySetUp {
                    store.open()?;
                }
                log::info!("Datenbestand eingerichtet ({outcome:?}): {}", data_dir.display());
                // the list of data sets follows config.toml for the main data set
                *state.lock() = Session::with(store, MAIN_KEY);
                status_of(state)
            }
            Err((error, _messages)) => {
                *state.lock() = Session::open_recent();
                let code = match error {
                    InitError::LocalMismatch => "local_mismatch",
                    InitError::DatasetExists(_) => "dataset_exists",
                    InitError::NoDataset(_) => "no_dataset",
                    _ => return Err(ApiError::new(error.to_string())),
                };
                Err(ApiError::with_code(error.to_string(), code))
            }
        }
    }))
}

/// The personal data of this device, as shown in the form.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProfileForm {
    pub surname: String,
    pub given_name: String,
    pub svnr: String,
    pub birth_date: String,
    pub address: String,
    pub iban: String,
    pub bic: String,
    /// `transfer` or `cash`.
    pub payment_method: String,
    pub signature_name: String,
}

impl From<Profile> for ProfileForm {
    fn from(p: Profile) -> Self {
        ProfileForm {
            surname: p.surname,
            given_name: p.given_name,
            svnr: p.svnr,
            birth_date: p.birth_date,
            address: p.address,
            iban: p.iban,
            bic: p.bic,
            payment_method: if p.payment_method == PaymentMethod::Cash {
                "cash"
            } else {
                "transfer"
            }
            .to_owned(),
            signature_name: p.signature_name,
        }
    }
}

#[tauri::command]
pub fn get_profile() -> ApiResult<ProfileForm> {
    guarded(|| Ok(profile::load(&config::profile_path()?)?.into()))
}

/// Saved personal data and hints about it (e.g. an implausible social security number).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ProfileSaved {
    pub profile: ProfileForm,
    pub warnings: Vec<String>,
    /// Fields still needed for a request form.
    pub missing: Vec<String>,
}

#[tauri::command]
pub fn save_profile(form: ProfileForm) -> ApiResult<ProfileSaved> {
    guarded(move || {
        let input = ProfileInput {
            surname: form.surname,
            given_name: form.given_name,
            svnr: form.svnr,
            birth_date: form.birth_date,
            address: form.address,
            iban: form.iban,
            bic: form.bic,
            payment_method: form.payment_method,
            signature_name: form.signature_name,
        };
        let p = profile::from_input(&input)
            .map_err(|errors| ApiError::fields(errors.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))?;
        profile::save(&config::profile_path()?, &p)?;
        Ok(ProfileSaved {
            warnings: profile::svnr_warnings(&p.svnr, &p.birth_date),
            missing: p.missing_fields(None).into_iter().map(str::to_owned).collect(),
            profile: p.into(),
        })
    })
}

/// Result of checking or importing CSV files.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ImportReport {
    pub ok: bool,
    pub imported: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub infos: Vec<String>,
    /// "12 Dienste, 3 neue Orte, …".
    pub summary: String,
}

fn report(r: &CoreReport, imported: bool) -> ImportReport {
    ImportReport {
        ok: r.ok(),
        imported,
        errors: r.errors.iter().map(ToString::to_string).collect(),
        warnings: r.warnings.iter().map(ToString::to_string).collect(),
        infos: r.infos.clone(),
        summary: r.summary(),
    }
}

/// Check CSV files (`run` = false) or import them (all or nothing, with a backup before).
#[tauri::command]
pub fn import_csv_files(
    state: State<'_, AppState>,
    services: String,
    venues: Option<String>,
    auto_venues: bool,
    run: bool,
) -> ApiResult<ImportReport> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let services = resolve(&services);
        let venues = venues.filter(|v| !v.trim().is_empty()).map(|v| resolve(&v));
        let today = Date::today();
        state.with_store(|store| {
            let check = import_csv(&store.read()?, &services, venues.as_deref(), auto_venues, true, today)?;
            if !run || !check.ok() {
                return Ok(report(&check, false));
            }
            store.snapshot("pre-import")?;
            let done = store.transaction(|tx| -> Result<CoreReport, ApiError> {
                let done = import_csv(tx, &services, venues.as_deref(), auto_venues, false, today)?;
                if done.ok() {
                    Ok(done)
                } else {
                    Err(ApiError::new("Import abgebrochen – es wurde nichts gespeichert."))
                }
            })?;
            Ok(report(&done, true))
        })
    }))
}
