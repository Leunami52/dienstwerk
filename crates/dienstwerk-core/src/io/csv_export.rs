//! CSV export in exactly the import format (`CSV_IMPORT_GUIDE.md`), so a round trip always works. The text is
//! identical to the Python version's (`;` as separator, `\n` line ends, quotes only where needed).

use rusqlite::Connection;

use crate::domain::Result;
use crate::input::fmt_amount_csv;
use crate::model::ServiceView;
use crate::types::{Cents, PaymentMethod, RequestStatus, Settlement};

pub const SERVICE_HEADER: [&str; 14] = [
    "nr",
    "date",
    "time",
    "venue",
    "fee",
    "payer",
    "settlement",
    "requested",
    "request_group",
    "paid_on",
    "payment_method",
    "payment_ref",
    "payment_group",
    "note",
];
pub const VENUE_HEADER: [&str; 10] = [
    "venue",
    "full_name",
    "municipality",
    "payer",
    "payer_name",
    "parent_payer",
    "fee",
    "time",
    "settlement",
    "note",
];

fn settlement_out(s: Settlement) -> &'static str {
    match s {
        Settlement::Form => "formular",
        Settlement::Cash => "bar",
    }
}

fn method_out(m: Option<PaymentMethod>) -> &'static str {
    match m {
        Some(PaymentMethod::Transfer) => "bank",
        Some(PaymentMethod::Cash) => "bar",
        _ => "",
    }
}

fn to_text(rows: &[Vec<String>]) -> Result<String> {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b';')
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    for row in rows {
        writer
            .write_record(row)
            .map_err(|e| crate::domain::DomainError::Invalid(e.to_string()))?;
    }
    let bytes = writer
        .into_inner()
        .map_err(|e| crate::domain::DomainError::Invalid(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| crate::domain::DomainError::Invalid(e.to_string()))
}

pub fn services_csv(conn: &Connection) -> Result<String> {
    services_csv_of(ServiceView::all(conn)?)
}

/// The same table for some services only (e.g. the filtered list), in the given order – it can be imported
/// again like `services.csv`.
pub fn services_csv_of(services: impl IntoIterator<Item = ServiceView>) -> Result<String> {
    let mut rows = vec![SERVICE_HEADER.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()];
    for r in services {
        let (mut requested, mut request_group) = (String::new(), String::new());
        if r.fee > Cents::ZERO && r.request_status == Some(RequestStatus::Submitted) {
            requested = r.requested_on.map_or_else(|| "x".to_owned(), |d| d.german());
            request_group = format!("R{}", r.request_number.unwrap_or_default());
        }
        let (mut paid_on, mut method, mut reference, mut payment_group) =
            (String::new(), "", String::new(), String::new());
        if r.fee > Cents::ZERO
            && let Some(pid) = &r.payment_id
        {
            paid_on = r.paid_on.map_or_else(|| "x".to_owned(), |d| d.german());
            method = method_out(r.payment_method);
            reference = r.payment_reference.clone().unwrap_or_default();
            let start = pid.len().saturating_sub(12);
            payment_group = format!("Z-{}", &pid[start..]);
        }
        rows.push(vec![
            r.number.to_string(),
            r.date.german(),
            r.start_time.map(|t| t.text()).unwrap_or_default(),
            r.venue_name,
            fmt_amount_csv(r.fee),
            r.payer_short,
            settlement_out(r.settlement).to_owned(),
            requested,
            request_group,
            paid_on,
            method.to_owned(),
            reference,
            payment_group,
            r.note.unwrap_or_default(),
        ]);
    }
    to_text(&rows)
}

pub fn venues_csv(conn: &Connection) -> Result<String> {
    let mut rows = vec![VENUE_HEADER.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()];
    let mut stmt = conn.prepare(
        "SELECT v.name, v.full_name, v.municipality, p.short_name, p.name, pp.short_name, v.default_fee_cents, \
                v.default_time, v.default_settlement, v.note \
         FROM venue v JOIN payer p ON p.id = v.default_payer_id LEFT JOIN payer pp ON pp.id = p.parent_id \
         WHERE v.deleted_at IS NULL ORDER BY v.name",
    )?;
    let found = stmt.query_map([], |r| {
        Ok(vec![
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            r.get::<_, Option<Cents>>(6)?.map(fmt_amount_csv).unwrap_or_default(),
            r.get::<_, Option<String>>(7)?.unwrap_or_default(),
            settlement_out(r.get(8)?).to_owned(),
            r.get::<_, Option<String>>(9)?.unwrap_or_default(),
        ])
    })?;
    for row in found {
        rows.push(row?);
    }
    to_text(&rows)
}
