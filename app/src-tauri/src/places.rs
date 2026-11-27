//! Venues and payers in the window ("Orte & Zahler"). The rules live in `core::domain::places`.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use dienstwerk_core::domain::places::{self, PayerForm, VenueForm};
use dienstwerk_core::domain::rules::settlement_label;
use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::services::{Note, amount_input};
use crate::session::AppState;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct VenueItem {
    pub id: String,
    pub name: String,
    pub full_name: String,
    pub municipality: String,
    pub payer_id: String,
    pub payer_short: String,
    pub fee: String,
    pub time: String,
    pub settlement: String,
    pub settlement_label: String,
    pub note: String,
    pub active: bool,
    #[ts(type = "number")]
    pub uses: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PayerItem {
    pub id: String,
    pub short_name: String,
    pub name: String,
    pub parent_id: String,
    pub parent_short: String,
    pub fee: String,
    pub note: String,
    pub active: bool,
    #[ts(type = "number")]
    pub venue_count: i64,
    #[ts(type = "number")]
    pub uses: i64,
    pub contact_person: String,
    /// One or more addresses, separated by commas.
    pub email: String,
    pub phone: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Catalog {
    pub venues: Vec<VenueItem>,
    pub payers: Vec<PayerItem>,
}

/// All venues and payers (inactive ones last).
#[tauri::command]
pub fn get_catalog(state: State<'_, AppState>) -> ApiResult<Catalog> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let venues = places::venues(&conn)?
                .into_iter()
                .map(|v| VenueItem {
                    id: v.id,
                    name: v.name,
                    full_name: v.full_name.unwrap_or_default(),
                    municipality: v.municipality.unwrap_or_default(),
                    payer_id: v.payer_id,
                    payer_short: v.payer_short,
                    fee: v.fee.map(amount_input).unwrap_or_default(),
                    time: v.time.map(|t| t.text()).unwrap_or_default(),
                    settlement: v.settlement.as_str().to_owned(),
                    settlement_label: settlement_label(v.settlement).to_owned(),
                    note: v.note.unwrap_or_default(),
                    active: v.active,
                    uses: v.uses,
                })
                .collect();
            let payers = places::payers(&conn)?
                .into_iter()
                .map(|p| PayerItem {
                    id: p.id,
                    short_name: p.short_name,
                    name: p.name,
                    parent_id: p.parent_id.unwrap_or_default(),
                    parent_short: p.parent_short.unwrap_or_default(),
                    fee: p.fee.map(amount_input).unwrap_or_default(),
                    note: p.note.unwrap_or_default(),
                    active: p.active,
                    venue_count: p.venue_count,
                    uses: p.uses,
                    contact_person: p.contact.person.unwrap_or_default(),
                    email: p.contact.email.unwrap_or_default(),
                    phone: p.contact.phone.unwrap_or_default(),
                    address: p.contact.address.unwrap_or_default(),
                })
                .collect();
            Ok(Catalog { venues, payers })
        })
    }))
}

/// The venue form (`default_payer_id` = `__neu__` creates a new payer).
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct VenueFormDto {
    pub name: String,
    pub full_name: String,
    pub municipality: String,
    pub default_payer_id: String,
    pub new_payer_short: String,
    pub new_payer_name: String,
    pub default_fee: String,
    pub default_time: String,
    pub default_settlement: String,
    pub note: String,
    pub active: bool,
    pub apply_to_open: bool,
}

fn fields(errors: dienstwerk_core::domain::entry::FieldErrors) -> ApiError {
    ApiError::fields(errors.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

#[tauri::command]
pub fn save_venue(state: State<'_, AppState>, form: VenueFormDto, id: Option<String>) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let f = VenueForm {
            name: form.name,
            full_name: form.full_name,
            municipality: form.municipality,
            default_payer_id: form.default_payer_id,
            new_payer_short: form.new_payer_short,
            new_payer_name: form.new_payer_name,
            default_fee: form.default_fee,
            default_time: form.default_time,
            default_settlement: form.default_settlement,
            note: form.note,
            active: form.active,
            apply_to_open: form.apply_to_open,
        };
        let id = id.filter(|i| !i.is_empty());
        state.with_store(|store| {
            let saved = store.transaction(|tx| -> Result<_, ApiError> {
                places::save_venue(tx, &f, id.as_deref())?.map_err(fields)
            })?;
            let mut notes = vec![Note::new(
                "success",
                if id.is_some() { format!("Ort „{}“ gespeichert.", saved.name) } else { format!("Ort „{}“ angelegt.", saved.name) },
            )];
            if saved.payer_changed {
                notes.push(Note::new(
                    "info",
                    if saved.moved > 0 {
                        format!(
                            "{} offene Dienste wurden dem neuen Zahler zugeordnet; angeforderte und bezahlte behalten ihren Zahler.",
                            saved.moved
                        )
                    } else {
                        "Neue Dienste gehen ab jetzt an den neuen Zahler; bereits erfasste Dienste behalten ihren Zahler.".to_owned()
                    },
                ));
            }
            Ok(notes)
        })
    }))
}

#[tauri::command]
pub fn delete_venue(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let name = store.transaction(|tx| -> Result<String, ApiError> { Ok(places::delete_venue(tx, &id)?) })?;
            Ok(Note::new("success", format!("Ort „{name}“ gelöscht.")))
        })
    }))
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct PayerFormDto {
    pub short_name: String,
    pub name: String,
    pub parent_id: String,
    pub default_fee: String,
    pub note: String,
    pub active: bool,
    pub contact_person: String,
    pub email: String,
    pub phone: String,
    pub address: String,
}

#[tauri::command]
pub fn save_payer(state: State<'_, AppState>, form: PayerFormDto, id: Option<String>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let f = PayerForm {
            short_name: form.short_name,
            name: form.name,
            parent_id: form.parent_id,
            default_fee: form.default_fee,
            note: form.note,
            active: form.active,
            contact_person: form.contact_person,
            email: form.email,
            phone: form.phone,
            address: form.address,
        };
        let id = id.filter(|i| !i.is_empty());
        state.with_store(|store| {
            let short = store.transaction(|tx| -> Result<String, ApiError> {
                places::save_payer(tx, &f, id.as_deref())?.map_err(fields)
            })?;
            Ok(Note::new(
                "success",
                if id.is_some() {
                    format!("Zahler „{short}“ gespeichert.")
                } else {
                    format!("Zahler „{short}“ angelegt.")
                },
            ))
        })
    }))
}

#[tauri::command]
pub fn delete_payer(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let short = store.transaction(|tx| -> Result<String, ApiError> { Ok(places::delete_payer(tx, &id)?) })?;
            Ok(Note::new("success", format!("Zahler „{short}“ gelöscht.")))
        })
    }))
}
