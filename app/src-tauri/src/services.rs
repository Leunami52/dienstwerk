//! Services in the window (ROADMAP.md C4): list with filters and sums, quick entry with live warnings, editing,
//! the daily-limit decision, trash, "paid today". The rules live in `core::domain::entry`.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use dienstwerk_core::domain::entry::{
    self, Filter, LimitAction, NoteKind, Parsed, ServiceForm, Sort, StatusFilter, When,
};
use dienstwerk_core::domain::rules::{DayLimitAdvice, PENDING, day_label};
use dienstwerk_core::domain::services::{self, status_label};
use dienstwerk_core::domain::{payments, rules, stats};
use dienstwerk_core::model::ServiceView;

use dienstwerk_core::types::{Cents, Date, PaymentMethod, ServiceStatus, Settlement};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::session::AppState;

/// `2000` → `20,00` (for input fields).
pub fn amount_input(c: Cents) -> String {
    format!("{},{:02}", c.0 / 100, c.0.rem_euclid(100))
}

/// A note shown after an action (`info`, `success`, `warning`, `error`).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Note {
    pub kind: String,
    pub text: String,
}

impl Note {
    pub fn new(kind: &str, text: impl Into<String>) -> Note {
        Note {
            kind: kind.to_owned(),
            text: text.into(),
        }
    }
}

fn note(kind: NoteKind, text: String) -> Note {
    Note::new(if kind == NoteKind::Warning { "warning" } else { "info" }, text)
}

/// The entry form (all fields text, as typed).
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceFormDto {
    pub date: String,
    pub start_time: String,
    pub venue_id: String,
    pub payer_id: String,
    pub fee: String,
    pub note: String,
    pub settlement: String,
    pub number: String,
    pub change_number: bool,
}

impl From<ServiceFormDto> for ServiceForm {
    fn from(f: ServiceFormDto) -> Self {
        ServiceForm {
            date: f.date,
            start_time: f.start_time,
            venue_id: f.venue_id,
            payer_id: f.payer_id,
            fee: f.fee,
            note: f.note,
            settlement: f.settlement,
            number: f.number,
            change_number: f.change_number,
        }
    }
}

/// A venue in the entry form, with its defaults.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct VenueOption {
    pub id: String,
    pub name: String,
    pub payer_id: String,
    pub payer_short: String,
    pub fee: String,
    pub time: String,
    pub settlement: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// What the entry form needs: venues with defaults, payers, pre-filled values.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct EntryContext {
    pub venues: Vec<VenueOption>,
    pub payers: Vec<Choice>,
    pub defaults: ServiceFormDto,
    #[ts(type = "number")]
    pub next_number: i64,
}

fn venue_options(conn: &Connection, include: Option<&str>) -> ApiResult<Vec<VenueOption>> {
    Ok(services::venue_entry_data(conn, include)?
        .into_iter()
        .map(|v| VenueOption {
            id: v.id,
            name: v.name,
            payer_id: v.payer_id,
            payer_short: v.payer_short,
            fee: amount_input(v.fee),
            time: v.time.map(|t| t.text()).unwrap_or_default(),
            settlement: v.settlement.as_str().to_owned(),
            active: v.active,
        })
        .collect())
}

fn payer_options(conn: &Connection, include: Option<&str>) -> ApiResult<Vec<Choice>> {
    let mut stmt = conn.prepare(
        "SELECT id, short_name FROM payer WHERE deleted_at IS NULL AND (active = 1 OR id = ?1) ORDER BY short_name",
    )?;
    let rows = stmt
        .query_map([include], |r| {
            Ok(Choice {
                id: r.get(0)?,
                label: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Pre-filled entry form: the given (or the last used) venue with its defaults, the given date or today.
#[tauri::command]
pub fn entry_context(
    state: State<'_, AppState>,
    venue_id: Option<String>,
    date: Option<String>,
) -> ApiResult<EntryContext> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let venues = venue_options(&conn, None)?;
            let wanted = venue_id.or(services::last_used_venue_id(&conn)?);
            let venue = wanted
                .as_ref()
                .and_then(|w| venues.iter().find(|v| v.id == *w))
                .or(venues.first());
            let date = date.as_deref().and_then(Date::parse_iso).unwrap_or_else(Date::today);
            let defaults = ServiceFormDto {
                date: date.german(),
                start_time: venue.map(|v| v.time.clone()).unwrap_or_default(),
                venue_id: venue.map(|v| v.id.clone()).unwrap_or_default(),
                payer_id: venue.map(|v| v.payer_id.clone()).unwrap_or_default(),
                fee: venue.map(|v| v.fee.clone()).unwrap_or_default(),
                settlement: venue.map_or_else(|| "form".to_owned(), |v| v.settlement.clone()),
                ..ServiceFormDto::default()
            };
            Ok(EntryContext {
                payers: payer_options(&conn, None)?,
                next_number: dienstwerk_core::domain::repo::next_number(&conn, "service")?,
                venues,
                defaults,
            })
        })
    }))
}

// ---------------------------------------------------------------- list

/// Filters of the list (empty = all).
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct ServiceFilter {
    pub year: String,
    pub month: String,
    pub venue_id: String,
    pub payer_id: String,
    /// `unbezahlt`, `offen`, `entwurf`, `angefordert`, `bezahlt`, `erledigt`.
    pub status: String,
    /// Compared with today: `voraus`, `heute`, `eingetreten` (entered in advance, its day has come).
    #[serde(default)]
    pub when: String,
    /// `form` or `cash`.
    pub settlement: String,
    /// ISO date.
    pub date: String,
    pub search: String,
    /// `neu` (default), `alt`, `datum`, `datum_auf`.
    pub sort: String,
}

impl ServiceFilter {
    fn to_core(&self) -> Filter {
        let text = |s: &str| Some(s.trim().to_owned()).filter(|v| !v.is_empty());
        Filter {
            year: self.year.trim().parse().ok(),
            month: self.month.trim().parse().ok().filter(|m| (1..=12).contains(m)),
            venue_id: text(&self.venue_id),
            payer_id: text(&self.payer_id),
            status: match self.status.as_str() {
                "unbezahlt" => Some(StatusFilter::Unpaid),
                "offen" => Some(StatusFilter::Only(ServiceStatus::Open)),
                "entwurf" => Some(StatusFilter::Only(ServiceStatus::Draft)),
                "angefordert" => Some(StatusFilter::Only(ServiceStatus::Requested)),
                "bezahlt" => Some(StatusFilter::Only(ServiceStatus::Paid)),
                "erledigt" => Some(StatusFilter::Only(ServiceStatus::Settled)),
                _ => None,
            },
            when: match self.when.as_str() {
                "voraus" => Some(When::Ahead(Date::today())),
                "heute" => Some(When::Today(Date::today())),
                "eingetreten" => Some(When::Arrived(Date::today())),
                _ => None,
            },
            settlement: Settlement::parse(self.settlement.trim()),
            date: Date::parse_iso(self.date.trim()),
            search: text(&self.search),
            sort: match self.sort.as_str() {
                "alt" => Sort::Oldest,
                "datum" => Sort::DateDesc,
                "datum_auf" => Sort::DateAsc,
                _ => Sort::Newest,
            },
        }
    }
}

/// A service in the list.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct ServiceRow {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    /// ISO.
    pub date: String,
    /// "So 20.04.2025".
    pub date_label: String,
    pub start_time: String,
    pub venue: String,
    pub payer: String,
    pub fee: String,
    #[ts(type = "number")]
    pub fee_cents: i64,
    pub note: String,
    pub cash: bool,
    /// `open`, `draft`, `requested`, `paid`, `settled`.
    pub status: String,
    pub status_label: String,
    pub request_id: Option<String>,
    #[ts(type = "number | null")]
    pub request_number: Option<i64>,
    /// The current request is still a draft.
    pub request_draft: bool,
    pub requested_on: String,
    pub payment_id: Option<String>,
    pub paid_on: String,
    /// Not held yet.
    pub ahead: bool,
    /// Recorded as paid, but the payment is still to come.
    pub payment_ahead: bool,
    /// Held today.
    pub today: bool,
    /// Entered on an earlier day than it was held.
    pub entered_ahead: bool,
}

pub fn row(r: &ServiceView) -> ServiceRow {
    let weekday: String = rules::weekday_name(r.date).chars().take(2).collect();
    let today = Date::today();
    ServiceRow {
        ahead: r.date > today,
        today: r.date == today,
        entered_ahead: dienstwerk_core::domain::today::entered_ahead(&r.created_at, r.date),
        payment_ahead: r.paid_on.is_some_and(|d| d > today),
        id: r.id.clone(),
        number: r.number,
        date: r.date.iso(),
        date_label: format!("{weekday} {}", r.date.german()),
        start_time: r.start_time.map(|t| t.text()).unwrap_or_default(),
        venue: r.venue_name.clone(),
        payer: r.payer_short.clone(),
        fee: r.fee.to_string(),
        fee_cents: r.fee.0,
        note: r.note.clone().unwrap_or_default(),
        cash: r.settlement == Settlement::Cash,
        status: r.status.as_str().to_owned(),
        status_label: status_label(r.status).to_owned(),
        request_id: r.request_id.clone(),
        request_number: r.request_number,
        request_draft: r.request_status == Some(dienstwerk_core::types::RequestStatus::Draft),
        payment_id: r.payment_id.clone(),
        requested_on: r.requested_on.map(|d| d.german()).unwrap_or_default(),
        paid_on: r.paid_on.map(|d| d.german()).unwrap_or_default(),
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ServiceList {
    pub rows: Vec<ServiceRow>,
    pub count: usize,
    pub sum: String,
    pub open: String,
    pub requested: String,
    pub paid: String,
    pub years: Vec<String>,
    pub venues: Vec<Choice>,
    pub payers: Vec<Choice>,
    /// No venue exists yet (the page then explains how to start).
    pub no_venues: bool,
}

#[tauri::command]
pub fn list_services(state: State<'_, AppState>, filter: ServiceFilter) -> ApiResult<ServiceList> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let (rows, totals) = entry::list(&conn, &filter.to_core())?;
            let options = |sql: &str| -> ApiResult<Vec<Choice>> {
                let mut stmt = conn.prepare(sql)?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok(Choice {
                            id: r.get(0)?,
                            label: r.get(1)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(rows)
            };
            let venues = options("SELECT id, name FROM venue WHERE deleted_at IS NULL ORDER BY name")?;
            Ok(ServiceList {
                rows: rows.iter().map(row).collect(),
                count: totals.count,
                sum: totals.sum.to_string(),
                open: totals.open.to_string(),
                requested: totals.requested.to_string(),
                paid: totals.paid.to_string(),
                years: stats::years(&conn)?,
                no_venues: venues.is_empty(),
                venues,
                payers: options("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name")?,
            })
        })
    }))
}

/// The filtered list as CSV (same columns as `services.csv`, so it can be imported again).
#[tauri::command]
pub fn export_services_csv(state: State<'_, AppState>, filter: ServiceFilter, path: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let (text, count) = state.with_store(|store| {
            let conn = store.read()?;
            let (rows, totals) = entry::list(&conn, &filter.to_core())?;
            Ok((dienstwerk_core::io::csv_export::services_csv_of(rows)?, totals.count))
        })?;
        let mut path = std::path::PathBuf::from(path);
        if path.extension().is_none() {
            path.set_extension("csv");
        }
        std::fs::write(&path, text)
            .map_err(|e| ApiError::new(format!("{} lässt sich nicht schreiben: {e}", path.display())))?;
        Ok(Note::new(
            "success",
            format!(
                "{count} Dienst{} exportiert: {}",
                if count == 1 { "" } else { "e" },
                path.display()
            ),
        ))
    }))
}

// ---------------------------------------------------------------- checking and saving

fn field_errors(errors: entry::FieldErrors) -> ApiError {
    ApiError::fields(errors.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn parsed(conn: &Connection, form: ServiceFormDto, service_id: Option<&str>) -> ApiResult<Parsed> {
    entry::parse_form(conn, &form.into(), service_id, Date::today())?.map_err(field_errors)
}

/// Live warnings while typing (none while the form has errors).
#[tauri::command]
pub fn check_service(
    state: State<'_, AppState>,
    form: ServiceFormDto,
    service_id: Option<String>,
) -> ApiResult<Vec<String>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let id = service_id.as_deref();
            match entry::parse_form(&conn, &form.into(), id, Date::today())? {
                Ok(p) => Ok(entry::warnings(&conn, &p, id, Date::today())?),
                Err(_) => Ok(Vec::new()),
            }
        })
    }))
}

/// A service of the daily-limit dialog.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LimitService {
    pub key: String,
    #[ts(type = "number | null")]
    pub number: Option<i64>,
    pub start_time: String,
    pub venue: String,
    pub note: String,
    pub fee: String,
    pub pending: bool,
    pub label: String,
}

/// The daily-limit decision (port of `day_limit.html`).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LimitDialog {
    pub date: String,
    pub date_label: String,
    pub previous_label: String,
    pub total: String,
    pub limit: String,
    pub shortfall: String,
    pub reduced_fee: String,
    pub services: Vec<LimitService>,
    /// Services that can move to the previous day (the recommended one first).
    pub options: Vec<LimitService>,
    /// The service being saved may be settled in cash instead.
    pub cash_possible: bool,
    pub payer_id: Option<String>,
}

pub fn limit_dialog(advice: &DayLimitAdvice) -> LimitDialog {
    let item = |s: &rules::DayService| LimitService {
        key: s.key.clone(),
        number: s.number,
        start_time: s.start_time.map(|t| t.text()).unwrap_or_default(),
        venue: s.venue.clone(),
        note: s.note.clone().unwrap_or_default(),
        fee: s.fee.to_string(),
        pending: s.key == PENDING,
        label: s.label(),
    };
    LimitDialog {
        date: advice.date.iso(),
        date_label: day_label(advice.date),
        previous_label: advice.previous_date().map(day_label).unwrap_or_default(),
        total: advice.total().to_string(),
        limit: advice.limit.to_string(),
        shortfall: advice.shortfall().to_string(),
        reduced_fee: advice.reduced_fee(PENDING).to_string(),
        services: advice.services.iter().map(item).collect(),
        options: advice.options.iter().map(item).collect(),
        cash_possible: advice
            .services
            .iter()
            .any(|s| s.key == PENDING && s.status == ServiceStatus::Open),
        payer_id: advice.payer_id.clone(),
    }
}

/// Result of saving: saved, or the daily limit needs a decision first.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SaveResult {
    pub saved: Option<SavedService>,
    pub limit: Option<LimitDialog>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SavedService {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    /// ISO date (after a possible move).
    pub date: String,
    pub venue_id: String,
    pub notes: Vec<Note>,
}

/// Save a new (`service_id` empty) or edited service. `action`: the daily-limit decision (`reduce`, `cash`,
/// `shift:<key>`) when the dialog was shown.
#[tauri::command]
pub fn save_service(
    state: State<'_, AppState>,
    form: ServiceFormDto,
    service_id: Option<String>,
    action: Option<String>,
) -> ApiResult<SaveResult> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let id = service_id.as_deref().filter(|s| !s.is_empty());
            let action = action.as_deref().and_then(LimitAction::parse);
            let (p, before) = {
                let conn = store.read()?;
                if let Some(id) = id {
                    let deleted: Option<String> =
                        conn.query_row("SELECT deleted_at FROM service WHERE id = ?1", [id], |r| r.get(0))?;
                    if deleted.is_some() {
                        return Err(ApiError::new("Gelöschte Dienste zuerst wiederherstellen."));
                    }
                }
                let p = parsed(&conn, form, id)?;
                if action.is_none() {
                    let number = id.map(|i| conn.query_row("SELECT number FROM service WHERE id = ?1", [i], |r| r.get(0)))
                        .transpose()?;
                    if let Some(advice) = entry::limit_check(&conn, &p, id, p.number.or(number))? {
                        return Ok(SaveResult { saved: None, limit: Some(limit_dialog(&advice)) });
                    }
                }
                let before = match id {
                    Some(i) => Some(conn.query_row(
                        "SELECT s.fee_cents, s.date, s.settlement, v.status FROM service s JOIN v_service v ON v.id = s.id WHERE s.id = ?1",
                        [i],
                        |r| Ok((r.get::<_, Cents>(0)?, r.get::<_, Date>(1)?, r.get::<_, Settlement>(2)?, r.get::<_, ServiceStatus>(3)?)),
                    )?),
                    None => None,
                };
                (p, before)
            };
            let venue_id = p.venue_id.clone();
            let saved = store.transaction(|tx| -> Result<entry::Saved, ApiError> { Ok(entry::save(tx, p.clone(), id, action.as_ref())?) })?;
            let mut notes = vec![Note::new("success", format!("Dienst Nr. {} gespeichert ({}).", saved.number, day_label(saved.date)))];
            notes.extend(saved.notes.iter().map(|(k, t)| note(*k, t.clone())));
            if let Some((fee, date, settlement, status)) = before {
                let what = match status {
                    ServiceStatus::Draft => Some("in einem Formularentwurf"),
                    ServiceStatus::Requested => Some("bereits angefordert"),
                    ServiceStatus::Paid => Some("bereits bezahlt"),
                    _ => None,
                };
                if let Some(what) = what
                    && (p.fee != fee || saved.date != date || p.settlement != settlement)
                {
                    notes.push(Note::new(
                        "warning",
                        format!("Nr. {} ist {what} – Formular bzw. Zahlung ändern sich dadurch nicht.", saved.number),
                    ));
                }
            }
            let conn = store.read()?;
            let after = Parsed { date: saved.date, ..p };
            for w in entry::warnings(&conn, &after, Some(&saved.id), Date::today())? {
                notes.push(Note::new("warning", w));
            }
            Ok(SaveResult {
                saved: Some(SavedService { id: saved.id, number: saved.number, date: saved.date.iso(), venue_id, notes }),
                limit: None,
            })
        })
    }))
}

/// The days of a series: from `first` every `weeks` weeks up to and including `until`.
fn series_days(first: Date, until: Date, weeks: u8) -> ApiResult<Vec<Date>> {
    const MOST: usize = 120;
    if !(1..=8).contains(&weeks) {
        return Err(ApiError::fields(
            [("series_weeks".to_owned(), "1 bis 8 Wochen.".to_owned())].into(),
        ));
    }
    if until < first {
        return Err(ApiError::fields(
            [("series_until".to_owned(), "Liegt vor dem ersten Dienst.".to_owned())].into(),
        ));
    }
    let mut days = vec![first];
    while let Some(next) = days.last().and_then(|d| d.add_days(7 * i32::from(weeks)))
        && next <= until
    {
        if days.len() == MOST {
            return Err(ApiError::fields(
                [(
                    "series_until".to_owned(),
                    format!("Höchstens {MOST} Dienste auf einmal."),
                )]
                .into(),
            ));
        }
        days.push(next);
    }
    Ok(days)
}

/// Save a series: the service of the form on its date and every `weeks` weeks after it until `until`
/// (TT.MM.JJJJ), in one step (one undo). The daily limit is not asked about here – days over it are reported.
#[tauri::command]
pub fn save_series(state: State<'_, AppState>, form: ServiceFormDto, until: String, weeks: u8) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let (p, days) = {
                let conn = store.read()?;
                let mut form = form;
                form.number = String::new();
                form.change_number = false;
                let p = parsed(&conn, form, None)?;
                let until = dienstwerk_core::input::parse_date_input(&until, Date::today())
                    .map_err(|e| ApiError::fields([("series_until".to_owned(), e.to_string())].into()))?;
                let days = series_days(p.date, until, weeks)?;
                (p, days)
            };
            let saved = store.transaction(|tx| -> Result<Vec<entry::Saved>, ApiError> {
                days.iter()
                    .map(|d| {
                        Ok(entry::save(
                            tx,
                            Parsed {
                                date: *d,
                                number: None,
                                ..p.clone()
                            },
                            None,
                            None,
                        )?)
                    })
                    .collect()
            })?;
            let numbers: Vec<String> = saved.iter().map(|s| s.number.to_string()).collect();
            let mut notes = vec![Note::new(
                "success",
                format!(
                    "{} Dienste gespeichert ({} bis {}): Nr. {}.",
                    saved.len(),
                    day_label(days[0]),
                    day_label(*days.last().unwrap_or(&days[0])),
                    numbers.join(", ")
                ),
            )];
            let conn = store.read()?;
            for s in &saved {
                notes.extend(s.notes.iter().map(|(k, t)| note(*k, t.clone())));
                let after = Parsed {
                    date: s.date,
                    ..p.clone()
                };
                for w in entry::warnings(&conn, &after, Some(&s.id), Date::today())? {
                    if !notes.iter().any(|n| n.text == w) {
                        notes.push(Note::new("warning", w));
                    }
                }
            }
            Ok(notes)
        })
    }))
}

// ---------------------------------------------------------------- one service

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct RequestRef {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub label: String,
    pub status: String,
    pub submitted_on: String,
    pub amount: String,
    /// Made in advance: its time frame hasn't passed yet.
    pub ahead: bool,
    /// Its time frame ends today.
    pub today: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PaymentRef {
    pub id: String,
    pub received_on: String,
    pub amount: String,
    pub method: String,
    pub reference: String,
    /// Recorded in advance: the payment or one of its services is still to come.
    pub ahead: bool,
    /// Received today, or for a service held today.
    pub today: bool,
}

/// A service for the edit page.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct ServiceDetail {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub form: ServiceFormDto,
    pub status: String,
    pub status_label: String,
    pub deleted: bool,
    /// Not held yet.
    pub ahead: bool,
    /// Held today.
    pub today: bool,
    /// Entered on an earlier day than it is held.
    pub entered_ahead: bool,
    pub date_label: String,
    pub venues: Vec<VenueOption>,
    pub payers: Vec<Choice>,
    pub requests: Vec<RequestRef>,
    pub payment: Option<PaymentRef>,
}

/// A service row as stored (number, date, time, venue, payer, fee, note, settlement, deleted, payment).
type StoredService = (
    i64,
    Date,
    Option<String>,
    String,
    String,
    Cents,
    Option<String>,
    Settlement,
    Option<String>,
    Option<String>,
);

#[tauri::command]
pub fn get_service(state: State<'_, AppState>, id: String) -> ApiResult<ServiceDetail> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let r: StoredService = conn
                .query_row(
                    "SELECT number, date, start_time, venue_id, payer_id, fee_cents, note, settlement, deleted_at, payment_id \
                     FROM service WHERE id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)),
                )
                .optional()?
                .ok_or_else(|| ApiError::new("Diesen Dienst gibt es nicht."))?;
            let status: ServiceStatus = conn
                .query_row("SELECT status FROM v_service WHERE id = ?1", [&id], |r| r.get(0))
                .optional()?
                .unwrap_or(ServiceStatus::Open);
            let requests_ahead = dienstwerk_core::domain::requests::ahead(&conn, Date::today())?;
            let payments_ahead = payments::ahead(&conn, Date::today())?;
            let requests_today = dienstwerk_core::domain::today::requests_today(&conn, Date::today())?;
            let payments_today = dienstwerk_core::domain::today::payments_today(&conn, Date::today())?;
            let mut stmt = conn.prepare(
                "SELECT r.id, r.number, r.form_type, r.period, r.part, r.parts, r.seq, r.status, r.submitted_on, i.amount_cents \
                 FROM request_item i JOIN pay_request r ON r.id = i.request_id \
                 WHERE i.service_id = ?1 AND r.deleted_at IS NULL ORDER BY r.created_at",
            )?;
            let requests = stmt
                .query_map([&id], |q| {
                    let form_type: dienstwerk_core::types::FormType = q.get(2)?;
                    let period: String = q.get(3)?;
                    let status: dienstwerk_core::types::RequestStatus = q.get(7)?;
                    let submitted: Option<Date> = q.get(8)?;
                    let id: String = q.get(0)?;
                    Ok(RequestRef {
                        ahead: requests_ahead.contains(&id),
                        today: requests_today.contains(&id),
                        id,
                        number: q.get(1)?,
                        label: dienstwerk_core::domain::requests::period_label(form_type, &period, q.get(4)?, q.get(5)?, q.get(6)?),
                        status: request_status_label(status).to_owned(),
                        submitted_on: submitted.map(|d| d.german()).unwrap_or_default(),
                        amount: q.get::<_, Cents>(9)?.to_string(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let payment = match &r.9 {
                Some(pid) => conn
                    .query_row(
                        "SELECT id, received_on, amount_cents, method, reference FROM payment WHERE id = ?1 AND deleted_at IS NULL",
                        [pid],
                        |p| {
                            let received: Option<Date> = p.get(1)?;
                            let method: PaymentMethod = p.get(3)?;
                            Ok(PaymentRef {
                                id: p.get(0)?,
                                received_on: received.map(|d| d.german()).unwrap_or_default(),
                                amount: p.get::<_, Cents>(2)?.to_string(),
                                method: payments::method_label(method).to_owned(),
                                reference: p.get::<_, Option<String>>(4)?.unwrap_or_default(),
                                ahead: payments_ahead.contains(pid),
                                today: payments_today.contains_key(pid),
                            })
                        },
                    )
                    .optional()?,
                None => None,
            };
            Ok(ServiceDetail {
                number: r.0,
                form: ServiceFormDto {
                    date: r.1.german(),
                    start_time: r.2.unwrap_or_default(),
                    venue_id: r.3.clone(),
                    payer_id: r.4.clone(),
                    fee: amount_input(r.5),
                    note: r.6.unwrap_or_default(),
                    settlement: r.7.as_str().to_owned(),
                    number: r.0.to_string(),
                    change_number: false,
                },
                status: status.as_str().to_owned(),
                status_label: status_label(status).to_owned(),
                deleted: r.8.is_some(),
                ahead: r.1 > Date::today(),
                today: r.1 == Date::today(),
                entered_ahead: dienstwerk_core::domain::today::entered_ahead(
                    &conn.query_row("SELECT created_at FROM service WHERE id = ?1", [&id], |q| q.get(0))?,
                    r.1,
                ),
                date_label: day_label(r.1),
                venues: venue_options(&conn, Some(&r.3))?,
                payers: payer_options(&conn, Some(&r.4))?,
                requests,
                payment,
                id,
            })
        })
    }))
}

pub fn request_status_label(status: dienstwerk_core::types::RequestStatus) -> &'static str {
    match status {
        dienstwerk_core::types::RequestStatus::Draft => "Entwurf",
        dienstwerk_core::types::RequestStatus::Submitted => "eingereicht",
        dienstwerk_core::types::RequestStatus::Void => "verworfen",
    }
}

// ---------------------------------------------------------------- delete, restore, trash, paid today

/// Move a service to the trash; the note offers undo.
#[tauri::command]
pub fn delete_service(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let number = store.transaction(|tx| -> Result<i64, ApiError> { Ok(entry::delete(tx, &id)?) })?;
            Ok(Note::new("info", format!("Dienst Nr. {number} gelöscht.")))
        })
    }))
}

/// Move several services to the trash at once (one change, one undo).
#[tauri::command]
pub fn delete_services(state: State<'_, AppState>, ids: Vec<String>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if ids.is_empty() {
            return Err(ApiError::new("Bitte mindestens einen Dienst auswählen."));
        }
        state.with_store(|store| {
            let mut numbers = store.transaction(|tx| -> Result<Vec<i64>, ApiError> {
                ids.iter().map(|id| Ok(entry::delete(tx, id)?)).collect()
            })?;
            numbers.sort_unstable();
            let list: Vec<String> = numbers.iter().map(i64::to_string).collect();
            Ok(Note::new(
                "info",
                format!("{} Dienst(e) gelöscht: Nr. {}.", numbers.len(), list.join(", ")),
            ))
        })
    }))
}

/// Take several services out of the trash (undo of [`delete_services`]).
#[tauri::command]
pub fn restore_services(state: State<'_, AppState>, ids: Vec<String>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let count = store.transaction(|tx| -> Result<usize, ApiError> {
                for id in &ids {
                    entry::restore(tx, id)?;
                }
                Ok(ids.len())
            })?;
            Ok(Note::new("success", format!("{count} Dienst(e) wiederhergestellt.")))
        })
    }))
}

#[tauri::command]
pub fn restore_service(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let number = store.transaction(|tx| -> Result<i64, ApiError> { Ok(entry::restore(tx, &id)?) })?;
            Ok(Note::new("success", format!("Dienst Nr. {number} wiederhergestellt.")))
        })
    }))
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct TrashRow {
    pub id: String,
    #[ts(type = "number")]
    pub number: i64,
    pub date: String,
    /// ISO (for the running count).
    pub iso: String,
    pub start_time: String,
    pub venue: String,
    pub fee: String,
    pub note: String,
    /// UTC time of deletion.
    pub deleted_at: String,
}

#[tauri::command]
pub fn list_trash(state: State<'_, AppState>) -> ApiResult<Vec<TrashRow>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            Ok(entry::trash(&store.read()?)?
                .into_iter()
                .map(|t| TrashRow {
                    id: t.id,
                    number: t.number,
                    date: t.date.german(),
                    iso: t.date.iso(),
                    start_time: t.start_time.map(|x| x.text()).unwrap_or_default(),
                    venue: t.venue_name,
                    fee: t.fee.to_string(),
                    note: t.note.unwrap_or_default(),
                    deleted_at: t.deleted_at,
                })
                .collect())
        })
    }))
}

/// Mark one service as paid today (a payment of its own); the note's `undo` id deletes that payment again.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PaidToday {
    pub note: Note,
    pub payment_id: String,
}

#[tauri::command]
pub fn mark_paid_today(state: State<'_, AppState>, id: String) -> ApiResult<PaidToday> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let profile_method =
                dienstwerk_core::profile::load(&dienstwerk_core::config::profile_path()?)?.payment_method;
            let (number, fee, payment_id) = store.transaction(|tx| -> Result<(i64, Cents, String), ApiError> {
                let (number, fee, settlement): (i64, Cents, Settlement) = tx.query_row(
                    "SELECT number, fee_cents, settlement FROM service WHERE id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                let method = if settlement == Settlement::Cash {
                    PaymentMethod::Cash
                } else {
                    profile_method
                };
                let payment = payments::NewPayment {
                    received_on: Some(Date::today()),
                    amount: None,
                    method,
                    reference: None,
                    note: None,
                };
                Ok((number, fee, payments::record(tx, std::slice::from_ref(&id), &payment)?))
            })?;
            Ok(PaidToday {
                note: Note::new("info", format!("Nr. {number} als bezahlt markiert (heute, {fee}).")),
                payment_id,
            })
        })
    }))
}

/// Undo "paid today" (or delete any payment): its services are open again.
#[tauri::command]
pub fn delete_payment(state: State<'_, AppState>, payment_id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let count =
                store.transaction(|tx| -> Result<usize, ApiError> { Ok(payments::delete(tx, &payment_id)?) })?;
            Ok(Note::new(
                "info",
                format!("Zahlung gelöscht – {count} Dienst(e) gelten wieder als unbezahlt."),
            ))
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::{Date, series_days};

    fn d(iso: &str) -> Date {
        Date::parse_iso(iso).unwrap_or_else(|| panic!("{iso}"))
    }

    #[test]
    fn series_runs_every_n_weeks_up_to_the_last_day() {
        let days = series_days(d("2026-11-29"), d("2026-12-27"), 1)
            .ok()
            .unwrap_or_default();
        let iso: Vec<String> = days.iter().map(Date::iso).collect();
        assert_eq!(
            iso,
            ["2026-11-29", "2026-12-06", "2026-12-13", "2026-12-20", "2026-12-27"]
        );
        assert_eq!(
            series_days(d("2026-11-29"), d("2026-12-26"), 2).ok().map(|v| v.len()),
            Some(2)
        );
        assert!(
            series_days(d("2026-11-29"), d("2026-11-28"), 1).is_err(),
            "ends before it starts"
        );
        assert!(series_days(d("2026-01-04"), d("2029-01-01"), 1).is_err(), "at most 120");
        assert!(series_days(d("2026-01-04"), d("2026-02-01"), 0).is_err());
    }
}
