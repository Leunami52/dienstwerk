//! Payments: one payment covers one or many services (bulk payments).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::{Result, invalid, repo};
use crate::types::{Cents, Date, PaymentMethod, PaymentOrigin, RequestStatus};
use crate::values;

pub fn method_label(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Transfer => "Überweisung",
        PaymentMethod::Cash => "bar",
        PaymentMethod::Unknown => "unbekannt",
    }
}

/// Ids of the payments recorded in advance: the money comes later, or it is (also) for a service not held yet.
pub fn ahead(conn: &Connection, today: Date) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT pm.id FROM payment pm WHERE pm.deleted_at IS NULL AND (pm.received_on > ?1 OR EXISTS \
           (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL AND s.date > ?1))",
    )?;
    let ids = stmt
        .query_map([today], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

struct Selected {
    id: String,
    number: i64,
    payer_id: String,
    fee: Cents,
    deleted: bool,
    current: Option<String>,
    current_received: Option<Date>,
}

fn selected(conn: &Connection, service_ids: &[String]) -> Result<Vec<Selected>> {
    let unique: BTreeSet<&String> = service_ids.iter().collect();
    let mut out = Vec::new();
    for id in unique {
        let row = conn
            .query_row(
                "SELECT s.id, s.number, s.payer_id, s.fee_cents, s.deleted_at IS NOT NULL, pm.id, pm.received_on FROM service s \
                 LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL WHERE s.id = ?1",
                [id],
                |r| {
                    Ok(Selected {
                        id: r.get(0)?,
                        number: r.get(1)?,
                        payer_id: r.get(2)?,
                        fee: r.get(3)?,
                        deleted: r.get(4)?,
                        current: r.get(5)?,
                        current_received: r.get(6)?,
                    })
                },
            )
            .optional()?;
        match row {
            Some(s) if !s.deleted => out.push(s),
            _ => return invalid("Mindestens ein ausgewählter Dienst existiert nicht mehr (gelöscht?)."),
        }
    }
    out.sort_by_key(|s| s.number);
    Ok(out)
}

/// Details of a new payment.
#[derive(Debug, Clone)]
pub struct NewPayment<'a> {
    pub received_on: Option<Date>,
    /// `None` = sum of the services' fees.
    pub amount: Option<Cents>,
    pub method: PaymentMethod,
    pub reference: Option<&'a str>,
    pub note: Option<&'a str>,
}

/// Create a payment for the given services.
pub fn record(conn: &Connection, service_ids: &[String], p: &NewPayment<'_>) -> Result<String> {
    if service_ids.is_empty() {
        return invalid("Bitte mindestens einen Dienst auswählen.");
    }
    let rows = selected(conn, service_ids)?;
    let paid: Vec<String> = rows
        .iter()
        .filter(|r| r.current.is_some())
        .map(|r| r.number.to_string())
        .collect();
    if !paid.is_empty() {
        return invalid(format!("Bereits bezahlt: Nr. {}.", paid.join(", ")));
    }
    let payers: BTreeSet<&String> = rows.iter().map(|r| &r.payer_id).collect();
    let amount = p.amount.unwrap_or_else(|| Cents(rows.iter().map(|r| r.fee.0).sum()));
    let id = repo::insert(
        conn,
        "payment",
        values![
            ("received_on", p.received_on),
            ("amount_cents", amount),
            ("method", p.method),
            (
                "payer_id",
                if payers.len() == 1 {
                    payers.first().map(|s| (*s).clone())
                } else {
                    None
                }
            ),
            ("reference", p.reference.filter(|s| !s.is_empty()).map(str::to_owned)),
            ("note", p.note.filter(|s| !s.is_empty()).map(str::to_owned)),
            ("origin", PaymentOrigin::Manual),
        ],
    )?
    .unwrap_or_default();
    for r in &rows {
        repo::update(conn, "service", &r.id, values![("payment_id", id.clone())])?;
    }
    Ok(id)
}

/// The services of a request that can still be paid, with their fees: neither deleted, free of charge nor
/// already paid.
pub fn unpaid_of_request(conn: &Connection, request_id: &str) -> Result<Vec<(String, Cents)>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.fee_cents FROM request_item i JOIN service s ON s.id = i.service_id \
         LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL \
         WHERE i.request_id = ?1 AND s.deleted_at IS NULL AND s.fee_cents > 0 AND pm.id IS NULL ORDER BY s.number",
    )?;
    let rows = stmt
        .query_map([request_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// A request paid as a whole: one payment over the sum of all its services that aren't paid yet.
pub fn record_request(conn: &Connection, request_id: &str, received_on: Date, method: PaymentMethod) -> Result<String> {
    let status: Option<RequestStatus> = conn
        .query_row(
            "SELECT status FROM pay_request WHERE id = ?1 AND deleted_at IS NULL",
            [request_id],
            |r| r.get(0),
        )
        .optional()?;
    match status {
        None => return invalid("Diese Anforderung gibt es nicht."),
        Some(RequestStatus::Void) => {
            return invalid("Diese Anforderung ist verworfen – ihre Dienste bitte einzeln als bezahlt erfassen.");
        }
        Some(_) => {}
    }
    let ids: Vec<String> = unpaid_of_request(conn, request_id)?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        return invalid("Alle Dienste dieser Anforderung sind bereits bezahlt.");
    }
    record(
        conn,
        &ids,
        &NewPayment {
            received_on: Some(received_on),
            amount: None,
            method,
            reference: None,
            note: None,
        },
    )
}

pub fn expected(conn: &Connection, payment_id: &str) -> Result<Cents> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE payment_id = ?1 AND deleted_at IS NULL",
        [payment_id],
        |r| r.get(0),
    )?)
}

fn ensure_exists(conn: &Connection, payment_id: &str) -> Result<()> {
    let found = conn
        .query_row(
            "SELECT 1 FROM payment WHERE id = ?1 AND deleted_at IS NULL",
            [payment_id],
            |_| Ok(()),
        )
        .optional()?;
    found.map_or_else(|| invalid("Diese Zahlung gibt es nicht."), Ok)
}

pub fn update(conn: &Connection, payment_id: &str, values: repo::Values) -> Result<()> {
    ensure_exists(conn, payment_id)?;
    repo::update(conn, "payment", payment_id, values)
}

/// Keep `payment.payer_id` in line with its services: their single payer, or NULL for several.
pub fn refresh_payer(conn: &Connection, payment_id: &str) -> Result<()> {
    let mut stmt =
        conn.prepare("SELECT DISTINCT payer_id FROM service WHERE payment_id = ?1 AND deleted_at IS NULL")?;
    let payers: Vec<String> = stmt
        .query_map([payment_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if payers.is_empty() {
        return Ok(()); // keep the last known payer of an (now) empty payment
    }
    let new = if payers.len() == 1 {
        Some(payers[0].clone())
    } else {
        None
    };
    let current: Option<String> =
        conn.query_row("SELECT payer_id FROM payment WHERE id = ?1", [payment_id], |r| r.get(0))?;
    if current != new {
        repo::update(conn, "payment", payment_id, values![("payer_id", new)])?;
    }
    Ok(())
}

pub fn unlink(conn: &Connection, payment_id: &str, service_id: &str) -> Result<()> {
    let belongs = conn
        .query_row(
            "SELECT 1 FROM service WHERE id = ?1 AND payment_id = ?2",
            params![service_id, payment_id],
            |_| Ok(()),
        )
        .optional()?;
    if belongs.is_none() {
        return invalid("Dieser Dienst gehört nicht zu dieser Zahlung.");
    }
    repo::update(conn, "service", service_id, values![("payment_id", None::<String>)])?;
    refresh_payer(conn, payment_id)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddResult {
    /// Service numbers now in the payment.
    pub added: Vec<i64>,
    /// Source payment id → service numbers moved from it.
    pub moved_from: BTreeMap<String, Vec<i64>>,
    /// Source payments without services now.
    pub emptied: Vec<String>,
}

/// Add services to an existing payment. With `allow_move`, services of other payments are moved here.
pub fn add_services(
    conn: &Connection,
    payment_id: &str,
    service_ids: &[String],
    allow_move: bool,
) -> Result<AddResult> {
    ensure_exists(conn, payment_id)?;
    if service_ids.is_empty() {
        return invalid("Bitte mindestens einen Dienst auswählen.");
    }
    let rows = selected(conn, service_ids)?;
    if !allow_move {
        let taken: Vec<String> = rows
            .iter()
            .filter(|r| r.current.as_ref().is_some_and(|c| c != payment_id))
            .map(|r| {
                let when = r.current_received.map_or_else(|| "?".to_owned(), |d| d.german());
                format!("Nr. {} (Zahlung vom {when})", r.number)
            })
            .collect();
        if !taken.is_empty() {
            return invalid(format!(
                "Bereits in einer anderen Zahlung: {}. Zum Übernehmen „auch aus anderen Zahlungen“ aktivieren.",
                taken.join(", ")
            ));
        }
    }
    let mut result = AddResult::default();
    for r in &rows {
        if r.current.as_deref() == Some(payment_id) {
            continue;
        }
        if let Some(source) = &r.current {
            result.moved_from.entry(source.clone()).or_default().push(r.number);
        }
        repo::update(conn, "service", &r.id, values![("payment_id", payment_id.to_owned())])?;
        result.added.push(r.number);
    }
    refresh_payer(conn, payment_id)?;
    for source in result.moved_from.keys() {
        refresh_payer(conn, source)?;
        let remaining = conn
            .query_row(
                "SELECT 1 FROM service WHERE payment_id = ?1 AND deleted_at IS NULL",
                [source],
                |_| Ok(()),
            )
            .optional()?;
        if expected(conn, source)? == Cents::ZERO && remaining.is_none() {
            result.emptied.push(source.clone());
        }
    }
    Ok(result)
}

/// Set the received amount to the sum of the payment's services; returns the new amount.
pub fn match_amount(conn: &Connection, payment_id: &str) -> Result<Cents> {
    ensure_exists(conn, payment_id)?;
    let amount = expected(conn, payment_id)?;
    repo::update(conn, "payment", payment_id, values![("amount_cents", amount)])?;
    Ok(amount)
}

/// Soft-delete a payment; its services become unpaid again. Returns how many services were affected.
pub fn delete(conn: &Connection, payment_id: &str) -> Result<usize> {
    ensure_exists(conn, payment_id)?;
    let mut stmt = conn.prepare("SELECT id FROM service WHERE payment_id = ?1")?;
    let ids: Vec<String> = stmt
        .query_map([payment_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in &ids {
        repo::update(conn, "service", id, values![("payment_id", None::<String>)])?;
    }
    repo::soft_delete(conn, "payment", payment_id)?;
    Ok(ids.len())
}
