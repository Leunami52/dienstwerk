//! Archival check-outs (port of `domain/checkouts.py`, DESIGN.md §8.2): what gets printed, and the data needed
//! to restore it.
//!
//! Every check-out stores a frozen *snapshot* per service (the service with its venue, payer, payment and
//! requests, exactly as printed). Deltas compare current snapshots with the latest checked-out ones, by hash –
//! so snapshots must be byte-identical to the Python version's, or every service would look changed.
//! The *payload* is a compact, self-contained form of a check-out's data. It is embedded in the PDF, written
//! as JSON next to it, and printed as QR codes, so that paper alone suffices for a restore.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, Row};
use serde::Serialize;
use serde::ser::SerializeMap;
use serde_json::{Value, json};

use super::{Result, invalid, repo};
use crate::fsutil::atomic_write;
use crate::types::{CheckoutChange, CheckoutKind, Timestamp};
use crate::values;

pub const PAYLOAD_FORMAT: &str = "dwco";
/// Check-outs written until 1.1 ("Dienstbuch") – still restorable.
pub const LEGACY_PAYLOAD_FORMATS: &[&str] = &["dbco"];
/// v3 (1.2): requests carry the two-day number; v2 (1.1): form type and part; v1/v2 are still read.
pub const PAYLOAD_VERSION: i64 = 3;

pub fn kind_label(kind: CheckoutKind) -> &'static str {
    match kind {
        CheckoutKind::Full => "vollständig",
        CheckoutKind::Delta => "neu und geändert",
        CheckoutKind::Combined => "Rekonstruktion",
    }
}

pub fn change_label(change: CheckoutChange) -> &'static str {
    match change {
        CheckoutChange::New => "neu",
        CheckoutChange::Changed => "geändert",
        CheckoutChange::Removed => "gelöscht",
        CheckoutChange::Unchanged => "",
    }
}

/// One-letter code of a change in the payload.
pub fn change_code(change: CheckoutChange) -> &'static str {
    match change {
        CheckoutChange::New => "n",
        CheckoutChange::Changed => "c",
        CheckoutChange::Removed => "r",
        CheckoutChange::Unchanged => "u",
    }
}

pub fn change_from_code(code: &str) -> Option<CheckoutChange> {
    CheckoutChange::ALL.iter().copied().find(|c| change_code(*c) == code)
}

/// Short, stable identifier of a payment for paper (random part of its UUID).
pub fn payment_key(payment_id: &str) -> String {
    let compact: String = payment_id.chars().filter(|c| *c != '-').collect();
    let start = compact.len().saturating_sub(10);
    compact[start..].to_uppercase()
}

/// Compact JSON with sorted keys, as Python's `json.dumps(…, sort_keys=True, separators=(",", ":"))`.
pub fn canonical(value: &Value) -> String {
    value.to_string() // serde_json's maps are sorted (no `preserve_order`), output is compact
}

pub fn snapshot_hash(snapshot: &Value) -> String {
    crate::forms::sha256_hex(canonical(snapshot).as_bytes())
}

fn json_of(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::from(i),
        ValueRef::Real(f) => Value::from(f),
        ValueRef::Text(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::from(b.to_vec()),
    }
}

fn col(row: &Row<'_>, name: &str) -> rusqlite::Result<Value> {
    Ok(json_of(row.get_ref(name)?))
}

// ---------------------------------------------------------------- snapshots

fn request_entries(conn: &Connection) -> Result<BTreeMap<String, Vec<Value>>> {
    let mut stmt = conn.prepare(
        "SELECT i.service_id, i.amount_cents, r.number, r.period, r.status, r.submitted_on, r.origin, \
         r.form_type, r.part, r.parts, r.seq, \
         rp.short_name AS payer FROM request_item i JOIN pay_request r ON r.id = i.request_id AND r.deleted_at IS NULL \
         JOIN payer rp ON rp.id = r.payer_id ORDER BY r.number",
    )?;
    let mut requests: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let rows = stmt.query_map([], |r| {
        let mut entry = json!({
            "nr": col(r, "number")?, "payer": col(r, "payer")?, "period": col(r, "period")?,
            "status": col(r, "status")?, "submitted_on": col(r, "submitted_on")?, "origin": col(r, "origin")?,
            "amount": col(r, "amount_cents")?,
        });
        let form_type: String = r.get("form_type")?;
        if let Some(map) = entry.as_object_mut() {
            // only then – keeps snapshots of monthly requests unchanged
            if form_type == "quarter" {
                map.insert("form".into(), "quarter".into());
                map.insert("part".into(), col(r, "part")?);
                map.insert("parts".into(), col(r, "parts")?);
            } else if form_type == "twoday" {
                map.insert("form".into(), "twoday".into());
                map.insert("seq".into(), col(r, "seq")?);
            }
        }
        Ok((r.get::<_, String>("service_id")?, entry))
    })?;
    for row in rows {
        let (service_id, entry) = row?;
        requests.entry(service_id).or_default().push(entry);
    }
    Ok(requests)
}

/// Current snapshot of every service (deleted ones included, flagged), in the database's order.
pub fn service_snapshots(conn: &Connection) -> Result<Vec<(String, Value)>> {
    let mut requests = request_entries(conn)?;
    let mut stmt = conn.prepare(
        "SELECT s.*, v.name AS v_name, v.full_name AS v_full, v.municipality AS v_municipality, \
          v.default_settlement AS v_settlement, vp.short_name AS v_payer, vp.name AS v_payer_name, \
          p.short_name AS p_short, p.name AS p_name, pp.short_name AS p_parent, \
          pm.id AS pm_id, pm.received_on AS pm_received, pm.amount_cents AS pm_amount, pm.method AS pm_method, \
          pm.reference AS pm_reference, pm.note AS pm_note, pmp.short_name AS pm_payer \
         FROM service s JOIN venue v ON v.id = s.venue_id JOIN payer vp ON vp.id = v.default_payer_id \
         JOIN payer p ON p.id = s.payer_id LEFT JOIN payer pp ON pp.id = p.parent_id \
         LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL \
         LEFT JOIN payer pmp ON pmp.id = pm.payer_id",
    )?;
    let rows = stmt.query_map([], |s| {
        let id: String = s.get("id")?;
        let payment_id: Option<String> = s.get("pm_id")?;
        let payment = match payment_id {
            None => Value::Null,
            Some(pid) => json!({
                "key": payment_key(&pid), "received_on": col(s, "pm_received")?, "amount": col(s, "pm_amount")?,
                "method": col(s, "pm_method")?, "reference": col(s, "pm_reference")?, "note": col(s, "pm_note")?,
                "payer": col(s, "pm_payer")?,
            }),
        };
        let deleted: Option<String> = s.get("deleted_at")?;
        let snapshot = json!({
            "nr": col(s, "number")?, "date": col(s, "date")?, "time": col(s, "start_time")?,
            "fee": col(s, "fee_cents")?, "settlement": col(s, "settlement")?, "note": col(s, "note")?,
            "deleted": deleted.is_some(),
            "venue": {
                "name": col(s, "v_name")?, "full_name": col(s, "v_full")?, "municipality": col(s, "v_municipality")?,
                "payer": col(s, "v_payer")?, "payer_name": col(s, "v_payer_name")?,
                "settlement": col(s, "v_settlement")?,
            },
            "payer": {"short": col(s, "p_short")?, "name": col(s, "p_name")?, "parent": col(s, "p_parent")?},
            "payment": payment,
        });
        Ok((id, snapshot))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, mut snapshot) = row?;
        if let Some(map) = snapshot.as_object_mut() {
            map.insert(
                "requests".into(),
                Value::Array(requests.remove(&id).unwrap_or_default()),
            );
        }
        out.push((id, snapshot));
    }
    Ok(out)
}

/// service id → (hash, snapshot) of its most recent check-out.
fn latest_checked(conn: &Connection) -> Result<BTreeMap<String, (String, Value)>> {
    let mut stmt = conn.prepare(
        "SELECT ci.service_id, ci.snapshot_hash, ci.snapshot_json FROM checkout_item ci \
         JOIN checkout c ON c.id = ci.checkout_id WHERE c.deleted_at IS NULL ORDER BY c.number",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    let mut latest = BTreeMap::new();
    for row in rows {
        let (service_id, hash, text) = row?;
        let snapshot: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        latest.insert(service_id, (hash, snapshot));
    }
    Ok(latest)
}

/// One service in a check-out.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub service_id: String,
    pub change: CheckoutChange,
    pub snapshot: Value,
}

impl Item {
    pub fn hash(&self) -> String {
        snapshot_hash(&self.snapshot)
    }

    pub fn number(&self) -> i64 {
        self.snapshot.get("nr").and_then(Value::as_i64).unwrap_or_default()
    }
}

fn is_deleted(snapshot: &Value) -> bool {
    snapshot.get("deleted").and_then(Value::as_bool).unwrap_or(false)
}

/// The services a new check-out of this kind would contain (combined: the given earlier check-outs).
pub fn plan(conn: &Connection, kind: CheckoutKind, source_ids: &[String]) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    match kind {
        CheckoutKind::Full | CheckoutKind::Delta => {
            let latest = latest_checked(conn)?;
            for (sid, snap) in service_snapshots(conn)? {
                let prev = latest.get(&sid);
                if is_deleted(&snap) {
                    if kind == CheckoutKind::Delta && prev.is_some_and(|(_, p)| !is_deleted(p)) {
                        items.push(Item {
                            service_id: sid,
                            change: CheckoutChange::Removed,
                            snapshot: snap,
                        });
                    }
                    continue;
                }
                let change = match prev {
                    None => CheckoutChange::New,
                    Some((hash, _)) if *hash != snapshot_hash(&snap) => CheckoutChange::Changed,
                    Some(_) => CheckoutChange::Unchanged,
                };
                if kind == CheckoutKind::Full || change != CheckoutChange::Unchanged {
                    items.push(Item {
                        service_id: sid,
                        change,
                        snapshot: snap,
                    });
                }
            }
        }
        CheckoutKind::Combined => {
            if source_ids.is_empty() {
                return invalid("Bitte mindestens einen früheren Check-out auswählen.");
            }
            let placeholders = vec!["?"; source_ids.len()].join(", ");
            let mut stmt = conn.prepare(&format!(
                "SELECT ci.service_id, ci.change, ci.snapshot_json FROM checkout_item ci \
                 JOIN checkout c ON c.id = ci.checkout_id \
                 WHERE c.id IN ({placeholders}) AND c.deleted_at IS NULL ORDER BY c.number"
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(source_ids), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, CheckoutChange>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            // newest wins per service, in order of first appearance (like a Python dict)
            let mut by_service: Vec<Item> = Vec::new();
            for row in rows {
                let (service_id, change, text) = row?;
                let snapshot: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let item = Item {
                    service_id,
                    change,
                    snapshot,
                };
                match by_service.iter_mut().find(|i| i.service_id == item.service_id) {
                    Some(existing) => *existing = item,
                    None => by_service.push(item),
                }
            }
            items = by_service;
        }
    }
    items.sort_by_key(Item::number);
    Ok(items)
}

pub fn pending_changes(conn: &Connection) -> Result<usize> {
    Ok(plan(conn, CheckoutKind::Delta, &[])?.len())
}

// ---------------------------------------------------------------- payload

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn truthy(v: Option<&String>) -> bool {
    v.is_some_and(|s| !s.is_empty())
}

/// Payers of a payload: short → (name, parent), filled in from the best information seen.
#[derive(Default)]
struct Payers(BTreeMap<String, (String, Option<String>)>);

impl Payers {
    fn add(&mut self, short: Option<String>, name: Option<String>, parent: Option<String>) {
        let Some(short) = short.filter(|s| !s.is_empty()) else {
            return;
        };
        let known = self.0.get(&short);
        let update = match known {
            None => true,
            Some((known_name, known_parent)) => {
                (truthy(name.as_ref()) && *known_name == short)
                    || (truthy(parent.as_ref()) && known_parent.as_ref().is_none_or(String::is_empty))
            }
        };
        if update {
            let new_name = if truthy(name.as_ref()) {
                name
            } else {
                known.map(|k| k.0.clone())
            }
            .unwrap_or_else(|| short.clone());
            let new_parent = if truthy(parent.as_ref()) {
                parent
            } else {
                known.and_then(|k| k.1.clone())
            };
            self.0.insert(short, (new_name, new_parent));
        }
    }
}

/// The compact, self-contained data of a check-out.
pub fn build_payload(
    number: i64,
    kind: CheckoutKind,
    created_at: &str,
    source_numbers: &[i64],
    items: &[Item],
) -> Value {
    let mut payers = Payers::default();
    let mut venues: BTreeMap<String, Value> = BTreeMap::new();
    let mut reqs: BTreeMap<i64, Value> = BTreeMap::new();
    let mut pays: BTreeMap<String, Value> = BTreeMap::new();
    let mut services = Vec::new();
    let null = Value::Null;
    for it in items {
        let s = &it.snapshot;
        let get = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
        let payer = s.get("payer").unwrap_or(&null);
        payers.add(
            text(&get(payer, "short")),
            text(&get(payer, "name")),
            text(&get(payer, "parent")),
        );
        payers.add(text(&get(payer, "parent")), None, None);
        let v = s.get("venue").unwrap_or(&null);
        payers.add(text(&get(v, "payer")), text(&get(v, "payer_name")), None);
        let venue_name = get(v, "name");
        venues.insert(
            text(&venue_name).unwrap_or_default(),
            json!([
                venue_name,
                get(v, "full_name"),
                get(v, "municipality"),
                get(v, "payer"),
                get(v, "settlement")
            ]),
        );
        let requests = s.get("requests").and_then(Value::as_array).cloned().unwrap_or_default();
        for r in &requests {
            payers.add(text(&get(r, "payer")), None, None);
            let form = r.get("form").cloned().unwrap_or_else(|| "month".into());
            reqs.insert(
                r.get("nr").and_then(Value::as_i64).unwrap_or_default(),
                json!([
                    get(r, "nr"),
                    get(r, "payer"),
                    get(r, "period"),
                    get(r, "status"),
                    get(r, "submitted_on"),
                    get(r, "origin"),
                    form,
                    get(r, "part"),
                    get(r, "parts"),
                    get(r, "seq")
                ]),
            );
        }
        let pm = s.get("payment").filter(|p| !p.is_null());
        if let Some(pm) = pm {
            payers.add(text(&get(pm, "payer")), None, None);
            pays.insert(
                text(&get(pm, "key")).unwrap_or_default(),
                json!([
                    get(pm, "key"),
                    get(pm, "received_on"),
                    get(pm, "amount"),
                    get(pm, "method"),
                    get(pm, "payer"),
                    get(pm, "reference"),
                    get(pm, "note")
                ]),
            );
        }
        let links: Vec<Value> = requests
            .iter()
            .map(|r| json!([get(r, "nr"), get(r, "amount")]))
            .collect();
        services.push(json!([
            get(s, "nr"),
            get(s, "date"),
            get(s, "time"),
            venue_name,
            get(payer, "short"),
            get(s, "fee"),
            get(s, "settlement"),
            get(s, "note"),
            pm.map_or(Value::Null, |p| get(p, "key")),
            links,
            change_code(it.change),
            i64::from(is_deleted(s)),
        ]));
    }
    let payer_rows: Vec<Value> = payers
        .0
        .into_iter()
        .map(|(short, (name, parent))| json!([short, name, parent]))
        .collect();
    json!({
        "f": PAYLOAD_FORMAT, "v": PAYLOAD_VERSION,
        "co": [number, kind.as_str(), created_at, source_numbers],
        "P": payer_rows, "V": venues.into_values().collect::<Vec<_>>(),
        "R": reqs.into_values().collect::<Vec<_>>(), "Z": pays.into_values().collect::<Vec<_>>(), "S": services,
    })
}

/// Check that data is a check-out payload this version can read.
pub fn validate_payload(data: &Value) -> Result<()> {
    let format = data.get("f").and_then(Value::as_str);
    if !format.is_some_and(|f| f == PAYLOAD_FORMAT || LEGACY_PAYLOAD_FORMATS.contains(&f)) {
        return invalid("Das sind keine Check-out-Daten von Dienstwerk.");
    }
    if data
        .get("v")
        .and_then(Value::as_i64)
        .is_none_or(|v| v > PAYLOAD_VERSION)
    {
        let shown = data.get("v").map_or_else(|| "None".to_owned(), Value::to_string);
        return invalid(format!(
            "Check-out-Format {shown} wird von dieser Programmversion nicht unterstützt."
        ));
    }
    for key in ["co", "P", "V", "R", "Z", "S"] {
        if !data.get(key).is_some_and(Value::is_array) {
            return invalid(format!("Check-out-Daten unvollständig ({key} fehlt)."));
        }
    }
    Ok(())
}

/// The payload's top-level keys in the order the Python version writes them.
const PAYLOAD_KEYS: [&str; 8] = ["f", "v", "co", "P", "V", "R", "Z", "S"];

struct Ordered<'a>(&'a Value);

impl Serialize for Ordered<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let Some(map) = self.0.as_object() else {
            return self.0.serialize(serializer);
        };
        let mut out = serializer.serialize_map(Some(map.len()))?;
        for key in PAYLOAD_KEYS {
            if let Some(v) = map.get(key) {
                out.serialize_entry(key, v)?;
            }
        }
        for (k, v) in map.iter().filter(|(k, _)| !PAYLOAD_KEYS.contains(&k.as_str())) {
            out.serialize_entry(k, v)?;
        }
        out.end()
    }
}

/// The payload as the JSON file next to the PDF (and the PDF attachment): `json.dumps(…, indent=1)` + newline.
pub fn payload_json(payload: &Value) -> String {
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, serde_json::ser::PrettyFormatter::with_indent(b" "));
    // Serializing a JSON value into memory cannot fail.
    let _ = Ordered(payload).serialize(&mut ser);
    let mut text = String::from_utf8(buf).unwrap_or_default();
    text.push('\n');
    text
}

// ---------------------------------------------------------------- creating

/// A check-out just created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub checkout_id: String,
    pub number: i64,
    pub kind: CheckoutKind,
    pub count: usize,
    pub pdf_file: String,
    pub json_file: String,
}

/// Local date (`YYYY-MM-DD`) of a stored UTC timestamp.
fn local_date(created_at: &Timestamp) -> String {
    created_at.as_str().parse::<jiff::Timestamp>().map_or_else(
        |_| created_at.as_str().get(..10).unwrap_or_default().to_owned(),
        |t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d")
                .to_string()
        },
    )
}

/// Create a check-out: plan it, render the PDF with `render` (+ write the JSON) into the data folder and
/// record its items. Runs in the caller's transaction; on error the files are removed again.
pub fn create(
    conn: &Connection,
    kind: CheckoutKind,
    data_dir: &Path,
    source_ids: &[String],
    render: impl FnOnce(&Value) -> Result<Vec<u8>>,
) -> Result<Created> {
    let items = plan(conn, kind, source_ids)?;
    if items.is_empty() {
        return invalid("Seit dem letzten Check-out hat sich nichts geändert – es gibt nichts Neues zu drucken.");
    }
    let mut source_numbers: Vec<i64> = Vec::new();
    if kind == CheckoutKind::Combined {
        let placeholders = vec!["?"; source_ids.len()].join(", ");
        let mut stmt = conn.prepare(&format!(
            "SELECT number FROM checkout WHERE id IN ({placeholders}) ORDER BY number"
        ))?;
        source_numbers = stmt
            .query_map(rusqlite::params_from_iter(source_ids), |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    let number = repo::next_number(conn, "checkout")?;
    let created_at = Timestamp::now();
    let payload = build_payload(number, kind, created_at.as_str(), &source_numbers, &items);
    let pdf = render(&payload)?;
    let date = local_date(&created_at);
    let stem = format!(
        "checkouts/{}/checkout-{number:04}-{}-{date}",
        &date[..4.min(date.len())],
        kind.as_str()
    );
    let (pdf_rel, json_rel) = (format!("{stem}.pdf"), format!("{stem}.json"));
    atomic_write(&data_dir.join(&pdf_rel), &pdf)?;
    let result = record(
        conn,
        &payload,
        &items,
        source_ids,
        &pdf,
        &pdf_rel,
        &created_at,
        data_dir,
        &json_rel,
    );
    match result {
        Ok(checkout_id) => Ok(Created {
            checkout_id,
            number,
            kind,
            count: items.len(),
            pdf_file: pdf_rel,
            json_file: json_rel,
        }),
        Err(e) => {
            let _ = std::fs::remove_file(data_dir.join(&pdf_rel));
            let _ = std::fs::remove_file(data_dir.join(&json_rel));
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record(
    conn: &Connection,
    payload: &Value,
    items: &[Item],
    source_ids: &[String],
    pdf: &[u8],
    pdf_rel: &str,
    created_at: &Timestamp,
    data_dir: &Path,
    json_rel: &str,
) -> Result<String> {
    atomic_write(&data_dir.join(json_rel), payload_json(payload).as_bytes())?;
    let number = payload["co"][0].as_i64().unwrap_or_default();
    let kind = payload["co"][1].as_str().unwrap_or_default().to_owned();
    let sources = (!source_ids.is_empty()).then(|| {
        let quoted: Vec<String> = source_ids.iter().map(|s| Value::from(s.as_str()).to_string()).collect();
        format!("[{}]", quoted.join(", "))
    });
    let checkout_id = repo::insert(
        conn,
        "checkout",
        values![
            ("number", number),
            ("kind", kind),
            ("source_checkout_ids", sources),
            ("file_name", pdf_rel.to_owned()),
            ("file_sha256", crate::forms::sha256_hex(pdf)),
            ("created_at", created_at.as_str().to_owned()),
            ("updated_at", created_at.as_str().to_owned()),
        ],
    )?
    .unwrap_or_default();
    for it in items {
        repo::insert(
            conn,
            "checkout_item",
            values![
                ("checkout_id", checkout_id.clone()),
                ("service_id", it.service_id.clone()),
                ("change", it.change),
                ("snapshot_json", canonical(&it.snapshot)),
                ("snapshot_hash", it.hash()),
            ],
        )?;
    }
    Ok(checkout_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payment_keys_and_canonical_json() {
        assert_eq!(payment_key("0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b"), "1D2E3F4A5B");
        let v = json!({"b": [1, null], "a": {"z": "ä", "y": true}});
        assert_eq!(canonical(&v), r#"{"a":{"y":true,"z":"ä"},"b":[1,null]}"#);
        for c in CheckoutChange::ALL {
            assert_eq!(change_from_code(change_code(*c)), Some(*c));
        }
    }

    #[test]
    fn payload_json_keeps_the_python_key_order() {
        let p = build_payload(7, CheckoutKind::Full, "2026-01-01T00:00:00.000Z", &[], &[]);
        assert_eq!(
            payload_json(&p),
            "{\n \"f\": \"dwco\",\n \"v\": 3,\n \"co\": [\n  7,\n  \"full\",\n  \"2026-01-01T00:00:00.000Z\",\n  []\n ],\n \
             \"P\": [],\n \"V\": [],\n \"R\": [],\n \"Z\": [],\n \"S\": []\n}\n"
        );
        assert!(validate_payload(&p).is_ok());
        assert!(validate_payload(&json!({"f": "dwco", "v": 4})).is_err());
        assert!(validate_payload(&json!({"f": "dbco", "v": 1, "co": [], "P": [], "V": [], "R": [], "Z": []})).is_err());
    }
}
