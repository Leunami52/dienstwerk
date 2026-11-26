//! Typed rows of every table and of the view `v_service`.
//!
//! Reading a row checks every value (dates, vocabularies, amounts); a value the schema doesn't allow is an error.
//! The sync merge works on raw columns instead (like the Python version), so it never depends on these types.

use rusqlite::{Connection, Row};

use crate::db::Result;
use crate::types::{
    Cents, CheckoutChange, CheckoutKind, Date, FormType, PaymentMethod, PaymentOrigin, RequestOrigin, RequestStatus,
    ServiceStatus, Settlement, TimeOfDay, Timestamp,
};

/// Rows that can be read from their table with `SELECT *`.
pub trait TableRow: Sized {
    const TABLE: &'static str;
    /// Primary key order used by [`load_all`].
    const ORDER_BY: &'static str;
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self>;
}

/// Every row of a table (soft-deleted ones included), in primary-key order.
pub fn load_all<T: TableRow>(conn: &Connection) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM {} ORDER BY {}", T::TABLE, T::ORDER_BY))?;
    let rows = stmt.query_map([], T::from_row)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn flag(row: &Row<'_>, column: &str) -> rusqlite::Result<bool> {
    Ok(row.get::<_, i64>(column)? != 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub key: String,
    /// JSON text.
    pub value: String,
    pub updated_at: Timestamp,
}

impl TableRow for Setting {
    const TABLE: &'static str = "setting";
    const ORDER_BY: &'static str = "key";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Setting {
            key: row.get("key")?,
            value: row.get("value")?,
            updated_at: row.get("updated_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payer {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub parent_id: Option<String>,
    pub default_fee: Option<Cents>,
    pub active: bool,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl TableRow for Payer {
    const TABLE: &'static str = "payer";
    const ORDER_BY: &'static str = "id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Payer {
            id: row.get("id")?,
            name: row.get("name")?,
            short_name: row.get("short_name")?,
            parent_id: row.get("parent_id")?,
            default_fee: row.get("default_fee_cents")?,
            active: flag(row, "active")?,
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Venue {
    pub id: String,
    pub name: String,
    pub full_name: Option<String>,
    pub municipality: Option<String>,
    pub default_payer_id: String,
    pub default_fee: Option<Cents>,
    pub default_time: Option<TimeOfDay>,
    pub default_settlement: Settlement,
    pub active: bool,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl TableRow for Venue {
    const TABLE: &'static str = "venue";
    const ORDER_BY: &'static str = "id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Venue {
            id: row.get("id")?,
            name: row.get("name")?,
            full_name: row.get("full_name")?,
            municipality: row.get("municipality")?,
            default_payer_id: row.get("default_payer_id")?,
            default_fee: row.get("default_fee_cents")?,
            default_time: row.get("default_time")?,
            default_settlement: row.get("default_settlement")?,
            active: flag(row, "active")?,
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    pub id: String,
    pub received_on: Option<Date>,
    pub amount: Cents,
    pub method: PaymentMethod,
    pub payer_id: Option<String>,
    pub reference: Option<String>,
    pub origin: PaymentOrigin,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl TableRow for Payment {
    const TABLE: &'static str = "payment";
    const ORDER_BY: &'static str = "id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Payment {
            id: row.get("id")?,
            received_on: row.get("received_on")?,
            amount: row.get("amount_cents")?,
            method: row.get("method")?,
            payer_id: row.get("payer_id")?,
            reference: row.get("reference")?,
            origin: row.get("origin")?,
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: String,
    pub number: i64,
    pub date: Date,
    pub start_time: Option<TimeOfDay>,
    pub venue_id: String,
    pub payer_id: String,
    pub fee: Cents,
    pub payment_id: Option<String>,
    pub note: Option<String>,
    pub settlement: Settlement,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl TableRow for Service {
    const TABLE: &'static str = "service";
    const ORDER_BY: &'static str = "number";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Service {
            id: row.get("id")?,
            number: row.get("number")?,
            date: row.get("date")?,
            start_time: row.get("start_time")?,
            venue_id: row.get("venue_id")?,
            payer_id: row.get("payer_id")?,
            fee: row.get("fee_cents")?,
            payment_id: row.get("payment_id")?,
            note: row.get("note")?,
            settlement: row.get("settlement")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayRequest {
    pub id: String,
    pub number: i64,
    pub payer_id: String,
    /// `YYYY-MM`; for a quarterly form the first month of the quarter.
    pub period: String,
    pub status: RequestStatus,
    pub submitted_on: Option<Date>,
    pub origin: RequestOrigin,
    pub file_name: Option<String>,
    pub file_sha256: Option<String>,
    pub template_id: Option<String>,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
    /// Options the form was generated with (JSON text).
    pub form_json: Option<String>,
    pub form_type: FormType,
    pub part: Option<i64>,
    pub parts: Option<i64>,
    /// Two-day forms: running number per payer and year.
    pub seq: Option<i64>,
}

impl TableRow for PayRequest {
    const TABLE: &'static str = "pay_request";
    const ORDER_BY: &'static str = "number";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(PayRequest {
            id: row.get("id")?,
            number: row.get("number")?,
            payer_id: row.get("payer_id")?,
            period: row.get("period")?,
            status: row.get("status")?,
            submitted_on: row.get("submitted_on")?,
            origin: row.get("origin")?,
            file_name: row.get("file_name")?,
            file_sha256: row.get("file_sha256")?,
            template_id: row.get("template_id")?,
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
            form_json: row.get("form_json")?,
            form_type: row.get("form_type")?,
            part: row.get("part")?,
            parts: row.get("parts")?,
            seq: row.get("seq")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestItem {
    pub request_id: String,
    pub service_id: String,
    pub amount: Cents,
    pub created_at: Timestamp,
}

impl TableRow for RequestItem {
    const TABLE: &'static str = "request_item";
    const ORDER_BY: &'static str = "request_id, service_id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(RequestItem {
            request_id: row.get("request_id")?,
            service_id: row.get("service_id")?,
            amount: row.get("amount_cents")?,
            created_at: row.get("created_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub id: String,
    pub number: i64,
    pub kind: CheckoutKind,
    /// JSON list of the check-outs a combined check-out was made from.
    pub source_checkout_ids: Option<String>,
    pub file_name: String,
    pub file_sha256: String,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl TableRow for Checkout {
    const TABLE: &'static str = "checkout";
    const ORDER_BY: &'static str = "number";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Checkout {
            id: row.get("id")?,
            number: row.get("number")?,
            kind: row.get("kind")?,
            source_checkout_ids: row.get("source_checkout_ids")?,
            file_name: row.get("file_name")?,
            file_sha256: row.get("file_sha256")?,
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutItem {
    pub checkout_id: String,
    pub service_id: String,
    pub change: CheckoutChange,
    pub snapshot_json: String,
    pub snapshot_hash: String,
}

impl TableRow for CheckoutItem {
    const TABLE: &'static str = "checkout_item";
    const ORDER_BY: &'static str = "checkout_id, service_id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(CheckoutItem {
            checkout_id: row.get("checkout_id")?,
            service_id: row.get("service_id")?,
            change: row.get("change")?,
            snapshot_json: row.get("snapshot_json")?,
            snapshot_hash: row.get("snapshot_hash")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeLog {
    pub id: String,
    pub happened_at: Timestamp,
    pub device: String,
    pub details_json: String,
    pub acknowledged: bool,
}

impl TableRow for MergeLog {
    const TABLE: &'static str = "merge_log";
    const ORDER_BY: &'static str = "id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(MergeLog {
            id: row.get("id")?,
            happened_at: row.get("happened_at")?,
            device: row.get("device")?,
            details_json: row.get("details_json")?,
            acknowledged: flag(row, "acknowledged")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationLog {
    pub id: String,
    pub parent_id: Option<String>,
    /// JSON list of generations merged into this one.
    pub merged_ids: Option<String>,
    pub device: String,
    pub written_at: Timestamp,
}

impl TableRow for GenerationLog {
    const TABLE: &'static str = "generation_log";
    const ORDER_BY: &'static str = "id";
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(GenerationLog {
            id: row.get("id")?,
            parent_id: row.get("parent_id")?,
            merged_ids: row.get("merged_ids")?,
            device: row.get("device")?,
            written_at: row.get("written_at")?,
        })
    }
}

// ---------------------------------------------------------------- view v_service

/// A service with its venue, payer, payment and current request, and its derived status (view `v_service`).
/// Soft-deleted services are not part of the view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceView {
    pub id: String,
    pub number: i64,
    pub date: Date,
    pub start_time: Option<TimeOfDay>,
    pub fee: Cents,
    pub note: Option<String>,
    pub settlement: Settlement,
    pub venue_id: String,
    pub venue_name: String,
    pub payer_id: String,
    pub payer_short: String,
    pub payer_name: String,
    pub payment_id: Option<String>,
    pub paid_on: Option<Date>,
    pub payment_method: Option<PaymentMethod>,
    pub payment_reference: Option<String>,
    pub request_id: Option<String>,
    pub request_number: Option<i64>,
    pub request_status: Option<RequestStatus>,
    pub requested_on: Option<Date>,
    pub status: ServiceStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl ServiceView {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(ServiceView {
            id: row.get("id")?,
            number: row.get("number")?,
            date: row.get("date")?,
            start_time: row.get("start_time")?,
            fee: row.get("fee_cents")?,
            note: row.get("note")?,
            settlement: row.get("settlement")?,
            venue_id: row.get("venue_id")?,
            venue_name: row.get("venue_name")?,
            payer_id: row.get("payer_id")?,
            payer_short: row.get("payer_short")?,
            payer_name: row.get("payer_name")?,
            payment_id: row.get("payment_id")?,
            paid_on: row.get("paid_on")?,
            payment_method: row.get("payment_method")?,
            payment_reference: row.get("payment_reference")?,
            request_id: row.get("request_id")?,
            request_number: row.get("request_number")?,
            request_status: row.get("request_status")?,
            requested_on: row.get("requested_on")?,
            status: row.get("status")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    /// All active services, ordered by number.
    pub fn all(conn: &Connection) -> Result<Vec<ServiceView>> {
        let mut stmt = conn.prepare("SELECT * FROM v_service ORDER BY number")?;
        let rows = stmt
            .query_map([], ServiceView::from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}
