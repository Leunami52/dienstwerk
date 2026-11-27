//! Restore data from check-out payloads (port of `domain/restore.py`) – from the PDF, its JSON, or its printed
//! QR codes.
//!
//! Matching is by stable, printed identifiers: services and requests by their number, payments by their key,
//! venues by name, payers by short name. Two modes:
//!   * default ("only missing"): add what is missing, plus purely additive links (an unpaid service gets its
//!     restored payment, missing request entries are added). Nothing existing is changed.
//!   * overwrite: additionally take over every difference and deletion – the state of the check-out wins.
//!
//! With several check-outs, the most recent one (highest number) wins per record.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::checkouts::payment_key;
use super::payments::refresh_payer;
use super::{DomainError, Result, invalid, repo};
use crate::types::{Cents, Date, Timestamp, new_id};
use crate::values;

// ---------------------------------------------------------------- payload rows

/// `[short, name, parent]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayerRow {
    pub short: String,
    pub name: Option<String>,
    pub parent: Option<String>,
}

/// `[name, full_name, municipality, payer, settlement]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenueRow {
    pub name: String,
    pub full_name: Option<String>,
    pub municipality: Option<String>,
    pub payer: Option<String>,
    pub settlement: Option<String>,
}

/// `[nr, payer, period, status, submitted_on, origin, form_type, part, parts, seq]` – older rows are padded
/// (v1: no form fields, v2: no two-day number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRow {
    pub nr: i64,
    pub payer: Option<String>,
    pub period: Option<String>,
    pub status: Option<String>,
    pub submitted_on: Option<String>,
    pub origin: Option<String>,
    pub form_type: String,
    pub part: Option<i64>,
    pub parts: Option<i64>,
    pub seq: Option<i64>,
}

/// `[key, received_on, amount, method, payer, reference, note]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRow {
    pub key: String,
    pub received_on: Option<String>,
    pub amount: Option<i64>,
    pub method: Option<String>,
    pub payer: Option<String>,
    pub reference: Option<String>,
    pub note: Option<String>,
}

/// `[nr, date, time, venue, payer, fee, settlement, note, payment key, [[request nr, amount]…], change, deleted]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRow {
    pub nr: i64,
    pub date: Option<String>,
    pub time: Option<String>,
    pub venue: String,
    pub payer: Option<String>,
    pub fee: Option<i64>,
    pub settlement: Option<String>,
    pub note: Option<String>,
    pub payment: Option<String>,
    pub requests: Vec<(i64, i64)>,
    pub change: Option<String>,
    pub deleted: bool,
}

fn bad(what: &str, row: &Value) -> DomainError {
    DomainError::Invalid(format!("Check-out-Daten beschädigt ({what}: {row})."))
}

fn padded<T: DeserializeOwned>(what: &str, row: &Value, len: usize) -> Result<T> {
    let mut items = row.as_array().cloned().ok_or_else(|| bad(what, row))?;
    items.resize(len.max(items.len()), Value::Null);
    items.truncate(len);
    serde_json::from_value(Value::Array(items)).map_err(|_| bad(what, row))
}

fn truthy_int(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_i64().is_some_and(|i| i != 0))
}

impl RequestRow {
    pub fn parse(row: &Value) -> Result<RequestRow> {
        type Raw = (
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<i64>,
            Option<i64>,
        );
        let r: Raw = padded("Anforderung", row, 10)?;
        Ok(RequestRow {
            nr: r.0,
            payer: r.1,
            period: r.2,
            status: r.3,
            submitted_on: r.4,
            origin: r.5,
            form_type: r.6.filter(|f| !f.is_empty()).unwrap_or_else(|| "month".to_owned()),
            part: r.7,
            parts: r.8,
            seq: r.9,
        })
    }
}

impl ServiceRow {
    pub fn parse(row: &Value) -> Result<ServiceRow> {
        type Raw = (
            i64,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<String>,
            Option<String>,
            Vec<(i64, i64)>,
            Option<String>,
            Value,
        );
        let r: Raw = padded("Dienst", row, 12)?;
        Ok(ServiceRow {
            nr: r.0,
            date: r.1,
            time: r.2,
            venue: r.3,
            payer: r.4,
            fee: r.5,
            settlement: r.6,
            note: r.7,
            payment: r.8.filter(|k| !k.is_empty()),
            requests: r.9,
            change: r.10,
            deleted: truthy_int(&r.11),
        })
    }
}

/// The records of several payloads; per key the most recent check-out wins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    pub payers: BTreeMap<String, PayerRow>,
    pub venues: BTreeMap<String, VenueRow>,
    pub requests: BTreeMap<i64, RequestRow>,
    pub payments: BTreeMap<String, PaymentRow>,
    pub services: BTreeMap<i64, ServiceRow>,
}

fn rows<'a>(payload: &'a Value, key: &str) -> &'a [Value] {
    payload.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Merge payloads (oldest first, so the newest wins); returns the merged records and the check-out numbers.
pub fn merge_payloads(payloads: &[Value]) -> Result<(Merged, Vec<i64>)> {
    let mut ordered: Vec<&Value> = payloads.iter().collect();
    ordered.sort_by_key(|p| p["co"][0].as_i64().unwrap_or_default());
    let mut merged = Merged::default();
    let mut numbers = BTreeSet::new();
    for p in ordered {
        numbers.insert(p["co"][0].as_i64().unwrap_or_default());
        for row in rows(p, "P") {
            let (short, name, parent): (String, Option<String>, Option<String>) = padded("Zahler", row, 3)?;
            merged.payers.insert(short.clone(), PayerRow { short, name, parent });
        }
        for row in rows(p, "V") {
            type Raw = (String, Option<String>, Option<String>, Option<String>, Option<String>);
            let r: Raw = padded("Ort", row, 5)?;
            merged.venues.insert(
                r.0.clone(),
                VenueRow {
                    name: r.0,
                    full_name: r.1,
                    municipality: r.2,
                    payer: r.3,
                    settlement: r.4,
                },
            );
        }
        for row in rows(p, "R") {
            let r = RequestRow::parse(row)?;
            merged.requests.insert(r.nr, r);
        }
        for row in rows(p, "Z") {
            type Raw = (
                String,
                Option<String>,
                Option<i64>,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
            );
            let r: Raw = padded("Zahlung", row, 7)?;
            merged.payments.insert(
                r.0.clone(),
                PaymentRow {
                    key: r.0,
                    received_on: r.1,
                    amount: r.2,
                    method: r.3,
                    payer: r.4,
                    reference: r.5,
                    note: r.6,
                },
            );
        }
        for row in rows(p, "S") {
            let s = ServiceRow::parse(row)?;
            merged.services.insert(s.nr, s);
        }
    }
    Ok((merged, numbers.into_iter().collect()))
}

// ---------------------------------------------------------------- differences

/// A value as compared and shown in a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Null,
    Text(String),
    Int(i64),
    Bool(bool),
}

impl From<Option<String>> for Field {
    fn from(v: Option<String>) -> Self {
        v.map_or(Field::Null, Field::Text)
    }
}

impl From<Option<i64>> for Field {
    fn from(v: Option<i64>) -> Self {
        v.map_or(Field::Null, Field::Int)
    }
}

impl From<bool> for Field {
    fn from(v: bool) -> Self {
        Field::Bool(v)
    }
}

fn field_label(field: &str) -> &str {
    match field {
        "date" => "Datum",
        "time" => "Beginn",
        "venue" => "Ort",
        "payer" => "Zahler",
        "fee" | "amount" => "Betrag",
        "settlement" => "Abrechnung",
        "note" => "Notiz",
        "payment" => "Zahlung",
        "deleted" => "gelöscht",
        "period" => "Monat",
        "status" => "Status",
        "submitted_on" => "eingereicht",
        "received_on" => "erhalten",
        "method" => "Art",
        "reference" => "Referenz",
        "form_type" => "Formular",
        "part" => "Teil",
        "seq" => "2-Tage-Nr.",
        other => other,
    }
}

fn show(field: &str, value: &Field) -> String {
    match (field, value) {
        (_, Field::Null) => "–".to_owned(),
        (_, Field::Text(t)) if t.is_empty() => "–".to_owned(),
        ("fee" | "amount", Field::Int(c)) => Cents(*c).to_string(),
        ("date" | "submitted_on" | "received_on", Field::Text(t)) => {
            Date::parse_iso(t).map_or_else(|| t.clone(), |d| d.german())
        }
        ("deleted", Field::Bool(b)) => if *b { "ja" } else { "nein" }.to_owned(),
        ("settlement", Field::Text(t)) => if t == "cash" { "bar" } else { "Formular" }.to_owned(),
        (_, Field::Text(t)) => t.clone(),
        (_, Field::Int(i)) => i.to_string(),
        (_, Field::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Service,
    Request,
    Payment,
}

/// A record whose current state differs from the check-out: field → (current, from the check-out).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub kind: RecordKind,
    pub ident: String,
    pub changes: Vec<(&'static str, Field, Field)>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.kind {
            RecordKind::Service => "Dienst Nr.",
            RecordKind::Request => "Anforderung Nr.",
            RecordKind::Payment => "Zahlung",
        };
        let parts: Vec<String> = self
            .changes
            .iter()
            .map(|(name, cur, new)| format!("{}: {} → {}", field_label(name), show(name, cur), show(name, new)))
            .collect();
        write!(f, "{label} {}: {}", self.ident, parts.join("; "))
    }
}

/// Compare (field, from the check-out, current) triples; returns field → (current, new) for the differing ones.
fn diff(pairs: Vec<(&'static str, Field, Field)>) -> Vec<(&'static str, Field, Field)> {
    pairs
        .into_iter()
        .filter(|(_, new, old)| new != old)
        .map(|(f, new, old)| (f, old, new))
        .collect()
}

/// What a restore would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestorePlan {
    pub checkouts: Vec<i64>,
    pub merged: Merged,
    pub add_payers: Vec<String>,
    pub add_venues: Vec<String>,
    pub add_requests: Vec<i64>,
    pub add_payments: Vec<String>,
    pub add_services: Vec<i64>,
    /// Additive links on existing services (texts).
    pub links: Vec<String>,
    pub differences: Vec<Difference>,
}

impl RestorePlan {
    pub fn additions(&self) -> usize {
        self.add_payers.len()
            + self.add_venues.len()
            + self.add_requests.len()
            + self.add_payments.len()
            + self.add_services.len()
            + self.links.len()
    }

    pub fn summary(&self) -> String {
        format!(
            "{} Dienste, {} Anforderungen, {} Zahlungen, {} Orte, {} Zahler neu; {} Verknüpfungen; {} Abweichungen",
            self.add_services.len(),
            self.add_requests.len(),
            self.add_payments.len(),
            self.add_venues.len(),
            self.add_payers.len(),
            self.links.len(),
            self.differences.len()
        )
    }
}

// ---------------------------------------------------------------- database state

struct DbRequest {
    id: String,
    payer_short: String,
    period: String,
    status: String,
    submitted_on: Option<String>,
    form_type: String,
    part: Option<i64>,
    seq: Option<i64>,
    deleted: bool,
}

struct DbPayment {
    id: String,
    received_on: Option<String>,
    amount: Option<i64>,
    method: Option<String>,
    reference: Option<String>,
}

struct DbService {
    id: String,
    date: String,
    start_time: Option<String>,
    venue_name: String,
    payer_short: String,
    fee: i64,
    settlement: String,
    note: Option<String>,
    deleted_at: Option<String>,
    live_payment_id: Option<String>,
}

struct DbState {
    payers: BTreeMap<String, String>,
    venues: BTreeMap<String, String>,
    requests: BTreeMap<i64, DbRequest>,
    payments: BTreeMap<String, DbPayment>,
    /// In the database's order (the additive links are applied in it, like the Python version).
    services: Vec<(i64, DbService)>,
    items: BTreeMap<String, BTreeSet<i64>>,
}

impl DbState {
    fn service(&self, nr: i64) -> Option<&DbService> {
        self.services.iter().find(|(n, _)| *n == nr).map(|(_, s)| s)
    }
}

fn pairs(conn: &Connection, sql: &str) -> Result<BTreeMap<String, String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn db_state(conn: &Connection) -> Result<DbState> {
    let payers = pairs(conn, "SELECT short_name, id FROM payer WHERE deleted_at IS NULL")?;
    let venues = pairs(conn, "SELECT name, id FROM venue WHERE deleted_at IS NULL")?;
    let mut stmt = conn.prepare(
        "SELECT r.number, r.id, p.short_name, r.period, r.status, r.submitted_on, r.form_type, r.part, r.seq, \
         r.deleted_at IS NOT NULL FROM pay_request r JOIN payer p ON p.id = r.payer_id",
    )?;
    let requests = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                DbRequest {
                    id: r.get(1)?,
                    payer_short: r.get(2)?,
                    period: r.get(3)?,
                    status: r.get(4)?,
                    submitted_on: r.get(5)?,
                    form_type: r.get(6)?,
                    part: r.get(7)?,
                    seq: r.get(8)?,
                    deleted: r.get(9)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt =
        conn.prepare("SELECT id, received_on, amount_cents, method, reference FROM payment WHERE deleted_at IS NULL")?;
    let payments = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            Ok((
                payment_key(&id),
                DbPayment {
                    id,
                    received_on: r.get(1)?,
                    amount: r.get(2)?,
                    method: r.get(3)?,
                    reference: r.get(4)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(
        "SELECT s.number, s.id, s.date, s.start_time, v.name, p.short_name, s.fee_cents, s.settlement, s.note, \
         s.deleted_at, pm.id FROM service s JOIN venue v ON v.id = s.venue_id JOIN payer p ON p.id = s.payer_id \
         LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL",
    )?;
    let services = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                DbService {
                    id: r.get(1)?,
                    date: r.get(2)?,
                    start_time: r.get(3)?,
                    venue_name: r.get(4)?,
                    payer_short: r.get(5)?,
                    fee: r.get(6)?,
                    settlement: r.get(7)?,
                    note: r.get(8)?,
                    deleted_at: r.get(9)?,
                    live_payment_id: r.get(10)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(
        "SELECT i.service_id, r.number FROM request_item i JOIN pay_request r ON r.id = i.request_id \
         WHERE r.deleted_at IS NULL",
    )?;
    let mut items: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (service_id, number) = row?;
        items.entry(service_id).or_default().insert(number);
    }
    Ok(DbState {
        payers,
        venues,
        requests,
        payments,
        services,
        items,
    })
}

// ---------------------------------------------------------------- planning

fn join_numbers(numbers: &BTreeSet<i64>) -> String {
    numbers.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
}

fn plan_requests(m: &Merged, db: &DbState, result: &mut RestorePlan) {
    for (nr, r) in &m.requests {
        let Some(cur) = db.requests.get(nr) else {
            result.add_requests.push(*nr);
            continue;
        };
        let changes = diff(vec![
            ("payer", r.payer.clone().into(), Some(cur.payer_short.clone()).into()),
            ("period", r.period.clone().into(), Some(cur.period.clone()).into()),
            ("status", r.status.clone().into(), Some(cur.status.clone()).into()),
            (
                "submitted_on",
                r.submitted_on.clone().into(),
                cur.submitted_on.clone().into(),
            ),
            (
                "form_type",
                Some(r.form_type.clone()).into(),
                Some(cur.form_type.clone()).into(),
            ),
            ("part", r.part.into(), cur.part.into()),
            ("seq", r.seq.into(), cur.seq.into()),
            ("deleted", false.into(), cur.deleted.into()),
        ]);
        if !changes.is_empty() {
            result.differences.push(Difference {
                kind: RecordKind::Request,
                ident: nr.to_string(),
                changes,
            });
        }
    }
}

fn plan_payments(m: &Merged, db: &DbState, result: &mut RestorePlan) {
    for (key, z) in &m.payments {
        let Some(cur) = db.payments.get(key) else {
            result.add_payments.push(key.clone());
            continue;
        };
        let changes = diff(vec![
            (
                "received_on",
                z.received_on.clone().into(),
                cur.received_on.clone().into(),
            ),
            ("amount", z.amount.into(), cur.amount.into()),
            ("method", z.method.clone().into(), cur.method.clone().into()),
            ("reference", z.reference.clone().into(), cur.reference.clone().into()),
        ]);
        if !changes.is_empty() {
            result.differences.push(Difference {
                kind: RecordKind::Payment,
                ident: key.clone(),
                changes,
            });
        }
    }
}

fn plan_services(m: &Merged, db: &DbState, result: &mut RestorePlan) {
    let known_keys: BTreeSet<&String> = result.add_payments.iter().chain(db.payments.keys()).collect();
    let known_requests: BTreeSet<i64> = result.add_requests.iter().chain(db.requests.keys()).copied().collect();
    for (nr, s) in &m.services {
        let Some(cur) = db.service(*nr) else {
            if !s.deleted {
                result.add_services.push(*nr);
            }
            continue;
        };
        let cur_key = cur.live_payment_id.as_deref().map(payment_key);
        if let Some(zkey) = &s.payment
            && cur_key.is_none()
            && cur.deleted_at.is_none()
            && known_keys.contains(zkey)
        {
            result.links.push(format!("Dienst Nr. {nr} → Zahlung {zkey}"));
        }
        let have = db.items.get(&cur.id).cloned().unwrap_or_default();
        let missing: BTreeSet<i64> = s
            .requests
            .iter()
            .map(|(r, _)| *r)
            .filter(|r| !have.contains(r))
            .collect();
        if !missing.is_empty() && cur.deleted_at.is_none() && missing.is_subset(&known_requests) {
            result
                .links
                .push(format!("Dienst Nr. {nr} → Anforderung Nr. {}", join_numbers(&missing)));
        }
        let mut changes = diff(vec![
            ("deleted", s.deleted.into(), cur.deleted_at.is_some().into()),
            ("date", s.date.clone().into(), Some(cur.date.clone()).into()),
            ("time", s.time.clone().into(), cur.start_time.clone().into()),
            (
                "venue",
                Some(s.venue.clone()).into(),
                Some(cur.venue_name.clone()).into(),
            ),
            ("payer", s.payer.clone().into(), Some(cur.payer_short.clone()).into()),
            ("fee", s.fee.into(), Some(cur.fee).into()),
            (
                "settlement",
                s.settlement.clone().into(),
                Some(cur.settlement.clone()).into(),
            ),
            ("note", s.note.clone().into(), cur.note.clone().into()),
        ]);
        if cur_key.is_some() && s.payment != cur_key {
            changes.push(("payment", cur_key.clone().into(), s.payment.clone().into()));
        }
        if !changes.is_empty() {
            result.differences.push(Difference {
                kind: RecordKind::Service,
                ident: nr.to_string(),
                changes,
            });
        }
    }
}

/// What restoring these payloads would add, link and (in overwrite mode) change.
pub fn plan(conn: &Connection, payloads: &[Value]) -> Result<RestorePlan> {
    let (merged, numbers) = merge_payloads(payloads)?;
    let db = db_state(conn)?;
    let mut result = RestorePlan {
        checkouts: numbers,
        ..RestorePlan::default()
    };
    let m = &merged;
    let mut referenced: BTreeSet<String> = m.payers.keys().cloned().collect();
    referenced.extend(m.venues.values().filter_map(|v| v.payer.clone()));
    referenced.extend(m.requests.values().filter_map(|r| r.payer.clone()));
    referenced.extend(m.payments.values().filter_map(|z| z.payer.clone()));
    referenced.extend(m.services.values().filter_map(|s| s.payer.clone()));
    referenced.extend(m.payers.values().filter_map(|p| p.parent.clone()));
    result.add_payers = referenced
        .into_iter()
        .filter(|s| !s.is_empty() && !db.payers.contains_key(s))
        .collect();
    result.add_venues = m
        .venues
        .keys()
        .filter(|n| !db.venues.contains_key(*n))
        .cloned()
        .collect();
    plan_requests(m, &db, &mut result);
    plan_payments(m, &db, &mut result);
    plan_services(m, &db, &mut result);
    result.merged = merged;
    Ok(result)
}

// ---------------------------------------------------------------- applying

fn id_of<'a>(ids: &'a BTreeMap<String, String>, short: Option<&String>, what: &str) -> Result<&'a String> {
    short
        .and_then(|s| ids.get(s))
        .ok_or_else(|| DomainError::Invalid(format!("Check-out-Daten unvollständig ({what} ohne Zahler).")))
}

struct Ids {
    payers: BTreeMap<String, String>,
    venues: BTreeMap<String, String>,
    requests: BTreeMap<i64, String>,
    payments: BTreeMap<String, String>,
}

impl Ids {
    /// Add the missing request entries of a service.
    fn add_items(&self, conn: &Connection, service_id: &str, reqs: &[(i64, i64)]) -> Result<()> {
        let mut stmt = conn.prepare("SELECT request_id FROM request_item WHERE service_id = ?1")?;
        let mut existing: BTreeSet<String> = stmt
            .query_map([service_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for (nr, amount) in reqs {
            if let Some(rid) = self.requests.get(nr)
                && existing.insert(rid.clone())
            {
                repo::insert(
                    conn,
                    "request_item",
                    values![
                        ("request_id", rid.clone()),
                        ("service_id", service_id.to_owned()),
                        ("amount_cents", *amount)
                    ],
                )?;
            }
        }
        Ok(())
    }
}

fn add_records(conn: &Connection, p: &RestorePlan, db: &DbState) -> Result<Ids> {
    let (payers, venues) = add_payers_and_venues(conn, p, db)?;
    let (requests, payments) = add_requests_and_payments(conn, p, db, &payers)?;
    Ok(Ids {
        payers,
        venues,
        requests,
        payments,
    })
}

type IdMap = BTreeMap<String, String>;

fn add_payers_and_venues(conn: &Connection, p: &RestorePlan, db: &DbState) -> Result<(IdMap, IdMap)> {
    let m = &p.merged;
    let mut payers = db.payers.clone();
    for short in &p.add_payers {
        let name = m
            .payers
            .get(short)
            .and_then(|r| r.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| short.clone());
        let id =
            repo::insert(conn, "payer", values![("short_name", short.clone()), ("name", name)])?.unwrap_or_default();
        payers.insert(short.clone(), id);
    }
    for short in &p.add_payers {
        if let Some(parent) = m
            .payers
            .get(short)
            .and_then(|r| r.parent.as_ref())
            .filter(|s| !s.is_empty())
            && let (Some(parent_id), Some(id)) = (payers.get(parent), payers.get(short))
        {
            repo::update(conn, "payer", id, values![("parent_id", parent_id.clone())])?;
        }
    }
    let mut venues = db.venues.clone();
    for name in &p.add_venues {
        let Some(v) = m.venues.get(name) else { continue };
        let payer = id_of(&payers, v.payer.as_ref(), "Ort")?.clone();
        let settlement = v
            .settlement
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "form".to_owned());
        let id = repo::insert(
            conn,
            "venue",
            values![
                ("name", name.clone()),
                ("full_name", v.full_name.clone()),
                ("municipality", v.municipality.clone()),
                ("default_payer_id", payer),
                ("default_settlement", settlement),
            ],
        )?
        .unwrap_or_default();
        venues.insert(name.clone(), id);
    }
    Ok((payers, venues))
}

fn add_requests_and_payments(
    conn: &Connection,
    p: &RestorePlan,
    db: &DbState,
    payers: &IdMap,
) -> Result<(BTreeMap<i64, String>, IdMap)> {
    let m = &p.merged;
    let mut requests: BTreeMap<i64, String> = db.requests.iter().map(|(nr, r)| (*nr, r.id.clone())).collect();
    for nr in &p.add_requests {
        let Some(r) = m.requests.get(nr) else { continue };
        let origin = r
            .origin
            .clone()
            .filter(|o| !o.is_empty())
            .unwrap_or_else(|| "imported".to_owned());
        let id = repo::insert(
            conn,
            "pay_request",
            values![
                ("number", *nr),
                ("payer_id", id_of(payers, r.payer.as_ref(), "Anforderung")?.clone()),
                ("period", r.period.clone()),
                ("status", r.status.clone()),
                ("submitted_on", r.submitted_on.clone()),
                ("origin", origin),
                ("form_type", r.form_type.clone()),
                ("part", r.part),
                ("parts", r.parts),
                ("seq", r.seq),
            ],
        )?
        .unwrap_or_default();
        requests.insert(*nr, id);
    }
    let mut payments: BTreeMap<String, String> = db.payments.iter().map(|(k, z)| (k.clone(), z.id.clone())).collect();
    for key in &p.add_payments {
        let Some(z) = m.payments.get(key) else { continue };
        let fresh = new_id();
        // keeps the printed key, so re-importing finds it again
        let id = format!("{}{}", &fresh[..fresh.len() - 10], key.to_lowercase());
        repo::insert(
            conn,
            "payment",
            values![
                ("id", id.clone()),
                ("received_on", z.received_on.clone()),
                ("amount_cents", z.amount),
                ("method", z.method.clone()),
                ("payer_id", z.payer.as_ref().and_then(|s| payers.get(s)).cloned()),
                ("reference", z.reference.clone()),
                ("note", z.note.clone()),
                ("origin", "imported"),
            ],
        )?;
        payments.insert(key.clone(), id);
    }
    Ok((requests, payments))
}

fn overwrite_differences(conn: &Connection, p: &RestorePlan, db: &DbState, ids: &Ids) -> Result<()> {
    let m = &p.merged;
    for d in &p.differences {
        match d.kind {
            RecordKind::Service => {
                let nr: i64 = d.ident.parse().unwrap_or_default();
                let (Some(row), Some(s)) = (db.service(nr), m.services.get(&nr)) else {
                    continue;
                };
                let Some(venue_id) = ids.venues.get(&s.venue) else {
                    continue;
                };
                let deleted_at = s.deleted.then(|| {
                    row.deleted_at
                        .clone()
                        .unwrap_or_else(|| Timestamp::now().as_str().to_owned())
                });
                repo::update(
                    conn,
                    "service",
                    &row.id,
                    values![
                        ("date", s.date.clone()),
                        ("start_time", s.time.clone()),
                        ("venue_id", venue_id.clone()),
                        ("payer_id", id_of(&ids.payers, s.payer.as_ref(), "Dienst")?.clone()),
                        ("fee_cents", s.fee),
                        ("settlement", s.settlement.clone()),
                        ("note", s.note.clone()),
                        (
                            "payment_id",
                            s.payment.as_ref().and_then(|k| ids.payments.get(k)).cloned()
                        ),
                        ("deleted_at", deleted_at),
                    ],
                )?;
                ids.add_items(conn, &row.id, &s.requests)?;
            }
            RecordKind::Request => {
                let nr: i64 = d.ident.parse().unwrap_or_default();
                let (Some(r), Some(id)) = (m.requests.get(&nr), ids.requests.get(&nr)) else {
                    continue;
                };
                repo::update(
                    conn,
                    "pay_request",
                    id,
                    values![
                        ("payer_id", id_of(&ids.payers, r.payer.as_ref(), "Anforderung")?.clone()),
                        ("period", r.period.clone()),
                        ("status", r.status.clone()),
                        ("submitted_on", r.submitted_on.clone()),
                        ("form_type", r.form_type.clone()),
                        ("part", r.part),
                        ("parts", r.parts),
                        ("seq", r.seq),
                        ("deleted_at", None::<String>),
                    ],
                )?;
            }
            RecordKind::Payment => {
                let (Some(z), Some(id)) = (m.payments.get(&d.ident), ids.payments.get(&d.ident)) else {
                    continue;
                };
                repo::update(
                    conn,
                    "payment",
                    id,
                    values![
                        ("received_on", z.received_on.clone()),
                        ("amount_cents", z.amount),
                        ("method", z.method.clone()),
                        ("reference", z.reference.clone()),
                    ],
                )?;
            }
        }
    }
    Ok(())
}

/// Apply a freshly computed plan (inside the caller's transaction). Returns the plan that was applied.
pub fn apply(conn: &Connection, payloads: &[Value], overwrite: bool) -> Result<RestorePlan> {
    let p = plan(conn, payloads)?;
    let m = &p.merged;
    let db = db_state(conn)?;
    let ids = add_records(conn, &p, &db)?;

    for nr in &p.add_services {
        let Some(s) = m.services.get(nr) else { continue };
        let Some(venue_id) = ids.venues.get(&s.venue) else {
            return invalid(format!("Check-out-Daten unvollständig (Ort „{}“ fehlt).", s.venue));
        };
        let sid = repo::insert(
            conn,
            "service",
            values![
                ("number", *nr),
                ("date", s.date.clone()),
                ("start_time", s.time.clone()),
                ("venue_id", venue_id.clone()),
                ("payer_id", id_of(&ids.payers, s.payer.as_ref(), "Dienst")?.clone()),
                ("fee_cents", s.fee),
                ("settlement", s.settlement.clone()),
                ("note", s.note.clone()),
                (
                    "payment_id",
                    s.payment.as_ref().and_then(|k| ids.payments.get(k)).cloned()
                ),
            ],
        )?
        .unwrap_or_default();
        ids.add_items(conn, &sid, &s.requests)?;
    }

    // additive links on existing services (both modes)
    for (nr, row) in &db.services {
        let Some(s) = m.services.get(nr) else { continue };
        if row.deleted_at.is_some() {
            continue;
        }
        if let Some(zkey) = &s.payment
            && row.live_payment_id.is_none()
            && let Some(pid) = ids.payments.get(zkey)
        {
            repo::update(conn, "service", &row.id, values![("payment_id", pid.clone())])?;
        }
        ids.add_items(conn, &row.id, &s.requests)?;
    }

    if overwrite {
        overwrite_differences(conn, &p, &db, &ids)?;
    }
    for key in m.payments.keys() {
        if let Some(pid) = ids.payments.get(key) {
            refresh_payer(conn, pid)?;
        }
    }
    Ok(p)
}
