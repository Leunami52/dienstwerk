//! Python 1.x and Rust 2.0 working on the same synced folder and on the same device (ROADMAP.md §5.1: devices
//! can switch one at a time). Needs `uv` and the Python project; runs when `DIENSTWERK_INTEROP=1` (CI job
//! "interop"), otherwise it is skipped.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::fs;
use std::path::Path;
use std::process::Command;

use dienstwerk_core::sync::store::{CANONICAL_NAME, Device, Store, StoreError};
use dienstwerk_core::types::{Timestamp, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

#[path = "common/local_forms.rs"]
mod local_forms;
#[path = "interop/shared.rs"]
mod shared;
use dienstwerk_core::migrations::{SCHEMA_VERSION, SCHEMA_VERSION_1X};
use shared::{python_built_database, repo};

fn python(command: &str, data: &Path, state: &Path, device: &str, extra: &[&str]) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interop/python_store.py");
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .arg("python")
        .arg(script)
        .arg(command)
        .arg(data)
        .arg(state)
        .arg(device)
        .args(extra)
        .output()
        .expect("uv not found");
    assert!(
        out.status.success(),
        "python {command} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A Rust store at 1.x's schema: the sync format itself must still work together with the Python version.
fn rust_store(data: &Path, state: &Path, device: &str) -> Store {
    let mut store = rust_store_2_0(data, state, device);
    store.schema = SCHEMA_VERSION_1X;
    store
}

/// A Rust store as 2.0 runs it (newest schema).
fn rust_store_2_0(data: &Path, state: &Path, device: &str) -> Store {
    let mut store = Store::new(
        data,
        state,
        Device {
            id: device.into(),
            name: device.into(),
        },
    )
    .unwrap();
    store.orphan_grace_seconds = 0;
    store
}

fn rust_add(store: &mut Store, date: &str, note: &str) {
    store
        .transaction(|tx| {
            let now = Timestamp::now();
            let venue: Option<(String, String)> = tx
                .query_row("SELECT id, default_payer_id FROM venue WHERE name = 'Eidenberg' AND deleted_at IS NULL", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            let (venue, payer) = if let Some(v) = venue {
                v
            } else {
                let (venue, payer) = (new_id(), new_id());
                tx.execute(
                    "INSERT INTO payer (id, name, short_name, created_at, updated_at) VALUES (?1, 'Eidenberg', 'Eidenberg', ?2, ?2)",
                    params![payer, now],
                )?;
                tx.execute(
                    "INSERT INTO venue (id, name, default_payer_id, created_at, updated_at) VALUES (?1, 'Eidenberg', ?2, ?3, ?3)",
                    params![venue, payer, now],
                )?;
                (venue, payer)
            };
            let number: i64 = tx.query_row("SELECT COALESCE(MAX(number), 0) + 1 FROM service", [], |r| r.get(0))?;
            tx.execute(
                "INSERT INTO service (id, number, date, venue_id, payer_id, fee_cents, note, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 2000, ?6, ?7, ?7)",
                params![new_id(), number, date, venue, payer, note, now],
            )?;
            Ok::<_, StoreError>(())
        })
        .unwrap();
}

fn rust_services(store: &Store) -> Vec<(i64, String, Option<String>)> {
    let conn = store.read().unwrap();
    let mut stmt = conn
        .prepare("SELECT number, date, note FROM service WHERE deleted_at IS NULL ORDER BY number")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn notes(v: &Value) -> Vec<String> {
    let mut n: Vec<String> = v["services"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[2].as_str().unwrap_or("").to_owned())
        .collect();
    n.sort();
    n
}

fn copy_tree(src: &Path, dst: &Path, conflict: bool) {
    for entry in fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let mut target = dst.join(path.file_name().unwrap());
        if path.is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_tree(&path, &target, false);
            continue;
        }
        if conflict && target.exists() && path.file_name().unwrap() == CANONICAL_NAME {
            target = dst.join("dienstwerk.sync-conflict-20261127-090000-INTEROP.sqlite");
        }
        fs::copy(&path, &target).unwrap();
    }
}

#[test]
fn python_and_rust_share_a_folder_and_a_device() {
    if std::env::var("DIENSTWERK_INTEROP").as_deref() != Ok("1") {
        eprintln!("skipped (set DIENSTWERK_INTEROP=1 to run against the Python version)");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (folder_a, folder_b) = (tmp.path().join("A"), tmp.path().join("B"));
    let (rust_state, py_state) = (tmp.path().join("state-rust"), tmp.path().join("state-py"));

    // 1. Rust creates, Python joins and adds, Rust fast-forwards.
    {
        let mut r = rust_store(&folder_a, &rust_state, "rust");
        r.create_new().unwrap();
        rust_add(&mut r, "2026-01-06", "R1");
    }
    let py = python("join", &folder_a, &py_state, "py", &[]);
    assert_eq!(notes(&py), ["R1"]);
    let py = python("add", &folder_a, &py_state, "py", &["2026-01-13", "P1"]);
    assert_eq!(notes(&py), ["P1", "R1"]);
    {
        let mut r = rust_store(&folder_a, &rust_state, "rust");
        r.open().unwrap();
        assert_eq!(rust_services(&r).len(), 2);
        assert!(
            !r.messages.iter().any(|m| m.contains("Zusammenführung")),
            "{:?}",
            r.messages
        );
    }

    // 2. Offline on both sides; Rust merges Python's conflict copy, Python then fast-forwards.
    copy_tree(
        &folder_a,
        &fs::create_dir_all(&folder_b).map(|()| folder_b.clone()).unwrap(),
        false,
    );
    {
        let mut r = rust_store(&folder_a, &rust_state, "rust");
        r.open().unwrap();
        rust_add(&mut r, "2026-01-20", "R2");
    }
    python("add", &folder_b, &py_state, "py", &["2026-01-27", "P2"]);
    copy_tree(&folder_b, &folder_a, true);
    {
        let mut r = rust_store(&folder_a, &rust_state, "rust");
        r.open().unwrap();
        let services = rust_services(&r);
        assert_eq!(services.len(), 4, "{services:?}");
        let numbers: std::collections::BTreeSet<i64> = services.iter().map(|s| s.0).collect();
        assert_eq!(numbers.len(), 4, "numbers unique after merge: {services:?}");
    }
    copy_tree(&folder_a, &folder_b, false);
    let py = python("open", &folder_b, &py_state, "py", &[]);
    assert_eq!(notes(&py), ["P1", "P2", "R1", "R2"]);

    // 3. The other way round: Python merges Rust's conflict copy (and reads Rust's merge log).
    {
        let mut r = rust_store(&folder_a, &rust_state, "rust");
        r.open().unwrap();
        rust_add(&mut r, "2026-02-03", "R3");
    }
    python("add", &folder_b, &py_state, "py", &["2026-02-10", "P3"]);
    copy_tree(&folder_a, &folder_b, true);
    let py = python("open", &folder_b, &py_state, "py", &[]);
    assert_eq!(notes(&py), ["P1", "P2", "P3", "R1", "R2", "R3"]);
    let numbers: std::collections::BTreeSet<i64> = py["services"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[0].as_i64().unwrap())
        .collect();
    assert_eq!(numbers.len(), 6);

    // 4. Same device switching versions: Rust takes over Python's working copy and state.json, and back.
    {
        let mut r = rust_store(&folder_b, &py_state, "py");
        r.open().unwrap();
        assert_eq!(rust_services(&r).len(), 6);
        rust_add(&mut r, "2026-02-17", "R4 on Python's device");
    }
    let py = python("open", &folder_b, &py_state, "py", &[]);
    assert_eq!(notes(&py).len(), 7);
    assert!(notes(&py).contains(&"R4 on Python's device".to_owned()));
}

#[test]
fn a_1x_data_set_is_upgraded_by_2_0_and_then_read_only_for_1x() {
    if std::env::var("DIENSTWERK_INTEROP").as_deref() != Ok("1") {
        eprintln!("skipped (set DIENSTWERK_INTEROP=1 to run against the Python version)");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("Daten");
    let canonical = folder.join("dienstwerk.sqlite");
    let schema_of =
        |path: &Path| dienstwerk_core::db::schema_version(&dienstwerk_core::db::connect(path).unwrap()).unwrap();
    let (laptop, py_state) = (tmp.path().join("state-laptop"), tmp.path().join("state-py"));

    // A 1.x data set used by two 1.x devices.
    {
        let mut r = rust_store(&folder, &laptop, "laptop");
        r.create_new().unwrap();
        rust_add(&mut r, "2026-01-06", "R1");
    }
    let py = python("join", &folder, &py_state, "py", &[]);
    assert_eq!(py["error"], Value::Null, "{py}");
    let py = python("add", &folder, &py_state, "py", &["2026-01-13", "P1"]);
    assert_eq!(
        (notes(&py), py["error"].clone()),
        (vec!["P1".to_owned(), "R1".to_owned()], Value::Null)
    );
    assert_eq!(schema_of(&canonical), SCHEMA_VERSION_1X);

    // The laptop switches to 2.0: its copy is upgraded (with a snapshot first), nothing is lost.
    {
        let mut r = rust_store_2_0(&folder, &laptop, "laptop");
        r.open().unwrap();
        assert!(
            r.messages
                .iter()
                .any(|m| m == &format!("Datenbestand auf Schema-Version {SCHEMA_VERSION} aktualisiert.")),
            "{:?}",
            r.messages
        );
        rust_add(&mut r, "2026-01-20", "R2 with 2.0");
        assert_eq!(rust_services(&r).len(), 3);
    }
    assert_eq!(schema_of(&canonical), SCHEMA_VERSION);

    // 1.x may still read (its last copy), but changes nothing in the data folder.
    let before = fs::read(&canonical).unwrap();
    let py = python("open", &folder, &py_state, "py", &[]);
    assert_eq!(py["read_only"], true, "{py}");
    assert!(notes(&py).contains(&"P1".to_owned()));
    let py = python("add", &folder, &py_state, "py", &["2026-01-27", "P2"]);
    assert!(
        py["error"].as_str().is_some_and(|e| e.contains("Nur-Lese-Modus")),
        "{py}"
    );
    assert_eq!(fs::read(&canonical).unwrap(), before, "1.x changed the data set");

    // A new 1.x device can't join it at all.
    let py = python("join", &folder, &tmp.path().join("state-new"), "new", &[]);
    assert!(py["error"].is_string(), "{py}");
    assert_eq!(fs::read(&canonical).unwrap(), before);

    // 2.0 still has everything.
    let r = {
        let mut r = rust_store_2_0(&folder, &laptop, "laptop");
        r.open().unwrap();
        r
    };
    let services: Vec<String> = rust_services(&r).into_iter().filter_map(|s| s.2).collect();
    assert_eq!(services, ["R1", "P1", "R2 with 2.0"]);
}

// ---------------------------------------------------------------- business logic: same results as Python

fn rust_domain_report(path: &Path, today: &str) -> Value {
    use dienstwerk_core::domain::form_rules::Mode;
    use dienstwerk_core::domain::{form_rules, quarters, requests, rules};
    use dienstwerk_core::io::{csv_export, json_export};
    use dienstwerk_core::model::ServiceView;
    use dienstwerk_core::types::Date;
    use serde_json::json;

    let conn = dienstwerk_core::db::connect(path).unwrap();
    let today = Date::parse_iso(today).unwrap();
    let qs = quarters::quarter_status(&conn, today).unwrap();
    let rows: Vec<ServiceView> = ServiceView::all(&conn)
        .unwrap()
        .into_iter()
        .filter(|s| s.settlement == dienstwerk_core::types::Settlement::Form && s.fee.0 > 0)
        .collect();
    let plan = requests::plan(&conn, &rows, Mode::Auto, false, today).unwrap();
    let export: Vec<String> = json_export::dumps(&conn)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with(" \"app_version\""))
        .map(str::to_owned)
        .collect();
    let plan_json: serde_json::Map<String, Value> = rows
        .iter()
        .map(|r| {
            let c = &plan[&r.id];
            (
                r.number.to_string(),
                json!([c.form_type.as_str(), c.period, c.blocked, c.warning]),
            )
        })
        .collect();
    json!({
        "services_csv": csv_export::services_csv(&conn).unwrap(),
        "venues_csv": csv_export::venues_csv(&conn).unwrap(),
        "json_export": export,
        "quarter_status": [qs.year, qs.quarter, qs.days_left, qs.current_count, qs.current_total.0,
            qs.reminders.iter().map(|r| json!([r.label(), r.count, r.total.0, r.drafts, r.overdue])).collect::<Vec<_>>()],
        "year_usage": rules::year_limit_usage(&conn).unwrap().iter()
            .map(|u| json!([u.year, u.payer, u.by_service_date.0, u.by_payment_date.0])).collect::<Vec<_>>(),
        "day_over": rules::day_totals_over_limit(&conn).unwrap().iter()
            .map(|(d, p, t)| json!([d.iso(), p, t.0])).collect::<Vec<_>>(),
        "overlaps": form_rules::overlaps(&conn).unwrap().iter().map(form_rules::Overlap::text).collect::<Vec<_>>(),
        "number_gaps": rules::number_gaps(&conn).unwrap().iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
        "mismatches": rules::payment_mismatches(&conn).unwrap().iter()
            .map(|m| json!([m.id, m.amount.0, m.expected.0])).collect::<Vec<_>>(),
        "plan": plan_json,
    })
}

fn python_domain_report(path: &Path, today: &str) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interop/python_domain.py");
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .arg("python")
        .arg(script)
        .arg(path)
        .arg(today)
        .output()
        .expect("uv not found");
    assert!(
        out.status.success(),
        "python failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn compare_domain(path: &Path, today: &str) {
    let (python, rust) = (python_domain_report(path, today), rust_domain_report(path, today));
    for key in python.as_object().unwrap().keys() {
        assert_eq!(
            rust[key],
            python[key],
            "{key} differs for {} on {today}",
            path.display()
        );
    }
}

#[test]
fn business_logic_gives_the_same_results_as_python() {
    if std::env::var("DIENSTWERK_INTEROP").as_deref() != Ok("1") {
        eprintln!("skipped (set DIENSTWERK_INTEROP=1 to run against the Python version)");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("v5.sqlite");
    fs::copy(repo().join("tests/fixtures/schema_v5.sqlite"), &fixture).unwrap();
    let rich = python_built_database(tmp.path());
    for today in ["2025-10-01", "2025-10-20", "2026-01-10", "2026-11-26"] {
        compare_domain(&fixture, today);
        compare_domain(&rich, today);
    }
    // The comparison must not be trivially equal: across the dates, the rich database exercises every rule.
    let reports: Vec<Value> = ["2025-10-01", "2025-10-20", "2026-01-10", "2026-11-26"]
        .iter()
        .map(|t| rust_domain_report(&rich, t))
        .collect();
    let choices: Vec<&Value> = reports
        .iter()
        .flat_map(|r| r["plan"].as_object().unwrap().values())
        .collect();
    let kinds: std::collections::BTreeSet<&str> = choices.iter().filter_map(|c| c[0].as_str()).collect();
    assert_eq!(kinds, ["month", "quarter", "twoday"].into());
    let blocked = |text: &str| choices.iter().any(|c| c[2].as_str().is_some_and(|b| b.contains(text)));
    assert!(
        blocked("Überschneidung") && blocked("erst ab"),
        "blocked for both reasons"
    );
    let any = |key: &str| reports.iter().any(|r| !r[key].as_array().unwrap().is_empty());
    assert!(any("overlaps") && any("mismatches") && any("day_over"));
    assert!(
        reports
            .iter()
            .any(|r| !r["quarter_status"][5].as_array().unwrap().is_empty()),
        "a quarter reminder"
    );
    // A copy of real data, if given (never in CI): DIENSTWERK_INTEROP_DB=/path/to/copy.sqlite
    if let Ok(real) = std::env::var("DIENSTWERK_INTEROP_DB") {
        let copy = tmp.path().join("real.sqlite");
        fs::copy(real, &copy).unwrap();
        compare_domain(&copy, "2026-11-26");
    }
}

fn rust_generate(path: &Path, data_dir: &Path, today: &str, mode: &str) -> Value {
    use dienstwerk_core::domain::form_rules::Mode;
    use dienstwerk_core::domain::requests::{self, FormOptions};
    use dienstwerk_core::model::ServiceView;
    use dienstwerk_core::profile::Profile;
    use dienstwerk_core::types::{Date, FormType, PaymentMethod, ServiceStatus, Settlement};
    use serde_json::json;

    let profile = Profile {
        surname: "Muster".into(),
        given_name: "Maria".into(),
        svnr: "1237010180".into(),
        birth_date: "01.01.1980".into(),
        address: "Hauptstraße 1, 4000 Musterort".into(),
        iban: "AT61 1904 3002 3457 3201".into(),
        bic: "BKAUATWW".into(),
        ..Profile::default()
    };
    let mode = match mode {
        "auto" => Mode::Auto,
        other => Mode::Fixed(FormType::parse(other).unwrap()),
    };
    let today = Date::parse_iso(today).unwrap();
    let mut conn = dienstwerk_core::db::connect(path).unwrap();
    let tx = conn.transaction().unwrap();
    let rows: Vec<ServiceView> = ServiceView::all(&tx)
        .unwrap()
        .into_iter()
        .filter(|s| s.settlement == Settlement::Form && s.fee.0 > 0 && s.status == ServiceStatus::Open)
        .collect();
    let plan = requests::plan(&tx, &rows, mode, false, today).unwrap();
    let ids: Vec<String> = rows
        .iter()
        .filter(|r| plan[&r.id].blocked.is_none())
        .map(|r| r.id.clone())
        .collect();
    let groups = if ids.is_empty() {
        Vec::new()
    } else {
        requests::build_groups(&tx, &ids, false, mode, today).unwrap()
    };
    let ok: Vec<_> = groups.iter().filter(|g| g.problems.is_empty()).cloned().collect();
    let options = |activity: &str, method| FormOptions {
        activity: activity.into(),
        sign_date: today,
        payment_method: method,
    };
    requests::create_requests(
        &tx,
        &ok,
        &profile,
        &options("Organist:in", PaymentMethod::Transfer),
        data_dir,
    )
    .unwrap();
    let paper: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT id FROM pay_request WHERE file_name IS NULL AND deleted_at IS NULL ORDER BY number")
            .unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    for rid in paper {
        let o = options("Kantor:in", PaymentMethod::Cash);
        requests::regenerate(&tx, &rid, &profile, data_dir, Some(o), today).unwrap();
    }
    let reqs = request_rows(&tx);
    tx.commit().unwrap();
    json!({
        "groups": groups.iter().map(|g| json!([g.payer_short, g.period, g.form_type.as_str(), g.part, g.parts, g.seq,
            g.services.iter().map(|s| s.number).collect::<Vec<_>>(), g.problems.len()])).collect::<Vec<_>>(),
        "requests": reqs,
    })
}

/// All requests with their items, as `python_generate.py` prints them.
fn request_rows(conn: &rusqlite::Connection) -> Vec<Value> {
    use serde_json::json;
    let mut stmt = conn
        .prepare(
            "SELECT id, number, payer_id, period, status, origin, file_name, template_id, form_json, form_type, part,
                    parts, seq FROM pay_request ORDER BY number",
        )
        .unwrap();
    let rows: Vec<(String, Vec<Value>)> = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let mut row: Vec<Value> = Vec::new();
            for i in 1..13 {
                row.push(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(n) => n.into(),
                    v => v.as_str().unwrap().into(),
                });
            }
            Ok((id, row))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    rows.into_iter()
        .map(|(id, mut row)| {
            let mut items = conn
                .prepare("SELECT service_id, amount_cents FROM request_item WHERE request_id = ?1 ORDER BY service_id")
                .unwrap();
            let items: Vec<Value> = items
                .query_map([&id], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?])))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            row.push(Value::Array(items));
            Value::Array(row)
        })
        .collect()
}

/// Every part of an XLSX file, decompressed, in archive order.
fn xlsx_parts(path: &Path) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data)
        })
        .collect()
}

/// Python and Rust generate requests from copies of the same database: same groups, same request rows and
/// files with identical parts. Returns the number of files compared.
fn compare_generation(db: &Path, today: &str, mode: &str) -> usize {
    let tmp = tempfile::tempdir().unwrap();
    let (py_db, rs_db) = (tmp.path().join("py.sqlite"), tmp.path().join("rs.sqlite"));
    fs::copy(db, &py_db).unwrap();
    fs::copy(db, &rs_db).unwrap();
    let (py_dir, rs_dir) = (tmp.path().join("py"), tmp.path().join("rs"));
    fs::create_dir_all(&py_dir).unwrap();
    fs::create_dir_all(&rs_dir).unwrap();
    assert!(local_forms::install(&rs_dir));
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interop/python_generate.py");
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .arg("python")
        .arg(script)
        .arg(&py_db)
        .arg(&py_dir)
        .args([today, mode])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let python: Value = serde_json::from_slice(&out.stdout).unwrap();
    let rust = rust_generate(&rs_db, &rs_dir, today, mode);
    assert_eq!(rust["groups"], python["groups"], "groups differ ({mode}, {today})");
    assert_eq!(
        rust["requests"], python["requests"],
        "requests differ ({mode}, {today})"
    );
    let mut files = 0;
    for r in python["requests"].as_array().unwrap() {
        let Some(name) = r[5].as_str() else { continue };
        let (py_file, rs_file) = (py_dir.join(name), rs_dir.join(name));
        assert_eq!(
            py_file.exists(),
            rs_file.exists(),
            "{name}: written by only one version"
        );
        if !py_file.exists() {
            continue; // a request of the database whose file isn't part of this run
        }
        let (p, q) = (xlsx_parts(&py_dir.join(name)), xlsx_parts(&rs_dir.join(name)));
        assert!(p == q, "{name} differs ({mode}, {today})");
        files += 1;
    }
    files
}

#[test]
fn generating_requests_gives_the_same_results_as_python() {
    if std::env::var("DIENSTWERK_INTEROP").as_deref() != Ok("1") {
        eprintln!("skipped (set DIENSTWERK_INTEROP=1 to run against the Python version)");
        return;
    }
    if local_forms::dirs().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("v5.sqlite");
    fs::copy(repo().join("tests/fixtures/schema_v5.sqlite"), &fixture).unwrap();
    let rich = python_built_database(tmp.path());
    let mut files = 0;
    for today in ["2025-10-20", "2026-01-10", "2026-11-26"] {
        for mode in ["auto", "month", "twoday"] {
            files += compare_generation(&fixture, today, mode);
            files += compare_generation(&rich, today, mode);
        }
    }
    eprintln!("{files} generated files compared");
    assert!(files >= 30, "only {files} files compared");
    if let Ok(real) = std::env::var("DIENSTWERK_INTEROP_DB") {
        let n = compare_generation(Path::new(&real), "2026-11-26", "auto");
        eprintln!("real data copy: {n} generated files compared");
    }
}
