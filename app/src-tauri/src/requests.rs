//! Requests in the window (port of `web/views_requests.py`): list, detail with submit / take back / void /
//! regenerate / open the file, and the way to new forms: select services → preview → generate (or record a
//! request filled out by hand).

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use dienstwerk_core::config;
use dienstwerk_core::domain::form_rules::{self, Exceptions, Mode};
use dienstwerk_core::domain::requests::{self, FormOptions, NameParts};
use dienstwerk_core::domain::{entry, payments, quarters, settings, stats};
use dienstwerk_core::input::parse_date_input;
use dienstwerk_core::model::ServiceView;
use dienstwerk_core::profile;
use dienstwerk_core::types::{Cents, Date, FormType, PaymentMethod, RequestStatus, ServiceStatus, Settlement};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::services::{Choice, LimitDialog, Note, ServiceRow, limit_dialog, request_status_label, row};
use crate::session::AppState;

/// A request in the list.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct RequestRow {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub payer: String,
    pub label: String,
    pub form_label: String,
    /// First month of the period, `YYYY-MM` (for the running count).
    pub period: String,
    /// `draft`, `submitted`, `void`.
    pub status: String,
    pub status_label: String,
    pub submitted_on: String,
    pub count: u32,
    pub total: String,
    pub paid_count: u32,
    /// Services that can still be paid (not deleted, not free of charge), and their sum.
    pub unpaid_count: u32,
    pub unpaid_sum: String,
    pub has_file: bool,
    pub manual: bool,
    /// Made in advance: its time frame hasn't passed yet.
    pub ahead: bool,
    /// Its time frame ends today.
    pub today: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct RequestList {
    pub rows: Vec<RequestRow>,
    /// Services waiting for a request.
    pub open_count: u32,
}

/// How many services of a request can still be paid, and their sum.
fn unpaid(conn: &Connection, id: &str) -> ApiResult<(u32, String)> {
    let services = payments::unpaid_of_request(conn, id)?;
    let sum = Cents(services.iter().map(|(_, fee)| fee.0).sum());
    Ok((u32::try_from(services.len()).unwrap_or(u32::MAX), sum.to_string()))
}

fn status_of(text: &str) -> Option<RequestStatus> {
    RequestStatus::parse(text)
}

/// Requests, newest first; `status` filters (`draft`, `submitted`, `void`).
#[tauri::command]
pub fn list_requests(state: State<'_, AppState>, status: String) -> ApiResult<RequestList> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let filter = status_of(&status);
            let ahead = requests::ahead(&conn, Date::today())?;
            let today = dienstwerk_core::domain::today::requests_today(&conn, Date::today())?;
            let mut stmt = conn.prepare(
                "SELECT r.id, r.number, p.short_name, r.form_type, r.period, r.part, r.parts, r.seq, r.status, r.submitted_on, \
                   r.file_name, r.origin, \
                   (SELECT COUNT(*) FROM request_item i WHERE i.request_id = r.id), \
                   (SELECT COALESCE(SUM(i.amount_cents), 0) FROM request_item i WHERE i.request_id = r.id), \
                   (SELECT COUNT(*) FROM request_item i JOIN service s ON s.id = i.service_id \
                      JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL WHERE i.request_id = r.id) \
                 FROM pay_request r JOIN payer p ON p.id = r.payer_id \
                 WHERE r.deleted_at IS NULL AND (?1 IS NULL OR r.status = ?1) ORDER BY r.number DESC",
            )?;
            let mut rows = stmt
                .query_map([filter.map(RequestStatus::as_str)], |r| {
                    let form_type: FormType = r.get(3)?;
                    let period: String = r.get(4)?;
                    let status: RequestStatus = r.get(8)?;
                    let submitted: Option<Date> = r.get(9)?;
                    let file: Option<String> = r.get(10)?;
                    let origin: String = r.get(11)?;
                    let id: String = r.get(0)?;
                    Ok(RequestRow {
                        ahead: ahead.contains(&id),
                        today: today.contains(&id),
                        id,
                        number: r.get(1)?,
                        payer: r.get(2)?,
                        label: requests::period_label(form_type, &period, r.get(5)?, r.get(6)?, r.get(7)?),
                        form_label: form_rules::form_label(form_type).to_owned(),
                        period: period.clone(),
                        status: status.as_str().to_owned(),
                        status_label: request_status_label(status).to_owned(),
                        submitted_on: submitted.map(|d| d.german()).unwrap_or_default(),
                        count: r.get(12)?,
                        total: r.get::<_, Cents>(13)?.to_string(),
                        paid_count: r.get(14)?,
                        unpaid_count: 0,
                        unpaid_sum: String::new(),
                        has_file: file.is_some(),
                        manual: origin == "manual",
                    })
                })?
                .collect::<rusqlite::Result<Vec<RequestRow>>>()?;
            for row in &mut rows {
                (row.unpaid_count, row.unpaid_sum) = unpaid(&conn, &row.id)?;
            }
            let open_count = conn.query_row("SELECT COUNT(*) FROM v_service WHERE status = 'open'", [], |r| r.get(0))?;
            Ok(RequestList { rows, open_count })
        })
    }))
}

/// A service on a request.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct RequestItem {
    pub service_id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub date: String,
    /// ISO (for the running count).
    pub iso: String,
    pub start_time: String,
    pub venue: String,
    pub note: String,
    pub amount: String,
    pub deleted: bool,
    pub paid_on: String,
    pub paid: bool,
    /// Not held yet.
    pub ahead: bool,
    /// Held today.
    pub today: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct RequestDetail {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub payer: String,
    pub payer_name: String,
    pub label: String,
    pub form_label: String,
    pub status: String,
    pub status_label: String,
    pub submitted_on: String,
    /// Made in advance: its time frame hasn't passed yet.
    pub ahead: bool,
    /// Its time frame ends today.
    pub today: bool,
    pub manual: bool,
    /// Relative file name in the data folder.
    pub file_name: Option<String>,
    /// Absolute path, when the file exists.
    pub file_path: Option<String>,
    pub activity: String,
    pub sign_date: String,
    pub payment_method: String,
    pub items: Vec<RequestItem>,
    pub total: String,
    pub paid_count: u32,
    /// Services that can still be paid (not deleted, not free of charge), and their sum.
    pub unpaid_count: u32,
    pub unpaid_sum: String,
    pub overlaps: Vec<String>,
}

#[tauri::command]
pub fn request_detail(state: State<'_, AppState>, id: String) -> ApiResult<RequestDetail> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let conn = store.read()?;
            detail(&conn, &data_dir, &id)
        })
    }))
}

type StoredRequest = (
    i64,
    String,
    String,
    FormType,
    String,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    RequestStatus,
    Option<Date>,
    String,
    Option<String>,
    Option<String>,
);

fn detail(conn: &Connection, data_dir: &Path, id: &str) -> ApiResult<RequestDetail> {
    let r: StoredRequest = conn
        .query_row(
            "SELECT r.number, p.short_name, p.name, r.form_type, r.period, r.part, r.parts, r.seq, r.status, r.submitted_on, \
               r.origin, r.file_name, r.form_json \
             FROM pay_request r JOIN payer p ON p.id = r.payer_id WHERE r.id = ?1 AND r.deleted_at IS NULL",
            [id],
            |q| {
                Ok((q.get(0)?, q.get(1)?, q.get(2)?, q.get(3)?, q.get(4)?, q.get(5)?, q.get(6)?, q.get(7)?, q.get(8)?, q.get(9)?, q.get(10)?, q.get(11)?, q.get(12)?))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("Diese Anforderung gibt es nicht."))?;
    let mut stmt = conn.prepare(
        "SELECT s.id, s.number, s.date, s.start_time, s.note, s.deleted_at, v.name, i.amount_cents, pm.received_on, pm.id \
         FROM request_item i JOIN service s ON s.id = i.service_id JOIN venue v ON v.id = s.venue_id \
         LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL \
         WHERE i.request_id = ?1 ORDER BY s.date, s.start_time",
    )?;
    let items: Vec<(RequestItem, Cents)> = stmt
        .query_map([id], |q| {
            let date: Date = q.get(2)?;
            let deleted: Option<String> = q.get(5)?;
            let paid_on: Option<Date> = q.get(8)?;
            let payment: Option<String> = q.get(9)?;
            let amount: Cents = q.get(7)?;
            Ok((
                RequestItem {
                    service_id: q.get(0)?,
                    number: q.get(1)?,
                    date: date.german(),
                    iso: date.iso(),
                    start_time: q.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    note: q.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    venue: q.get(6)?,
                    amount: amount.to_string(),
                    deleted: deleted.is_some(),
                    paid_on: paid_on.map(|d| d.german()).unwrap_or_default(),
                    paid: payment.is_some(),
                    ahead: date > Date::today(),
                    today: date == Date::today(),
                },
                amount,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let options = r.12.as_deref().map(|j| FormOptions::from_json(Some(j), Date::today()));
    let file_path =
        r.11.as_ref()
            .map(|f| data_dir.join(f))
            .filter(|p| p.exists())
            .map(|p| p.display().to_string());
    let overlaps = form_rules::overlaps(conn)?
        .into_iter()
        .filter(|o| o.a.request_id == id || o.b.request_id == id)
        .map(|o| o.text())
        .collect();
    let (unpaid_count, unpaid_sum) = unpaid(conn, id)?;
    Ok(RequestDetail {
        unpaid_count,
        unpaid_sum,
        id: id.to_owned(),
        number: r.0,
        payer: r.1,
        payer_name: r.2,
        label: requests::period_label(r.3, &r.4, r.5, r.6, r.7),
        form_label: form_rules::form_label(r.3).to_owned(),
        status: r.8.as_str().to_owned(),
        status_label: request_status_label(r.8).to_owned(),
        submitted_on: r.9.map(|d| d.german()).unwrap_or_default(),
        ahead: requests::ahead(conn, Date::today())?.contains(id),
        today: dienstwerk_core::domain::today::requests_today(conn, Date::today())?.contains(id),
        manual: r.10 == "manual",
        file_name: r.11,
        file_path,
        activity: options.as_ref().map(|o| o.activity.clone()).unwrap_or_default(),
        sign_date: options.as_ref().map(|o| o.sign_date.german()).unwrap_or_default(),
        payment_method: options
            .map(|o| method_label(o.payment_method).to_owned())
            .unwrap_or_default(),
        total: Cents(items.iter().map(|(_, c)| c.0).sum()).to_string(),
        paid_count: u32::try_from(items.iter().filter(|(i, _)| i.paid).count()).unwrap_or(u32::MAX),
        items: items.into_iter().map(|(i, _)| i).collect(),
        overlaps,
    })
}

fn method_label(m: PaymentMethod) -> &'static str {
    payments::method_label(m)
}

/// Mark a request as handed in (`date` empty = today).
#[tauri::command]
pub fn submit_request(state: State<'_, AppState>, id: String, date: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let date = if date.trim().is_empty() {
            Date::today()
        } else {
            parse_date_input(&date, Date::today())?
        };
        state.with_store(|store| {
            let number = store.transaction(|tx| -> Result<i64, ApiError> {
                requests::submit(tx, &id, date)?;
                Ok(tx.query_row("SELECT number FROM pay_request WHERE id = ?1", [&id], |r| r.get(0))?)
            })?;
            Ok(Note::new(
                "success",
                format!("Anforderung Nr. {number} als eingereicht markiert ({}).", date.german()),
            ))
        })
    }))
}

#[tauri::command]
pub fn unsubmit_request(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let number = store.transaction(|tx| -> Result<i64, ApiError> {
                requests::unsubmit(tx, &id)?;
                Ok(tx.query_row("SELECT number FROM pay_request WHERE id = ?1", [&id], |r| r.get(0))?)
            })?;
            Ok(Note::new(
                "info",
                format!("Anforderung Nr. {number} ist wieder ein Entwurf."),
            ))
        })
    }))
}

#[tauri::command]
pub fn void_request(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let number = store.transaction(|tx| -> Result<i64, ApiError> {
                requests::void(tx, &id)?;
                Ok(tx.query_row("SELECT number FROM pay_request WHERE id = ?1", [&id], |r| r.get(0))?)
            })?;
            Ok(Note::new(
                "info",
                format!(
                    "Anforderung Nr. {number} verworfen – ihre Dienste sind wieder offen. Die Datei bleibt erhalten."
                ),
            ))
        })
    }))
}

fn load_profile() -> ApiResult<profile::Profile> {
    Ok(profile::load(&config::profile_path()?)?)
}

fn require_profile(p: &profile::Profile, method: PaymentMethod) -> ApiResult<()> {
    let missing = p.missing_fields(Some(method));
    if missing.is_empty() {
        Ok(())
    } else {
        Err(ApiError::with_code(
            format!("Persönliche Daten unvollständig: {}.", missing.join(", ")),
            "profile_incomplete",
        ))
    }
}

/// Create the file of a request again (e.g. when it got lost).
#[tauri::command]
pub fn regenerate_request(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let p = load_profile()?;
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let (json, form_type): (Option<String>, FormType) = store.read()?.query_row(
                "SELECT form_json, form_type FROM pay_request WHERE id = ?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            crate::templates::require(&data_dir, [form_type])?;
            let options = FormOptions::from_json(json.as_deref(), Date::today());
            require_profile(&p, options.payment_method)?;
            let rel = store.transaction(|tx| -> Result<String, ApiError> {
                Ok(requests::regenerate(tx, &id, &p, &data_dir, None, Date::today())?)
            })?;
            let name = Path::new(&rel)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(rel);
            Ok(Note::new("success", format!("Datei neu erzeugt: {name}")))
        })
    }))
}

// ---------------------------------------------------------------- new requests

fn german(date: Option<Date>) -> String {
    date.map(|d| d.german()).unwrap_or_default()
}

/// What the selection page shows.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct SelectionQuery {
    /// Also requested and draft services (emergency).
    pub emergency: bool,
    /// Also time frames that haven't passed yet.
    pub advance: bool,
    pub payer_id: String,
    pub year: String,
    /// `2026-Q1`.
    pub quarter: String,
    /// `auto`, `month`, `quarter`, `twoday`.
    pub mode: String,
    /// Only these services (chosen in the services list); empty = all.
    pub service_ids: Vec<String>,
}

fn mode_of(text: &str) -> Mode {
    Mode::parse(text).unwrap_or(Mode::Auto)
}

/// Services of one future form in the selection.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SelectionGroup {
    pub payer: String,
    pub label: String,
    pub form_label: String,
    pub form_type: String,
    pub rows: Vec<ServiceRow>,
    pub warnings: Vec<String>,
    /// In advance: the day from which the form would be possible regularly (empty: it is).
    pub available_on: String,
    /// Ticked at first – not for quarters that haven't even begun.
    pub preselect: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct BlockedService {
    pub row: ServiceRow,
    pub reason: String,
    /// Only too early: possible with the option "in advance".
    pub early: bool,
}

/// The defaults of the form options.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FormOptionsDto {
    pub activity: String,
    /// TT.MM.JJJJ.
    pub sign_date: String,
    /// `transfer` or `cash`.
    pub payment_method: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Selection {
    pub groups: Vec<SelectionGroup>,
    pub blocked: Vec<BlockedService>,
    pub payers: Vec<Choice>,
    pub years: Vec<String>,
    pub options: FormOptionsDto,
    /// Personal data still missing for the form.
    pub missing: Vec<String>,
    pub quarter_label: Option<String>,
    /// Chosen in the services list but not on a form at all (paid, cash, 0 €, already requested …).
    pub excluded: Vec<BlockedService>,
}

/// Services chosen in the list that can't go on a form at all, with the reason.
fn not_selectable(conn: &Connection, ids: &[String], selectable: &[ServiceView]) -> ApiResult<Vec<BlockedService>> {
    let mut out = Vec::new();
    for id in ids.iter().filter(|id| !selectable.iter().any(|r| &r.id == *id)) {
        let found = conn
            .query_row("SELECT * FROM v_service WHERE id = ?1", [id], ServiceView::from_row)
            .optional()?;
        let Some(s) = found else { continue };
        let reason = if s.settlement == Settlement::Cash {
            "wird bar ohne Formular bezahlt"
        } else if s.fee == Cents::ZERO {
            "Betrag 0 € – wird nicht angefordert"
        } else {
            match s.status {
                ServiceStatus::Paid => "bereits bezahlt",
                ServiceStatus::Requested => "bereits angefordert (für einen Ersatz: Notfall-Option)",
                ServiceStatus::Draft => "bereits in einem Formularentwurf (für einen Ersatz: Notfall-Option)",
                _ => "passt nicht zu den gewählten Filtern",
            }
        };
        out.push(BlockedService {
            row: row(&s),
            reason: reason.to_owned(),
            early: false,
        });
    }
    out.sort_by_key(|b| (b.row.date.clone(), b.row.number));
    Ok(out)
}

/// The selectable services by future form, and those that can't be requested (yet).
fn selection_groups(
    conn: &Connection,
    rows: &[ServiceView],
    query: &SelectionQuery,
) -> ApiResult<(Vec<SelectionGroup>, Vec<BlockedService>)> {
    let today = Date::today();
    let exceptions = Exceptions {
        emergency: query.emergency,
        advance: query.advance,
    };
    let choices = requests::plan(conn, rows, mode_of(&query.mode), exceptions, today)?;
    let running = quarters::quarter_of(today);
    let mut groups: BTreeMap<(String, String, String), (SelectionGroup, Option<Date>)> = BTreeMap::new();
    let mut blocked = Vec::new();
    for r in rows {
        let Some(choice) = choices.get(&r.id) else { continue };
        if let Some(reason) = &choice.blocked {
            blocked.push(BlockedService {
                row: row(r),
                reason: reason.clone(),
                early: choice.available_on.is_some() && !query.advance,
            });
            continue;
        }
        let key = (
            r.payer_short.clone(),
            choice.period.clone(),
            choice.form_type.as_str().to_owned(),
        );
        let (group, available_on) = groups.entry(key).or_insert_with(|| {
            let group = SelectionGroup {
                payer: r.payer_short.clone(),
                label: requests::period_label(choice.form_type, &choice.period, None, None, None),
                form_label: form_rules::form_label(choice.form_type).to_owned(),
                form_type: choice.form_type.as_str().to_owned(),
                rows: Vec::new(),
                warnings: Vec::new(),
                available_on: String::new(),
                preselect: quarters::quarter_of(r.date) <= running,
            };
            (group, None)
        });
        group.rows.push(row(r));
        *available_on = (*available_on).max(choice.available_on);
        if let Some(w) = &choice.warning
            && !group.warnings.contains(w)
        {
            group.warnings.push(w.clone());
        }
    }
    let groups = groups
        .into_values()
        .map(|(group, available_on)| SelectionGroup {
            available_on: german(available_on),
            ..group
        })
        .collect();
    Ok((groups, blocked))
}

#[tauri::command]
pub fn request_selection(state: State<'_, AppState>, query: SelectionQuery) -> ApiResult<Selection> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let p = load_profile()?;
        state.with_store(|store| {
            let conn = store.read()?;
            let quarter = quarters::parse_quarter_key(query.quarter.trim());
            let payer = Some(query.payer_id.trim()).filter(|s| !s.is_empty());
            let mut rows =
                requests::selectable(&conn, query.emergency, payer, query.year.trim().parse().ok(), quarter)?;
            let excluded = if query.service_ids.is_empty() {
                Vec::new()
            } else {
                rows.retain(|r| query.service_ids.contains(&r.id));
                not_selectable(&conn, &query.service_ids, &rows)?
            };
            let (groups, blocked) = selection_groups(&conn, &rows, &query)?;
            let mut stmt =
                conn.prepare("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name")?;
            let payers = stmt
                .query_map([], |r| {
                    Ok(Choice {
                        id: r.get(0)?,
                        label: r.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let method = p.payment_method;
            Ok(Selection {
                groups,
                blocked,
                payers,
                years: stats::years(&conn)?,
                options: FormOptionsDto {
                    activity: settings::get_str(&conn, "form.activity")?,
                    sign_date: Date::today().german(),
                    payment_method: method.as_str().to_owned(),
                },
                missing: p.missing_fields(Some(method)).into_iter().map(str::to_owned).collect(),
                quarter_label: quarter.map(|(y, q)| quarters::quarter_label(y, q)),
                excluded,
            })
        })
    }))
}

/// Selected services and options for preview and generation.
#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export)]
pub struct NewRequests {
    pub service_ids: Vec<String>,
    pub emergency: bool,
    pub advance: bool,
    pub mode: String,
    pub options: FormOptionsDto,
}

impl NewRequests {
    fn exceptions(&self) -> Exceptions {
        Exceptions {
            emergency: self.emergency,
            advance: self.advance,
        }
    }
}

fn options_of(o: &FormOptionsDto) -> ApiResult<FormOptions> {
    let mut errors = BTreeMap::new();
    let sign_date = if o.sign_date.trim().is_empty() {
        Date::today()
    } else {
        match parse_date_input(&o.sign_date, Date::today()) {
            Ok(d) => d,
            Err(e) => {
                errors.insert("sign_date".to_owned(), e.to_string());
                Date::today()
            }
        }
    };
    let method = match o.payment_method.as_str() {
        "cash" => PaymentMethod::Cash,
        "transfer" | "" => PaymentMethod::Transfer,
        _ => {
            errors.insert(
                "payment_method".to_owned(),
                "Bitte Überweisung oder bar wählen.".to_owned(),
            );
            PaymentMethod::Transfer
        }
    };
    if !errors.is_empty() {
        return Err(ApiError::fields(errors));
    }
    Ok(FormOptions {
        activity: o.activity.trim().chars().take(200).collect(),
        sign_date,
        payment_method: method,
    })
}

/// One form of the preview.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PreviewForm {
    pub payer: String,
    pub label: String,
    pub form_label: String,
    pub file_name: String,
    pub total: String,
    pub rows: Vec<ServiceRow>,
    pub warnings: Vec<String>,
    /// In advance: the day from which the form would be possible regularly (empty: it is).
    pub available_on: String,
    /// Daily-limit problems to resolve before generating.
    pub problems: Vec<LimitDialog>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Preview {
    pub forms: Vec<PreviewForm>,
    pub missing: Vec<String>,
    /// Form templates needed but not added yet (names).
    pub missing_templates: Vec<String>,
    pub has_problems: bool,
}

#[tauri::command]
pub fn request_preview(state: State<'_, AppState>, req: NewRequests) -> ApiResult<Preview> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let options = options_of(&req.options)?;
        let p = load_profile()?;
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let conn = store.read()?;
            let groups = requests::build_groups(
                &conn,
                &req.service_ids,
                req.exceptions(),
                mode_of(&req.mode),
                Date::today(),
            )?;
            let person = NameParts {
                surname: &p.surname,
                given_name: &p.given_name,
            };
            let mut reserved = BTreeSet::new();
            let mut forms = Vec::new();
            for g in &groups {
                let name = requests::file_name(&conn, &person, g, &data_dir, &reserved)?;
                reserved.insert(name.clone());
                forms.push(PreviewForm {
                    payer: g.payer_short.clone(),
                    label: g.label(),
                    form_label: g.form_label().to_owned(),
                    file_name: Path::new(&name)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(name),
                    total: g.total().to_string(),
                    rows: g.services.iter().map(row).collect(),
                    warnings: g.warnings.clone(),
                    available_on: german(
                        form_rules::available_from(g.form_type, &g.period, &g.dates()).filter(|d| *d > Date::today()),
                    ),
                    problems: g.problems.iter().map(limit_dialog).collect(),
                });
            }
            Ok(Preview {
                missing_templates: crate::templates::missing(&data_dir, groups.iter().map(|g| g.form_type))?,
                has_problems: forms.iter().any(|f| !f.problems.is_empty()),
                forms,
                missing: p
                    .missing_fields(Some(options.payment_method))
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            })
        })
    }))
}

/// A generated form.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CreatedForm {
    pub request_id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub file_name: String,
    pub path: String,
    pub payer_id: String,
    pub payer_short: String,
}

#[tauri::command]
pub fn generate_requests(state: State<'_, AppState>, req: NewRequests) -> ApiResult<Vec<CreatedForm>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let options = options_of(&req.options)?;
        let p = load_profile()?;
        require_profile(&p, options.payment_method)?;
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let created = store.transaction(|tx| -> Result<_, ApiError> {
                let groups = requests::build_groups(
                    tx,
                    &req.service_ids,
                    req.exceptions(),
                    mode_of(&req.mode),
                    Date::today(),
                )?;
                crate::templates::require(&data_dir, groups.iter().map(|g| g.form_type))?;
                Ok(requests::create_requests(tx, &groups, &p, &options, &data_dir)?)
            })?;
            Ok(created
                .into_iter()
                .map(|c| CreatedForm {
                    path: data_dir.join(&c.file_name).display().to_string(),
                    file_name: Path::new(&c.file_name)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    request_id: c.request_id,
                    number: c.number,
                    payer_id: c.group.payer_id,
                    payer_short: c.group.payer_short,
                })
                .collect())
        })
    }))
}

/// Record the services as requested on paper filled out by hand (no file).
#[tauri::command]
pub fn mark_manual(state: State<'_, AppState>, req: NewRequests) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let date = options_of(&req.options)?.sign_date;
        state.with_store(|store| {
            let count = store.transaction(|tx| -> Result<usize, ApiError> {
                Ok(requests::mark_manual(
                    tx,
                    &req.service_ids,
                    date,
                    req.exceptions(),
                    mode_of(&req.mode),
                    Date::today(),
                )?)
            })?;
            Ok(Note::new(
                "success",
                format!(
                    "{} Dienste als angefordert markiert ({count} Anforderung(en), ohne Datei).",
                    req.service_ids.len()
                ),
            ))
        })
    }))
}

/// Resolve a daily-limit problem (preview, overview): `shift:<id>`, `cash:<id>`, `reduce:<id>`.
#[tauri::command]
pub fn resolve_day_limit(
    state: State<'_, AppState>,
    date: String,
    payer_id: Option<String>,
    action: String,
) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let date = Date::parse_iso(&date).ok_or_else(|| ApiError::new("Ungültiges Datum."))?;
        state.with_store(|store| {
            let (kind, text) = store.transaction(|tx| -> Result<_, ApiError> {
                Ok(entry::resolve_day_limit(tx, date, payer_id.as_deref(), &action)?)
            })?;
            Ok(Note::new(
                if kind == entry::NoteKind::Warning {
                    "warning"
                } else {
                    "success"
                },
                text,
            ))
        })
    }))
}
