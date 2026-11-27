//! Check-outs and restoring from them (port of `web/views_checkouts.py` and the restore part of
//! `web/views_import.py`). In the desktop app the files are picked on disk instead of uploaded.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};

use dienstwerk_core::domain::checkouts::{self, change_label, kind_label};
use dienstwerk_core::domain::restore;
use dienstwerk_core::io::checkout_codec::read_files;
use dienstwerk_core::io::csv_import::{SERVICE_SPEC, VENUE_SPEC};
use dienstwerk_core::types::{CheckoutChange, CheckoutKind, Date};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::services::Note;
use crate::session::AppState;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CheckoutRow {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub kind: String,
    pub kind_label: String,
    /// UTC time.
    pub created_at: String,
    pub count: u32,
    pub new_count: u32,
    pub changed_count: u32,
    pub removed_count: u32,
    /// Absolute path of the PDF, if it exists in this data folder.
    pub pdf_path: Option<String>,
    pub json_path: Option<String>,
    /// Numbers of the check-outs a reconstruction was made from.
    #[ts(type = "Array<number>")]
    pub sources: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CheckoutList {
    pub rows: Vec<CheckoutRow>,
    /// Services new or changed since the last check-out.
    pub pending: u32,
    pub total: u32,
}

fn existing(path: PathBuf) -> Option<String> {
    path.exists().then(|| path.display().to_string())
}

/// A check-out row as read (id, number, kind, created, file, sources, counts: all, new, changed, removed).
type StoredCheckout = (
    String,
    i64,
    CheckoutKind,
    String,
    String,
    Option<String>,
    u32,
    u32,
    u32,
    u32,
);

#[tauri::command]
pub fn list_checkouts(state: State<'_, AppState>) -> ApiResult<CheckoutList> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let conn = store.read()?;
            let mut stmt = conn.prepare(
                "SELECT c.id, c.number, c.kind, c.created_at, c.file_name, c.source_checkout_ids, \
                   (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id), \
                   (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'new'), \
                   (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'changed'), \
                   (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'removed') \
                 FROM checkout c WHERE c.deleted_at IS NULL ORDER BY c.number DESC",
            )?;
            let raw: Vec<StoredCheckout> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let number_of = |id: &str| raw.iter().find(|r| r.0 == id).map(|r| r.1);
            let rows = raw
                .iter()
                .map(|r| {
                    let ids: Vec<String> =
                        r.5.as_deref()
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or_default();
                    let pdf = data_dir.join(&r.4);
                    CheckoutRow {
                        id: r.0.clone(),
                        number: r.1,
                        kind: r.2.as_str().to_owned(),
                        kind_label: kind_label(r.2).to_owned(),
                        created_at: r.3.clone(),
                        count: r.6,
                        new_count: r.7,
                        changed_count: r.8,
                        removed_count: r.9,
                        json_path: existing(pdf.with_extension("json")),
                        pdf_path: existing(pdf),
                        sources: ids.iter().filter_map(|i| number_of(i)).collect(),
                    }
                })
                .collect();
            Ok(CheckoutList {
                rows,
                pending: u32::try_from(checkouts::pending_changes(&conn)?).unwrap_or(u32::MAX),
                total: conn.query_row("SELECT COUNT(*) FROM v_service", [], |r| r.get(0))?,
            })
        })
    }))
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CheckoutCreated {
    pub note: Note,
    pub pdf_path: String,
}

/// Create a check-out: `delta` (new and changed), `full`, or `combined` (from earlier check-outs).
#[tauri::command]
pub fn create_checkout(
    state: State<'_, AppState>,
    kind: String,
    source_ids: Vec<String>,
) -> ApiResult<CheckoutCreated> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let kind = CheckoutKind::parse(&kind).ok_or_else(|| ApiError::new("Unbekannte Art."))?;
        state.with_store(|store| {
            let (data_dir, device) = (store.data_dir().to_path_buf(), store.device().name.clone());
            let sources = if kind == CheckoutKind::Combined {
                source_ids.clone()
            } else {
                Vec::new()
            };
            let created = store.transaction(|tx| -> Result<checkouts::Created, ApiError> {
                checkouts::create(tx, kind, &data_dir, &sources, dienstwerk_pdf::renderer(&device)).map_err(|e| {
                    let code = if kind == CheckoutKind::Delta {
                        "nothing_new"
                    } else {
                        "failed"
                    };
                    ApiError::with_code(e.to_string(), code)
                })
            })?;
            Ok(CheckoutCreated {
                note: Note::new(
                    "success",
                    format!(
                        "Check-out Nr. {} ({}, {} Dienste) erstellt.",
                        created.number,
                        kind_label(kind),
                        created.count
                    ),
                ),
                pdf_path: data_dir.join(&created.pdf_file).display().to_string(),
            })
        })
    }))
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CheckoutItem {
    pub service_id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub date: String,
    /// ISO (for the running count).
    pub iso: String,
    pub time: String,
    pub venue: String,
    pub payer: String,
    pub fee: String,
    pub note: String,
    pub change: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CheckoutDetail {
    #[ts(type = "number")]
    pub number: i64,
    pub kind_label: String,
    pub created_at: String,
    pub pdf_path: Option<String>,
    pub items: Vec<CheckoutItem>,
}

#[tauri::command]
pub fn checkout_detail(state: State<'_, AppState>, id: String) -> ApiResult<CheckoutDetail> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let conn = store.read()?;
            let (number, kind, created_at, file): (i64, CheckoutKind, String, String) = conn.query_row(
                "SELECT number, kind, created_at, file_name FROM checkout WHERE id = ?1 AND deleted_at IS NULL",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            let mut stmt =
                conn.prepare("SELECT service_id, change, snapshot_json FROM checkout_item WHERE checkout_id = ?1")?;
            let mut items: Vec<CheckoutItem> = stmt
                .query_map([&id], |r| {
                    let change: CheckoutChange = r.get(1)?;
                    let snapshot: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
                    let text = |k: &str| snapshot[k].as_str().unwrap_or_default().to_owned();
                    Ok(CheckoutItem {
                        service_id: r.get(0)?,
                        number: snapshot["nr"].as_i64().unwrap_or_default(),
                        date: Date::parse_iso(&text("date")).map(|d| d.german()).unwrap_or_default(),
                        iso: text("date"),
                        time: text("time"),
                        venue: snapshot["venue"]["name"].as_str().unwrap_or_default().to_owned(),
                        payer: snapshot["payer"]["short"].as_str().unwrap_or_default().to_owned(),
                        fee: dienstwerk_core::types::Cents(snapshot["fee"].as_i64().unwrap_or_default()).to_string(),
                        note: text("note"),
                        change: change_label(change).to_owned(),
                        deleted: snapshot["deleted"].as_bool().unwrap_or(false),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            items.sort_by_key(|i| i.number);
            Ok(CheckoutDetail {
                number,
                kind_label: kind_label(kind).to_owned(),
                created_at,
                pdf_path: existing(data_dir.join(file)),
                items,
            })
        })
    }))
}

// ---------------------------------------------------------------- restore

/// Files (PDF, JSON, scans, photos) and pasted QR texts to restore from.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct RestoreInput {
    pub paths: Vec<String>,
    pub pasted: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct RestoreCheck {
    pub sources: Vec<String>,
    pub problems: Vec<String>,
    /// Nothing readable was found.
    pub empty: bool,
    #[ts(type = "Array<number>")]
    pub checkouts: Vec<i64>,
    pub summary: String,
    /// Missing in the current data, to be added (lines for the list).
    pub additions: Vec<String>,
    pub differences: Vec<String>,
}

fn decode(input: &RestoreInput) -> (Vec<Value>, Vec<String>, Vec<String>) {
    let paths: Vec<&Path> = input.paths.iter().map(Path::new).collect();
    let decoded = read_files(&paths, &input.pasted, Some(&dienstwerk_pdf::Scanner));
    (decoded.payloads, decoded.problems, decoded.sources)
}

fn additions(plan: &restore::RestorePlan) -> Vec<String> {
    let numbers = |v: &[i64]| v.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    if !plan.add_services.is_empty() {
        out.push(format!("Dienste Nr. {}", numbers(&plan.add_services)));
    }
    if !plan.add_requests.is_empty() {
        out.push(format!("Anforderungen Nr. {}", numbers(&plan.add_requests)));
    }
    if !plan.add_payments.is_empty() {
        out.push(format!("Zahlungen {}", plan.add_payments.join(", ")));
    }
    if !plan.add_venues.is_empty() {
        out.push(format!("Orte: {}", plan.add_venues.join(", ")));
    }
    if !plan.add_payers.is_empty() {
        out.push(format!("Zahler: {}", plan.add_payers.join(", ")));
    }
    out.extend(plan.links.iter().cloned());
    out
}

/// Read the check-out data and show what a restore would do (nothing is changed).
#[tauri::command]
pub fn restore_check(state: State<'_, AppState>, input: RestoreInput) -> ApiResult<RestoreCheck> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let (payloads, problems, sources) = decode(&input);
        if payloads.is_empty() {
            return Ok(RestoreCheck {
                sources,
                problems,
                empty: true,
                checkouts: Vec::new(),
                summary: String::new(),
                additions: Vec::new(),
                differences: Vec::new(),
            });
        }
        state.with_store(|store| {
            let plan = restore::plan(&store.read()?, &payloads)?;
            Ok(RestoreCheck {
                sources,
                problems,
                empty: false,
                summary: plan.summary(),
                additions: additions(&plan),
                differences: plan.differences.iter().map(ToString::to_string).collect(),
                checkouts: plan.checkouts,
            })
        })
    }))
}

/// Restore: add what is missing (and additive links); with `overwrite` also take over every difference.
#[tauri::command]
pub fn restore_apply(state: State<'_, AppState>, input: RestoreInput, overwrite: bool) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let (payloads, _, _) = decode(&input);
        if payloads.is_empty() {
            return Err(ApiError::new("Die Check-out-Daten konnten nicht mehr gelesen werden."));
        }
        state.with_store(|store| {
            store.snapshot("pre-restore")?;
            let applied =
                store.transaction(|tx| -> Result<_, ApiError> { Ok(restore::apply(tx, &payloads, overwrite)?) })?;
            let numbers: Vec<String> = applied.checkouts.iter().map(i64::to_string).collect();
            let mut text = format!(
                "Wiederhergestellt aus Check-out Nr. {}: {}",
                numbers.join(", "),
                applied.summary()
            );
            if !overwrite && !applied.differences.is_empty() {
                text.push_str(" (Abweichungen wurden nicht übernommen)");
            }
            text.push('.');
            Ok(Note::new("success", text))
        })
    }))
}

/// Write an empty CSV template (header line, with BOM so spreadsheet programs recognise UTF-8).
#[tauri::command]
pub fn save_csv_template(kind: String, path: String) -> ApiResult<Note> {
    guarded(move || {
        let spec = match kind.as_str() {
            "services" => SERVICE_SPEC,
            "venues" => VENUE_SPEC,
            _ => return Err(ApiError::new("Unbekannte Vorlage.")),
        };
        let names: Vec<&str> = spec.iter().map(|(name, _)| *name).collect();
        let content = format!("\u{feff}{}\n", names.join(";"));
        dienstwerk_core::fsutil::atomic_write(Path::new(&path), content.as_bytes())?;
        Ok(Note::new("success", format!("Vorlage gespeichert: {path}")))
    })
}
