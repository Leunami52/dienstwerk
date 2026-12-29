//! Payments in the window (port of `web/views_payments.py`): list, record a (bulk) payment, edit, add or move
//! services, take a service out, set the amount to the sum. The rules live in `core::domain::payments`.

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::collections::BTreeMap;

use dienstwerk_core::domain::payments::{self, NewPayment, method_label};
use dienstwerk_core::domain::requests::period_label;
use dienstwerk_core::domain::stats;
use dienstwerk_core::input::{parse_amount_cents, parse_date_input};
use dienstwerk_core::model::ServiceView;
use dienstwerk_core::types::{Cents, Date, FormType, PaymentMethod, RequestStatus, ServiceStatus, Settlement};
use dienstwerk_core::values;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::services::{Choice, Note, ServiceRow, amount_input, row};
use crate::session::AppState;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct PaymentRow {
    pub id: String,
    pub received_on: String,
    /// ISO, empty when unknown (for the running count).
    pub received_iso: String,
    pub amount: String,
    pub method: String,
    pub payer: String,
    pub reference: String,
    pub count: u32,
    pub expected: String,
    /// Amount and sum of the services differ.
    pub mismatch: bool,
    /// Recorded in advance: the payment or one of its services is still to come.
    pub ahead: bool,
    /// Received today, or for a service held today.
    pub today: bool,
    /// … and entered on an earlier day.
    pub today_entered_ahead: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PaymentList {
    pub rows: Vec<PaymentRow>,
    /// Requested services not paid yet.
    pub unpaid_count: u32,
    pub unpaid_sum: String,
}

#[tauri::command]
pub fn list_payments(state: State<'_, AppState>) -> ApiResult<PaymentList> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let ahead = payments::ahead(&conn, Date::today())?;
            let today = dienstwerk_core::domain::today::payments_today(&conn, Date::today())?;
            let mut stmt = conn.prepare(
                "SELECT pm.id, pm.received_on, pm.amount_cents, pm.method, p.short_name, pm.reference, \
                   (SELECT COUNT(*) FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL), \
                   (SELECT COALESCE(SUM(s.fee_cents), 0) FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL) \
                 FROM payment pm LEFT JOIN payer p ON p.id = pm.payer_id WHERE pm.deleted_at IS NULL \
                 ORDER BY pm.received_on IS NULL, pm.received_on DESC, pm.created_at DESC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    let received: Option<Date> = r.get(1)?;
                    let amount: Cents = r.get(2)?;
                    let method: PaymentMethod = r.get(3)?;
                    let expected: Cents = r.get(7)?;
                    let id: String = r.get(0)?;
                    Ok(PaymentRow {
                        ahead: ahead.contains(&id),
                        today: today.contains_key(&id),
                        today_entered_ahead: today.get(&id).copied().unwrap_or(false),
                        id,
                        received_on: received.map(|d| d.german()).unwrap_or_default(),
                        received_iso: received.map(|d| d.iso()).unwrap_or_default(),
                        amount: amount.to_string(),
                        method: method_label(method).to_owned(),
                        payer: r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "mehrere".to_owned()),
                        reference: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        count: r.get(6)?,
                        expected: expected.to_string(),
                        mismatch: amount != expected,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let (count, sum): (u32, Cents) = conn.query_row(
                "SELECT COUNT(*), COALESCE(SUM(fee_cents), 0) FROM v_service WHERE status = 'requested'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok(PaymentList { rows, unpaid_count: count, unpaid_sum: sum.to_string() })
        })
    }))
}

/// Services offered for a payment, grouped (by request, cash, not requested, other payment).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct CandidateGroup {
    pub key: String,
    pub label: String,
    /// Services of another payment – adding them moves them.
    pub moving: bool,
    pub rows: Vec<ServiceRow>,
}

fn request_label(conn: &Connection, request_id: &str) -> ApiResult<String> {
    Ok(conn
        .query_row(
            "SELECT form_type, period, part, parts, seq FROM pay_request WHERE id = ?1",
            [request_id],
            |r| {
                let form_type: FormType = r.get(0)?;
                let period: String = r.get(1)?;
                Ok(period_label(form_type, &period, r.get(2)?, r.get(3)?, r.get(4)?))
            },
        )
        .optional()?
        .unwrap_or_default())
}

fn group_label(conn: &Connection, s: &ServiceView) -> ApiResult<(String, String)> {
    Ok(match &s.request_id {
        Some(rid) => {
            let draft = if s.request_status == Some(RequestStatus::Draft) {
                " (Entwurf)"
            } else {
                ""
            };
            (
                format!("req:{rid}"),
                format!(
                    "Anforderung Nr. {} – {}, {}{draft}",
                    s.request_number.unwrap_or_default(),
                    s.payer_short,
                    request_label(conn, rid)?
                ),
            )
        }
        None if s.settlement == Settlement::Cash => ("cash".to_owned(), "Bar, ohne Formular".to_owned()),
        None => ("none".to_owned(), "Über Formular, noch nicht angefordert".to_owned()),
    })
}

fn push(groups: &mut Vec<CandidateGroup>, key: String, label: String, moving: bool, r: &ServiceView) {
    if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
        g.rows.push(row(r));
    } else {
        groups.push(CandidateGroup {
            key,
            label,
            moving,
            rows: vec![row(r)],
        });
    }
}

/// Unpaid services for a new payment: submitted requests and open cash services – with `include_open` all
/// unpaid ones.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct NewPaymentContext {
    pub groups: Vec<CandidateGroup>,
    pub payers: Vec<Choice>,
    pub received_on: String,
    pub method: String,
}

fn payer_choices(conn: &Connection) -> ApiResult<Vec<Choice>> {
    let mut stmt = conn.prepare("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Choice {
                id: r.get(0)?,
                label: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[tauri::command]
pub fn payment_candidates(
    state: State<'_, AppState>,
    include_open: bool,
    payer_id: String,
) -> ApiResult<NewPaymentContext> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let method = dienstwerk_core::profile::load(&dienstwerk_core::config::profile_path()?)?.payment_method;
        state.with_store(|store| {
            let conn = store.read()?;
            let mut rows: Vec<ServiceView> = ServiceView::all(&conn)?
                .into_iter()
                .filter(|s| {
                    if include_open {
                        matches!(
                            s.status,
                            ServiceStatus::Requested | ServiceStatus::Draft | ServiceStatus::Open
                        )
                    } else {
                        s.status == ServiceStatus::Requested
                            || (s.settlement == Settlement::Cash && s.status == ServiceStatus::Open)
                    }
                })
                .filter(|s| payer_id.is_empty() || s.payer_id == payer_id)
                .collect();
            rows.sort_by_key(|s| {
                (
                    s.request_number.is_none(),
                    s.request_number,
                    s.settlement != Settlement::Cash,
                    s.date,
                    s.start_time,
                )
            });
            let mut groups = Vec::new();
            for s in &rows {
                let (key, label) = group_label(&conn, s)?;
                push(&mut groups, key, label, false, s);
            }
            Ok(NewPaymentContext {
                groups,
                payers: payer_choices(&conn)?,
                received_on: Date::today().german(),
                method: method.as_str().to_owned(),
            })
        })
    }))
}

/// The payment form as typed.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct PaymentForm {
    pub received_on: String,
    /// Empty (new payment) = the sum of the services.
    pub amount: String,
    pub method: String,
    pub reference: String,
    pub note: String,
}

struct Parsed {
    received_on: Option<Date>,
    amount: Option<Cents>,
    method: PaymentMethod,
}

fn parse(form: &PaymentForm, amount_required: bool) -> ApiResult<Parsed> {
    let mut errors = BTreeMap::new();
    let received_on = if form.received_on.trim().is_empty() {
        None
    } else {
        parse_date_input(&form.received_on, Date::today())
            .map_err(|e| errors.insert("received_on".to_owned(), e.to_string()))
            .ok()
    };
    let amount = if form.amount.trim().is_empty() && !amount_required {
        None
    } else {
        parse_amount_cents(&form.amount)
            .map_err(|e| errors.insert("amount".to_owned(), e.to_string()))
            .ok()
    };
    let method =
        PaymentMethod::parse(&form.method).filter(|m| *m != PaymentMethod::Unknown || form.method == "unknown");
    if method.is_none() {
        errors.insert("method".to_owned(), "Bitte eine Zahlungsart wählen.".to_owned());
    }
    if !errors.is_empty() {
        return Err(ApiError::fields(errors));
    }
    Ok(Parsed {
        received_on,
        amount,
        method: method.unwrap_or(PaymentMethod::Transfer),
    })
}

fn text(s: &str) -> Option<&str> {
    Some(s.trim()).filter(|t| !t.is_empty())
}

fn mismatch_note(amount: Cents, expected: Cents, before: &str) -> Option<Note> {
    (amount != expected).then(|| {
        let diff = Cents(amount.0 - expected.0);
        let sign = if diff.0 > 0 { "+" } else { "" };
        Note::new(
            "warning",
            format!("{before}erhalten {amount}, die Dienste ergeben {expected} ({sign}{diff}). Fehlt etwas, oder stimmt ein Betrag nicht?"),
        )
    })
}

#[tauri::command]
pub fn create_payment(state: State<'_, AppState>, service_ids: Vec<String>, form: PaymentForm) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if service_ids.is_empty() {
            return Err(ApiError::fields(
                [(
                    "services".to_owned(),
                    "Bitte die bezahlten Dienste ankreuzen.".to_owned(),
                )]
                .into(),
            ));
        }
        let p = parse(&form, false)?;
        state.with_store(|store| {
            let (amount, expected, ahead) = store.transaction(|tx| -> Result<(Cents, Cents, bool), ApiError> {
                let payment = NewPayment {
                    received_on: p.received_on,
                    amount: p.amount,
                    method: p.method,
                    reference: text(&form.reference),
                    note: text(&form.note),
                };
                let id = payments::record(tx, &service_ids, &payment)
                    .map_err(|e| ApiError::fields([("services".to_owned(), e.to_string())].into()))?;
                let amount: Cents =
                    tx.query_row("SELECT amount_cents FROM payment WHERE id = ?1", [&id], |r| r.get(0))?;
                let ahead = payments::ahead(tx, Date::today())?.contains(&id);
                Ok((amount, payments::expected(tx, &id)?, ahead))
            })?;
            let mut notes = vec![Note::new(
                "success",
                format!("Zahlung über {amount} für {} Dienst(e) erfasst.", service_ids.len()),
            )];
            if ahead {
                notes.push(ahead_note());
            }
            notes.extend(mismatch_note(amount, expected, "Achtung: "));
            Ok(notes)
        })
    }))
}

fn ahead_note() -> Note {
    Note::new(
        "info",
        "Im Voraus erfasst: Die Zahlung oder ein Dienst liegt noch in der Zukunft. Bis dahin ist sie als „im Voraus“ markiert.",
    )
}

/// A request paid as a whole: what was recorded, and the payment (to undo it).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PaidRequest {
    pub payment_id: String,
    /// The first one says what was recorded.
    pub notes: Vec<Note>,
}

/// Mark a whole request as paid on this day (TT.MM.JJJJ): one payment for all its services not paid yet.
#[tauri::command]
pub fn pay_request(state: State<'_, AppState>, id: String, received_on: String) -> ApiResult<PaidRequest> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let day = parse_date_input(&received_on, Date::today())
            .map_err(|e| ApiError::fields([("received_on".to_owned(), e.to_string())].into()))?;
        let method = dienstwerk_core::profile::load(&dienstwerk_core::config::profile_path()?)?.payment_method;
        state.with_store(|store| {
            let payment_id = store.transaction(|tx| -> Result<String, ApiError> {
                Ok(payments::record_request(tx, &id, day, method)?)
            })?;
            let conn = store.read()?;
            let (number, status): (i64, RequestStatus) =
                conn.query_row("SELECT number, status FROM pay_request WHERE id = ?1", [&id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let count: u32 = conn.query_row(
                "SELECT COUNT(*) FROM service WHERE payment_id = ?1 AND deleted_at IS NULL",
                [&payment_id],
                |r| r.get(0),
            )?;
            let amount = payments::expected(&conn, &payment_id)?;
            let mut notes = vec![Note::new(
                "success",
                format!(
                    "Anforderung Nr. {number} als bezahlt erfasst: {amount} für {count} Dienst{}, erhalten am {}.",
                    if count == 1 { "" } else { "e" },
                    day.german()
                ),
            )];
            if payments::ahead(&conn, Date::today())?.contains(&payment_id) {
                notes.push(ahead_note());
            }
            if status == RequestStatus::Draft {
                notes.push(Note::new(
                    "info",
                    format!(
                        "Nr. {number} ist noch ein Entwurf – falls eingereicht, bitte auch als eingereicht markieren."
                    ),
                ));
            }
            Ok(PaidRequest { payment_id, notes })
        })
    }))
}

/// A payment for the edit page.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[allow(clippy::struct_excessive_bools)] // independent facts for the page, not a state
pub struct PaymentDetail {
    pub id: String,
    pub received_on: String,
    pub amount: String,
    pub amount_display: String,
    pub method: String,
    pub reference: String,
    pub note: String,
    pub payer: String,
    pub services: Vec<ServiceRow>,
    pub expected: String,
    pub mismatch: bool,
    /// Recorded in advance: the payment or one of its services is still to come.
    pub ahead: bool,
    /// Received today, or for a service held today.
    pub today: bool,
    /// … and entered on an earlier day.
    pub today_entered_ahead: bool,
    pub add_groups: Vec<CandidateGroup>,
    pub payers: Vec<Choice>,
    pub years: Vec<String>,
}

/// Filters for the services that can be added.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct AddFilter {
    /// Also services of other payments (they are moved).
    pub others: bool,
    /// `None` = the payment's own payer.
    pub payer_id: Option<String>,
    pub year: String,
}

/// A payment as stored (received, amount, method, reference, note, payer id, payer short name).
type StoredPayment = (
    Option<Date>,
    Cents,
    PaymentMethod,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[tauri::command]
pub fn payment_detail(state: State<'_, AppState>, id: String, filter: AddFilter) -> ApiResult<PaymentDetail> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let p: StoredPayment = conn
                .query_row(
                    "SELECT pm.received_on, pm.amount_cents, pm.method, pm.reference, pm.note, pm.payer_id, p.short_name \
                     FROM payment pm LEFT JOIN payer p ON p.id = pm.payer_id WHERE pm.id = ?1 AND pm.deleted_at IS NULL",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
                )
                .optional()?
                .ok_or_else(|| ApiError::new("Diese Zahlung gibt es nicht."))?;
            let today = dienstwerk_core::domain::today::payments_today(&conn, Date::today())?;
            let all = ServiceView::all(&conn)?;
            let mut services: Vec<&ServiceView> = all.iter().filter(|s| s.payment_id.as_deref() == Some(id.as_str())).collect();
            services.sort_by_key(|s| (s.date, s.start_time));
            let expected = Cents(services.iter().map(|s| s.fee.0).sum());
            let payer_filter = filter.payer_id.clone().unwrap_or_else(|| p.5.clone().unwrap_or_default());
            let mut candidates: Vec<&ServiceView> = all
                .iter()
                .filter(|s| s.fee.0 > 0 && s.payment_id.as_deref() != Some(id.as_str()))
                .filter(|s| {
                    matches!(s.status, ServiceStatus::Open | ServiceStatus::Draft | ServiceStatus::Requested)
                        || (filter.others && s.status == ServiceStatus::Paid)
                })
                .filter(|s| payer_filter.is_empty() || s.payer_id == payer_filter)
                .filter(|s| filter.year.is_empty() || s.date.year().to_string() == filter.year)
                .collect();
            candidates.sort_by_key(|s| (s.status == ServiceStatus::Paid, s.request_number.is_none(), s.request_number, s.date));
            let mut add_groups = Vec::new();
            for s in candidates {
                if s.status == ServiceStatus::Paid {
                    let pid = s.payment_id.clone().unwrap_or_default();
                    let (received, amount): (Option<Date>, Cents) = conn.query_row(
                        "SELECT received_on, amount_cents FROM payment WHERE id = ?1",
                        [&pid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    let when = received.map_or_else(|| "(Datum unbekannt)".to_owned(), |d| d.german());
                    push(&mut add_groups, format!("pay:{pid}"), format!("Aus der Zahlung vom {when} über {amount} – wird hierher verschoben"), true, s);
                } else {
                    let (key, label) = group_label(&conn, s)?;
                    push(&mut add_groups, key, label, false, s);
                }
            }
            Ok(PaymentDetail {
                received_on: p.0.map(|d| d.german()).unwrap_or_default(),
                amount: amount_input(p.1),
                amount_display: p.1.to_string(),
                method: p.2.as_str().to_owned(),
                reference: p.3.unwrap_or_default(),
                note: p.4.unwrap_or_default(),
                payer: p.6.unwrap_or_else(|| "mehrere".to_owned()),
                services: services.into_iter().map(row).collect(),
                expected: expected.to_string(),
                mismatch: p.1 != expected,
                ahead: payments::ahead(&conn, Date::today())?.contains(&id),
                today: today.contains_key(&id),
                today_entered_ahead: today.get(&id).copied().unwrap_or(false),
                add_groups,
                payers: payer_choices(&conn)?,
                years: stats::years(&conn)?,
                id,
            })
        })
    }))
}

#[tauri::command]
pub fn update_payment(state: State<'_, AppState>, id: String, form: PaymentForm) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let p = parse(&form, true)?;
        let amount = p.amount.unwrap_or_default();
        state.with_store(|store| {
            let expected = store.transaction(|tx| -> Result<Cents, ApiError> {
                payments::update(
                    tx,
                    &id,
                    values![
                        ("received_on", p.received_on),
                        ("amount_cents", amount),
                        ("method", p.method),
                        ("reference", text(&form.reference).map(str::to_owned)),
                        ("note", text(&form.note).map(str::to_owned)),
                    ],
                )?;
                Ok(payments::expected(tx, &id)?)
            })?;
            let mut notes = vec![Note::new("success", "Zahlung gespeichert.")];
            if amount != expected {
                notes.push(Note::new(
                    "warning",
                    format!("Betrag {amount} weicht von der Summe der Dienste ({expected}) ab."),
                ));
            }
            Ok(notes)
        })
    }))
}

#[tauri::command]
pub fn add_to_payment(
    state: State<'_, AppState>,
    id: String,
    service_ids: Vec<String>,
    allow_move: bool,
) -> ApiResult<Vec<Note>> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let (result, amount, expected, sources) = store.transaction(|tx| -> Result<_, ApiError> {
                let result = payments::add_services(tx, &id, &service_ids, allow_move)?;
                let amount: Cents = tx.query_row("SELECT amount_cents FROM payment WHERE id = ?1", [&id], |r| r.get(0))?;
                let mut sources = BTreeMap::new();
                for pid in result.moved_from.keys() {
                    let s: (Option<Date>, Cents) =
                        tx.query_row("SELECT received_on, amount_cents FROM payment WHERE id = ?1", [pid], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    sources.insert(pid.clone(), s);
                }
                Ok((result, amount, payments::expected(tx, &id)?, sources))
            })?;
            let numbers: Vec<String> = result.added.iter().map(i64::to_string).collect();
            let mut notes = vec![if result.added.is_empty() {
                Note::new("success", "Keine Änderung.")
            } else {
                Note::new("success", format!("{} Dienst(e) hinzugefügt: Nr. {}.", result.added.len(), numbers.join(", ")))
            }];
            let when = |pid: &str| sources.get(pid).and_then(|s| s.0).map_or_else(|| "?".to_owned(), |d| d.german());
            for (pid, moved) in &result.moved_from {
                let list: Vec<String> = moved.iter().map(i64::to_string).collect();
                notes.push(Note::new("info", format!("Aus der Zahlung vom {} übernommen: Nr. {}.", when(pid), list.join(", "))));
            }
            for pid in &result.emptied {
                let amount = sources.get(pid).map(|s| s.1).unwrap_or_default();
                notes.push(Note::new(
                    "warning",
                    format!("Die Zahlung vom {} über {amount} hat jetzt keine Dienste mehr – ansehen und ggf. löschen.", when(pid)),
                ));
            }
            if amount != expected {
                notes.push(Note::new(
                    "warning",
                    format!("Erhalten {amount}, die Dienste ergeben jetzt {expected} – falls der Betrag angepasst werden soll: „Betrag auf Summe setzen“."),
                ));
            }
            Ok(notes)
        })
    }))
}

#[tauri::command]
pub fn match_payment_amount(state: State<'_, AppState>, id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let amount = store.transaction(|tx| -> Result<Cents, ApiError> { Ok(payments::match_amount(tx, &id)?) })?;
            Ok(Note::new(
                "success",
                format!("Betrag auf {amount} gesetzt (= Summe der Dienste)."),
            ))
        })
    }))
}

#[tauri::command]
pub fn unlink_from_payment(state: State<'_, AppState>, id: String, service_id: String) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            store.transaction(|tx| -> Result<(), ApiError> { Ok(payments::unlink(tx, &id, &service_id)?) })?;
            Ok(Note::new(
                "info",
                "Dienst aus der Zahlung entfernt – er gilt wieder als unbezahlt.",
            ))
        })
    }))
}
