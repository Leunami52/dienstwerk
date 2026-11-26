//! Python 1.x and Rust 2.0 working on the same synced folder and on the same device (ROADMAP.md §5.1: devices
//! can switch one at a time). Needs `uv` and the Python project; runs when `DIENSTWERK_INTEROP=1` (CI job
//! "interop"), otherwise it is skipped.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use dienstwerk_core::sync::store::{CANONICAL_NAME, Device, Store, StoreError};
use dienstwerk_core::types::{Timestamp, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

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

fn rust_store(data: &Path, state: &Path, device: &str) -> Store {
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
