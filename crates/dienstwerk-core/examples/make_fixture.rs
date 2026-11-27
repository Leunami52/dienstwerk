//! Create the frozen sample data of the current schema version: `tests/fixtures/schema_vN.sqlite`, `export_vN.json`
//! and `expected_vN.json` (up to schema 5 the Python version wrote them, `archive/python-1.x/tests/fixtures/make_fixture.py`).
//!
//! Run ONCE when a schema version is released: `cargo run -p dienstwerk-core --example make_fixture`. Released
//! fixture files must never be changed or regenerated – they prove that every later version can still read data
//! written by this one. It starts from the newest frozen sample (every table, all form types), migrates it and adds
//! what the new schema brings – made-up data only.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use dienstwerk_core::db;
use dienstwerk_core::domain::settings;
use dienstwerk_core::io::json_export;
use dienstwerk_core::migrations::SCHEMA_VERSION;
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let version = SCHEMA_VERSION;
    let path = dir.join(format!("schema_v{version}.sqlite"));
    if path.exists() {
        return Err(format!(
            "{} exists – released fixtures must never be regenerated.",
            path.display()
        )
        .into());
    }
    let previous = (1..version)
        .rev()
        .map(|n| dir.join(format!("schema_v{n}.sqlite")))
        .find(|p| p.exists())
        .ok_or("no earlier fixture to start from")?;
    std::fs::copy(&previous, &path)?;
    let conn = db::connect(&path)?;
    db::migrate(&conn)?;

    // schema 6 (D-2): contact details of a payer
    let changed = conn.execute(
        "UPDATE payer SET contact_person = 'Muster Maria', email = 'pfarre@example.org, kanzlei@example.org', \
         phone = '0732 000000', address = 'Kirchenplatz 1\n4000 Musterort' WHERE short_name = 'Eidenberg'",
        [],
    )?;
    if changed != 1 {
        return Err("payer Eidenberg not found in the earlier fixture".into());
    }
    // 2.0 settings (D-3): own subject presets, the chosen one, the mail text
    let subjects = [
        "{payer_short} – {period}",
        "{surname} - Freiwilligenpauschale - {payer_short} - {period}",
    ];
    settings::set(&conn, "mail.subjects", &json!(subjects))?;
    settings::set(&conn, "mail.subject", &json!(subjects[1]))?;
    settings::set(
        &conn,
        "mail.body",
        &json!("Grüß Gott,\n\nanbei das {form} für {period}.\n\n{given_name} {surname}"),
    )?;

    let status: BTreeMap<String, i64> = conn
        .prepare("SELECT status, COUNT(*) FROM v_service GROUP BY status")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let services: Vec<Value> = conn
        .prepare(
            "SELECT number, date, start_time, venue_name, payer_short, fee_cents, status, requested_on, paid_on, note \
             FROM v_service ORDER BY number",
        )?
        .query_map([], |r| {
            Ok(json!([
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?
            ]))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut counts = BTreeMap::new();
    for table in [
        "payer",
        "venue",
        "service",
        "payment",
        "pay_request",
        "request_item",
        "checkout",
        "checkout_item",
    ] {
        let n: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
        counts.insert(table, n);
    }
    let expected = json!({ "status": status, "services": services, "counts": counts });
    std::fs::write(dir.join(format!("export_v{version}.json")), json_export::dumps(&conn)?)?;
    std::fs::write(
        dir.join(format!("expected_v{version}.json")),
        serde_json::to_string_pretty(&expected)? + "\n",
    )?;
    drop(conn);
    println!(
        "created fixtures for schema version {version} (from {})",
        previous.display()
    );
    Ok(())
}
