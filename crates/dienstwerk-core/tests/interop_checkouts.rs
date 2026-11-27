//! Check-outs between Python 1.x and Rust 2.0 (ROADMAP.md B5): identical snapshots and hashes (so a check-out
//! made by one version doesn't make the other see every service as changed), identical payloads, QR codes read
//! both ways, and identical restores. Runs when `DIENSTWERK_INTEROP=1` (CI job "interop").

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use dienstwerk_core::domain::checkouts::{self, payment_key};
use dienstwerk_core::domain::{payments, repo, restore};
use dienstwerk_core::io::checkout_codec::{decode_qr_texts, encode_qr_texts};
use dienstwerk_core::types::CheckoutKind;
use dienstwerk_core::values;
use rusqlite::Connection;
use serde_json::{Value, json};

#[path = "interop/shared.rs"]
mod shared;
use shared::{enabled, python_built_database, python_script, repo};

fn py(args: &[&OsStr]) -> Value {
    python_script("python_checkouts.py", args)
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

fn rust_snapshots(conn: &Connection) -> Value {
    let snaps: serde_json::Map<String, Value> = checkouts::service_snapshots(conn)
        .unwrap()
        .into_iter()
        .map(|(id, s)| (id, json!([checkouts::canonical(&s), checkouts::snapshot_hash(&s)])))
        .collect();
    let plan = |kind| {
        checkouts::plan(conn, kind, &[])
            .unwrap()
            .iter()
            .map(|i| json!([i.number(), i.change.as_str()]))
            .collect::<Vec<_>>()
    };
    json!({"snapshots": snaps, "delta": plan(CheckoutKind::Delta), "full": plan(CheckoutKind::Full)})
}

#[allow(clippy::unnecessary_wraps)] // must match the renderer signature
fn fake_pdf(_payload: &Value) -> dienstwerk_core::domain::Result<Vec<u8>> {
    Ok(b"%PDF-1.7 rust".to_vec())
}

/// Everything a restore can produce, with stable identifiers instead of random ids.
fn state(path: &Path) -> Value {
    let conn = dienstwerk_core::db::connect(path).unwrap();
    let rows = |sql: &str| -> Vec<Value> {
        let mut stmt = conn.prepare(sql).unwrap();
        let n = stmt.column_count();
        stmt.query_map([], |r| {
            (0..n)
                .map(|i| {
                    Ok(match r.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => Value::Null,
                        rusqlite::types::ValueRef::Integer(v) => v.into(),
                        v => v.as_str()?.into(),
                    })
                })
                .collect::<rusqlite::Result<Vec<Value>>>()
                .map(Value::Array)
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    let mut payments = rows(
        "SELECT pm.id, pm.received_on, pm.amount_cents, pm.method, p.short_name, pm.reference, pm.note, pm.origin \
         FROM payment pm LEFT JOIN payer p ON p.id = pm.payer_id WHERE pm.deleted_at IS NULL",
    );
    for p in &mut payments {
        p[0] = payment_key(p[0].as_str().unwrap()).into();
    }
    payments.sort_by_key(|p| p[0].as_str().unwrap().to_owned());
    json!({
        "services": rows(
            "SELECT s.number, s.date, s.start_time, v.name, p.short_name, s.fee_cents, s.settlement, s.note, \
             s.deleted_at IS NOT NULL, (SELECT received_on FROM payment WHERE id = s.payment_id) \
             FROM service s JOIN venue v ON v.id = s.venue_id JOIN payer p ON p.id = s.payer_id ORDER BY s.number"),
        "status": rows("SELECT number, status, requested_on, paid_on FROM v_service ORDER BY number"),
        "requests": rows(
            "SELECT r.number, p.short_name, r.period, r.status, r.submitted_on, r.origin, r.form_type, r.part, \
             r.parts, r.seq, r.deleted_at IS NOT NULL FROM pay_request r JOIN payer p ON p.id = r.payer_id \
             ORDER BY r.number"),
        "items": rows(
            "SELECT r.number, s.number, i.amount_cents FROM request_item i JOIN pay_request r ON r.id = i.request_id \
             JOIN service s ON s.id = i.service_id ORDER BY 1, 2"),
        "payments": payments,
        "venues": rows(
            "SELECT v.name, v.full_name, v.municipality, p.short_name, v.default_settlement FROM venue v \
             JOIN payer p ON p.id = v.default_payer_id WHERE v.deleted_at IS NULL ORDER BY v.name"),
        "payers": rows(
            "SELECT p.short_name, p.name, pp.short_name FROM payer p LEFT JOIN payer pp ON pp.id = p.parent_id \
             WHERE p.deleted_at IS NULL ORDER BY p.short_name"),
    })
}

fn rust_restore(path: &Path, payload_files: &[&Path], overwrite: bool) -> Value {
    let payloads: Vec<Value> = payload_files
        .iter()
        .map(|p| serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap())
        .collect();
    let mut conn = dienstwerk_core::db::connect(path).unwrap();
    let tx = conn.transaction().unwrap();
    let plan = restore::apply(&tx, &payloads, overwrite).unwrap();
    tx.commit().unwrap();
    json!({"checkouts": plan.checkouts, "summary": plan.summary(), "links": plan.links,
           "differences": plan.differences.iter().map(ToString::to_string).collect::<Vec<_>>(),
           "add_payers": plan.add_payers, "add_venues": plan.add_venues, "add_requests": plan.add_requests,
           "add_payments": plan.add_payments, "add_services": plan.add_services})
}

/// Restore the payloads into copies of `target` with both versions; plans and results must agree.
fn compare_restore(dir: &Path, target: &Path, payload_files: &[&Path], overwrite: bool, label: &str) -> Value {
    let (py_db, rs_db) = (
        dir.join(format!("{label}-py.sqlite")),
        dir.join(format!("{label}-rs.sqlite")),
    );
    fs::copy(target, &py_db).unwrap();
    fs::copy(target, &rs_db).unwrap();
    let mut args = vec![os("restore"), py_db.as_os_str(), os(if overwrite { "1" } else { "0" })];
    args.extend(payload_files.iter().map(|p| p.as_os_str()));
    let python = py(&args);
    let rust = rust_restore(&rs_db, payload_files, overwrite);
    pretty_assertions::assert_eq!(rust, python, "restore plan differs ({label})");
    pretty_assertions::assert_eq!(state(&rs_db), state(&py_db), "restored data differs ({label})");
    python
}

fn empty_database(path: &Path) {
    let conn = dienstwerk_core::db::connect(path).unwrap();
    dienstwerk_core::db::migrate(&conn).unwrap();
}

#[test]
fn checkouts_agree_between_python_and_rust() {
    if !enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let fixture = dir.join("v5.sqlite");
    fs::copy(repo().join("tests/fixtures/schema_v5.sqlite"), &fixture).unwrap();
    let rich = python_built_database(dir);

    // 1. Snapshots, hashes and plans – also on the fixture with its check-outs written by Python 1.x.
    // A copy of real data, if given (never in CI): DIENSTWERK_INTEROP_DB=/path/to/copy.sqlite
    let real = std::env::var("DIENSTWERK_INTEROP_DB")
        .ok()
        .map(std::path::PathBuf::from);
    for db in [Some(&fixture), Some(&rich), real.as_ref()].into_iter().flatten() {
        let python = py(&[os("snapshots"), db.as_os_str()]);
        let rust = rust_snapshots(&dienstwerk_core::db::connect(db).unwrap());
        pretty_assertions::assert_eq!(rust, python, "snapshots differ for {}", db.display());
    }
    // 2. Payload: JSON file text, canonical form; QR texts read both ways.
    compare_payloads(dir, &rich);
    // 3. A check-out made by one version leaves nothing pending for the other.
    let (python_json, rust_json) = hand_over_checkouts(dir, &rich);
    // 4. Restores: into an empty database, from several check-outs, and into changed data (both modes).
    compare_restores(dir, &rich, &python_json, &rust_json);
}

fn texts_of(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap().to_owned())
        .collect()
}

fn compare_payloads(dir: &Path, rich: &Path) {
    let created_at = "2026-11-27T10:00:00.000Z";
    let python = py(&[os("payload"), rich.as_os_str(), os("full"), os("7"), os(created_at)]);
    let conn = dienstwerk_core::db::connect(rich).unwrap();
    let items = checkouts::plan(&conn, CheckoutKind::Full, &[]).unwrap();
    let payload = checkouts::build_payload(7, CheckoutKind::Full, created_at, &[], &items);
    pretty_assertions::assert_eq!(checkouts::payload_json(&payload), python["json"].as_str().unwrap());
    assert_eq!(checkouts::canonical(&payload), python["canonical"].as_str().unwrap());
    assert_eq!(
        decode_qr_texts(&texts_of(&python["qr"])).payloads,
        std::slice::from_ref(&payload)
    );
    let services: Vec<Value> = (1..600)
        .map(|i| {
            json!([
                i,
                "2025-01-01",
                "09:30",
                format!("Ort {}", i * 7919 % 10007),
                "Zahler äöü",
                2000 + i,
                "form",
                format!("Notiz {}", i * 104_729 % 1_000_003),
                null,
                [[i, 2000]],
                "n",
                0
            ])
        })
        .collect();
    let big = json!({"f": "dwco", "v": 3, "co": [8, "full", created_at, []], "P": [], "V": [], "R": [], "Z": [],
                     "S": services});
    for (label, p) in [("rich", &payload), ("big", &big)] {
        let file = dir.join(format!("{label}-payload.json"));
        fs::write(&file, checkouts::payload_json(p)).unwrap();
        let python_qr = texts_of(&py(&[os("encode"), file.as_os_str()])["qr"]);
        let rust_qr = encode_qr_texts(p);
        // zlib-rs compresses like zlib-ng (identical texts where Python uses zlib-ng, e.g. Fedora); classic
        // zlib may differ slightly – never by more than a code.
        assert!(
            rust_qr.len() <= python_qr.len() + 1,
            "{label}: {} QR codes vs {}",
            rust_qr.len(),
            python_qr.len()
        );
        eprintln!(
            "{label}: {} QR codes, texts identical to Python's: {}",
            rust_qr.len(),
            python_qr == rust_qr
        );
        assert_eq!(
            decode_qr_texts(&python_qr).payloads,
            std::slice::from_ref(p),
            "{label}: Rust reads Python's codes"
        );
        let texts = dir.join(format!("{label}-rust-qr.txt"));
        fs::write(&texts, rust_qr.join("\n")).unwrap();
        let decoded = py(&[os("decode"), texts.as_os_str()]);
        assert_eq!(
            decoded["payloads"],
            json!([checkouts::canonical(p)]),
            "{label}: Python reads Rust's codes"
        );
        assert_eq!(decoded["problems"], json!([]));
        if label == "big" {
            assert!(rust_qr.len() > 2, "several QR codes");
        }
    }
}

/// Returns the JSON files of a Python and a Rust check-out.
fn hand_over_checkouts(dir: &Path, rich: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let shared = dir.join("shared.sqlite");
    fs::copy(rich, &shared).unwrap();
    let data = dir.join("data");
    let made = py(&[os("create"), shared.as_os_str(), data.as_os_str(), os("delta")]);
    assert!(made["count"].as_i64().unwrap() > 10);
    let mut conn = dienstwerk_core::db::connect(&shared).unwrap();
    assert_eq!(
        checkouts::pending_changes(&conn).unwrap(),
        0,
        "Rust sees changes after a Python check-out"
    );
    let tx = conn.transaction().unwrap();
    let first: String = tx
        .query_row("SELECT id FROM service WHERE number = 1", [], |r| r.get(0))
        .unwrap();
    repo::update(&tx, "service", &first, values![("note", "von Rust geändert")]).unwrap();
    let created = checkouts::create(&tx, CheckoutKind::Delta, &data, &[], fake_pdf).unwrap();
    tx.commit().unwrap();
    assert_eq!(created.count, 1);
    let python = py(&[os("snapshots"), shared.as_os_str()]);
    assert_eq!(python["delta"], json!([]), "Python sees changes after a Rust check-out");
    let python_json = data.join(made["json_file"].as_str().unwrap());
    let rust_json = data.join(&created.json_file);
    (python_json, rust_json)
}

fn compare_restores(dir: &Path, rich: &Path, python_json: &Path, rust_json: &Path) {
    let empty = dir.join("empty.sqlite");
    empty_database(&empty);
    let plan = compare_restore(dir, &empty, &[python_json], false, "empty");
    assert!(plan["add_services"].as_array().unwrap().len() > 10);
    compare_restore(dir, &empty, &[rust_json, python_json], false, "two");
    let changed = dir.join("changed.sqlite");
    fs::copy(rich, &changed).unwrap();
    {
        let mut conn = dienstwerk_core::db::connect(&changed).unwrap();
        let tx = conn.transaction().unwrap();
        let id = |nr: i64| -> String {
            tx.query_row("SELECT id FROM service WHERE number = ?1", [nr], |r| r.get(0))
                .unwrap()
        };
        repo::update(&tx, "service", &id(2), values![("fee_cents", 9900), ("note", "neuer")]).unwrap();
        repo::soft_delete(&tx, "service", &id(3)).unwrap();
        let pid: String = tx
            .query_row("SELECT id FROM payment LIMIT 1", [], |r| r.get(0))
            .unwrap();
        payments::delete(&tx, &pid).unwrap();
        tx.execute(
            "DELETE FROM request_item WHERE rowid = (SELECT MIN(rowid) FROM request_item)",
            [],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let only_missing = compare_restore(dir, &changed, &[python_json], false, "missing");
    assert!(!only_missing["links"].as_array().unwrap().is_empty(), "links restored");
    assert!(
        !only_missing["differences"].as_array().unwrap().is_empty(),
        "differences found"
    );
    compare_restore(dir, &changed, &[python_json], true, "overwrite");
}
