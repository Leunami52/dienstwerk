//! Sync scenarios (port of `tests/test_store.py`): shared folder, offline edits, conflict copies, lost publishes,
//! broken files, newer schema, foreign datasets – plus property tests that merging never loses a service.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::fs;
use std::path::{Path, PathBuf};

use dienstwerk_core::sync::store::{CANONICAL_NAME, Device, Store, StoreError};
use dienstwerk_core::types::{Timestamp, new_id};
use proptest::prelude::*;
use rusqlite::{OptionalExtension, Transaction, params};

const ACTIVE: &str = "SELECT number, date, note FROM service WHERE deleted_at IS NULL ORDER BY number";

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        Env {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn store(&self, device: &str, data_dir: &Path) -> Store {
        let device = Device {
            id: device.into(),
            name: device.into(),
        };
        Store::new(data_dir, self.path("state").join(&device.id), device).unwrap()
    }
}

// ---------------------------------------------------------------- tiny domain helpers (the real ones come in B4)

fn ensure_venue(tx: &Transaction<'_>, name: &str) -> String {
    if let Some(id) = tx
        .query_row(
            "SELECT id FROM venue WHERE name = ?1 AND deleted_at IS NULL",
            [name],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
    {
        return id;
    }
    let now = Timestamp::now();
    let payer = tx
        .query_row(
            "SELECT id FROM payer WHERE short_name = ?1 AND deleted_at IS NULL",
            [name],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
        .unwrap_or_else(|| {
            let id = new_id();
            tx.execute(
                "INSERT INTO payer (id, name, short_name, created_at, updated_at) VALUES (?1, ?2, ?2, ?3, ?3)",
                params![id, name, now],
            )
            .unwrap();
            id
        });
    let id = new_id();
    tx.execute(
        "INSERT INTO venue (id, name, default_payer_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![id, name, payer, now],
    )
    .unwrap();
    id
}

fn insert_service(tx: &Transaction<'_>, date: &str, venue: &str, note: Option<&str>) -> String {
    let venue_id = ensure_venue(tx, venue);
    let payer: String = tx
        .query_row("SELECT default_payer_id FROM venue WHERE id = ?1", [&venue_id], |r| {
            r.get(0)
        })
        .unwrap();
    let number: i64 = tx
        .query_row("SELECT COALESCE(MAX(number), 0) + 1 FROM service", [], |r| r.get(0))
        .unwrap();
    let id = new_id();
    let now = Timestamp::now();
    tx.execute(
        "INSERT INTO service (id, number, date, venue_id, payer_id, fee_cents, note, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 2000, ?6, ?7, ?7)",
        params![id, number, date, venue_id, payer, note, now],
    )
    .unwrap();
    id
}

fn add_service(store: &mut Store, date: &str, venue: &str, note: Option<&str>) -> String {
    store
        .transaction(|tx| Ok::<_, StoreError>(insert_service(tx, date, venue, note)))
        .unwrap()
}

fn update_service(store: &mut Store, id: &str, sets: &[(&str, &dyn rusqlite::ToSql)]) {
    store
        .transaction(|tx| {
            for (column, value) in sets {
                tx.execute(
                    &format!("UPDATE service SET {column} = ?1 WHERE id = ?2"),
                    params![value, id],
                )?;
            }
            tx.execute(
                "UPDATE service SET updated_at = ?1 WHERE id = ?2",
                params![Timestamp::now(), id],
            )?;
            Ok::<_, StoreError>(())
        })
        .unwrap();
}

fn rows(store: &Store, sql: &str) -> Vec<(i64, String, Option<String>)> {
    let conn = store.read().unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn count(store: &Store, sql: &str) -> i64 {
    store.read().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Simulate a file-sync tool copying everything from `src` to `dst`. With `conflict`, a canonical file that
/// already exists in `dst` is kept and the incoming one stored as a Syncthing-style conflict copy.
fn sync_files(src: &Path, dst: &Path, conflict: bool) {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(src, &mut files);
    for path in files {
        let rel = path.strip_prefix(src).unwrap();
        let mut target = dst.join(rel);
        if rel == Path::new(CANONICAL_NAME) && conflict && target.exists() {
            target = dst.join("dienstwerk.sync-conflict-20261124-120000-ABCDEFG.sqlite");
        }
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(&path, &target).unwrap();
    }
}

fn two_offline_devices(env: &Env) -> (PathBuf, PathBuf, String) {
    let (a_dir, b_dir) = (env.path("A"), env.path("B"));
    let sid = {
        let mut a = env.store("a", &a_dir);
        a.create_new().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", None)
    };
    sync_files(&a_dir, &b_dir, false);
    env.store("b", &b_dir).join().unwrap();
    (a_dir, b_dir, sid)
}

// ---------------------------------------------------------------- scenarios

#[test]
fn create_publish_and_join_shared_folder() {
    let env = Env::new();
    let shared = env.path("Sync");
    {
        let mut a = env.store("laptop", &shared);
        a.create_new().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", Some("Dreikönig"));
    }
    assert!(shared.join(CANONICAL_NAME).exists());
    let history: Vec<_> = fs::read_dir(shared.join("history")).unwrap().collect();
    assert!(!history.is_empty());
    {
        let mut b = env.store("desktop", &shared);
        b.join().unwrap();
        assert_eq!(
            rows(&b, ACTIVE),
            vec![(1, "2026-01-06".into(), Some("Dreikönig".into()))]
        );
        add_service(&mut b, "2026-01-13", "Eidenberg", None);
    }
    let mut a = env.store("laptop", &shared);
    a.open().unwrap();
    assert_eq!(rows(&a, ACTIVE).iter().map(|r| r.0).collect::<Vec<_>>(), [1, 2]);
    assert!(!a.dirty());
}

#[test]
fn offline_edits_with_number_collision_are_merged() {
    let env = Env::new();
    let (a_dir, b_dir, _) = two_offline_devices(&env);
    {
        let mut a = env.store("a", &a_dir);
        a.open().unwrap();
        add_service(&mut a, "2026-01-13", "Eidenberg", Some("A"));
    }
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        add_service(&mut b, "2026-01-20", "Eidenberg", Some("B"));
    }
    sync_files(&a_dir, &b_dir, true); // tool keeps B's file, stores A's as conflict copy
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        assert_eq!(
            rows(&b, ACTIVE),
            vec![
                (1, "2026-01-06".into(), None),
                (2, "2026-01-13".into(), Some("A".into())),
                (3, "2026-01-20".into(), Some("B".into()))
            ]
        );
        assert!(
            b.messages
                .iter()
                .any(|m| m.contains("Nr. 2 war doppelt vergeben – der Dienst vom 20.01.2026")),
            "{:?}",
            b.messages
        );
        assert_eq!(count(&b, "SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0"), 1);
        assert!(
            !fs::read_dir(&b_dir)
                .unwrap()
                .any(|e| e.unwrap().file_name().to_string_lossy().contains("sync-conflict"))
        );
        assert!(fs::read_dir(b_dir.join("history/merged")).unwrap().next().is_some());
    }
    sync_files(&b_dir, &a_dir, false); // A was unchanged since: plain overwrite, A fast-forwards
    let mut a = env.store("a", &a_dir);
    a.open().unwrap();
    assert_eq!(
        rows(&a, ACTIVE).iter().map(|r| r.2.clone()).collect::<Vec<_>>(),
        [None, Some("A".into()), Some("B".into())]
    );
    assert!(!a.messages.iter().any(|m| m.contains("Zusammenführung")));
}

#[test]
fn different_fields_merge_and_same_field_conflict_is_logged() {
    let env = Env::new();
    let (a_dir, b_dir, sid) = two_offline_devices(&env);
    {
        let mut a = env.store("a", &a_dir);
        a.open().unwrap();
        update_service(&mut a, &sid, &[("note", &"von A"), ("start_time", &"09:30")]);
    }
    std::thread::sleep(std::time::Duration::from_millis(5)); // B's edit is the newer one
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        update_service(&mut b, &sid, &[("note", &"von B"), ("fee_cents", &2500)]);
    }
    sync_files(&a_dir, &b_dir, true);
    let mut b = env.store("b", &b_dir);
    b.open().unwrap();
    let got: (String, String, i64) = b
        .read()
        .unwrap()
        .query_row("SELECT note, start_time, fee_cents FROM service", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(got, ("von B".into(), "09:30".into(), 2500));
    assert!(b.messages.iter().any(|m| m.contains("Feld „note“")), "{:?}", b.messages);
}

#[test]
fn delete_on_one_device_edit_on_other_keeps_the_edit() {
    let env = Env::new();
    let (a_dir, b_dir, sid) = two_offline_devices(&env);
    {
        let mut a = env.store("a", &a_dir);
        a.open().unwrap();
        update_service(&mut a, &sid, &[("deleted_at", &Timestamp::now())]);
    }
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        update_service(&mut b, &sid, &[("note", &"wichtig")]);
    }
    sync_files(&a_dir, &b_dir, true);
    let mut b = env.store("b", &b_dir);
    b.open().unwrap();
    assert_eq!(rows(&b, ACTIVE), vec![(1, "2026-01-06".into(), Some("wichtig".into()))]);
}

#[test]
fn same_venue_created_on_both_devices_is_deduplicated() {
    let env = Env::new();
    let (a_dir, b_dir, _) = two_offline_devices(&env);
    {
        let mut a = env.store("a", &a_dir);
        a.open().unwrap();
        add_service(&mut a, "2026-02-01", "Neustadt", None);
    }
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        add_service(&mut b, "2026-02-08", "Neustadt", None);
    }
    sync_files(&a_dir, &b_dir, true);
    let mut b = env.store("b", &b_dir);
    b.open().unwrap();
    assert_eq!(
        count(
            &b,
            "SELECT COUNT(*) FROM venue WHERE name = 'Neustadt' AND deleted_at IS NULL"
        ),
        1
    );
    assert_eq!(
        count(
            &b,
            "SELECT COUNT(*) FROM service s JOIN venue v ON v.id = s.venue_id WHERE v.name = 'Neustadt' AND v.deleted_at IS NULL"
        ),
        2
    );
    assert_eq!(
        count(
            &b,
            "SELECT COUNT(*) FROM payer WHERE short_name = 'Neustadt' AND deleted_at IS NULL"
        ),
        1
    );
}

#[test]
fn lost_publish_is_recovered_from_history() {
    // A sync tool that overwrites instead of creating a conflict copy must not lose data.
    let env = Env::new();
    let (shared, b_dir) = (env.path("Shared"), env.path("B"));
    {
        let mut a = env.store("a", &shared);
        a.create_new().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", None);
    }
    sync_files(&shared, &b_dir, false);
    env.store("b", &b_dir).join().unwrap();
    {
        let mut a = env.store("a", &shared);
        a.open().unwrap();
        add_service(&mut a, "2026-01-13", "Eidenberg", Some("A"));
    }
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        add_service(&mut b, "2026-01-20", "Eidenberg", Some("B"));
    }
    sync_files(&b_dir, &shared, false); // B's canonical silently overwrites A's
    let mut c = env.store("c", &shared);
    c.orphan_grace_seconds = 0;
    c.join().unwrap();
    let mut notes: Vec<String> = rows(&c, ACTIVE).into_iter().map(|r| r.2.unwrap_or_default()).collect();
    notes.sort();
    assert_eq!(notes, ["", "A", "B"]);
    let numbers: std::collections::BTreeSet<i64> = rows(&c, ACTIVE).into_iter().map(|r| r.0).collect();
    assert_eq!(numbers.len(), 3);
}

#[test]
fn unreachable_data_folder_keeps_changes_locally() {
    let env = Env::new();
    let shared = env.path("Sync");
    env.store("a", &shared).create_new().unwrap();
    let offline = env.path("Sync-offline");
    fs::rename(&shared, &offline).unwrap();
    {
        let mut a = env.store("a", &shared);
        a.open().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", None);
        assert!(a.dirty());
        assert!(a.messages.iter().any(|m| m.contains("nicht erreichbar")));
    }
    fs::rename(&offline, &shared).unwrap();
    {
        let mut a = env.store("a", &shared);
        a.open().unwrap();
        assert!(!a.dirty());
    }
    let conn = rusqlite::Connection::open(shared.join(CANONICAL_NAME)).unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM service", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn corrupt_canonical_is_rewritten_from_local_copy() {
    let env = Env::new();
    let shared = env.path("Sync");
    {
        let mut a = env.store("a", &shared);
        a.create_new().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", None);
    }
    fs::write(shared.join(CANONICAL_NAME), b"kaputt").unwrap();
    {
        let mut a = env.store("a", &shared);
        a.open().unwrap();
        assert!(a.messages.iter().any(|m| m.contains("unbrauchbar")));
    }
    let conn = rusqlite::Connection::open(shared.join(CANONICAL_NAME)).unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM service", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn newer_schema_in_folder_switches_to_read_only() {
    let env = Env::new();
    let shared = env.path("Sync");
    env.store("a", &shared).create_new().unwrap();
    rusqlite::Connection::open(shared.join(CANONICAL_NAME))
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    {
        let mut a = env.store("a", &shared);
        a.open().unwrap();
        assert!(a.read_only);
        let result = a.transaction(|_| Ok::<_, StoreError>(()));
        assert!(matches!(result, Err(StoreError::ReadOnly)));
    }
    let mut b = env.store("b", &shared);
    assert!(b.join().unwrap_err().is_schema_too_new());
}

#[test]
fn foreign_dataset_is_refused() {
    let env = Env::new();
    let (one, two) = (env.path("one"), env.path("two"));
    env.store("a", &one).create_new().unwrap();
    env.store("x", &two).create_new().unwrap();
    fs::copy(two.join(CANONICAL_NAME), one.join(CANONICAL_NAME)).unwrap();
    let mut a = env.store("a", &one);
    assert!(matches!(a.open(), Err(StoreError::WrongDataset(_))));
}

#[test]
fn failed_transaction_publishes_nothing() {
    let env = Env::new();
    let shared = env.path("Sync");
    let mut a = env.store("a", &shared);
    a.create_new().unwrap();
    let before = fs::read(shared.join(CANONICAL_NAME)).unwrap();
    let result: Result<(), StoreError> = a.transaction(|tx| {
        tx.execute(
            "INSERT INTO payer (id, name, short_name, created_at, updated_at) VALUES ('p', 'X', 'X', 'x', 'x')",
            [],
        )?;
        Err(StoreError::Other("boom".into()))
    });
    assert!(result.is_err());
    assert!(!a.dirty());
    assert_eq!(count(&a, "SELECT COUNT(*) FROM payer"), 0);
    assert_eq!(fs::read(shared.join(CANONICAL_NAME)).unwrap(), before);
}

#[test]
fn legacy_database_name_is_taken_over() {
    let env = Env::new();
    let shared = env.path("Sync");
    {
        let mut a = env.store("a", &shared);
        a.create_new().unwrap();
        add_service(&mut a, "2026-01-06", "Eidenberg", None);
    }
    fs::rename(shared.join(CANONICAL_NAME), shared.join("dienstbuch.sqlite")).unwrap();
    let mut b = env.store("b", &shared);
    b.join().unwrap();
    assert!(shared.join(CANONICAL_NAME).exists() && !shared.join("dienstbuch.sqlite").exists());
    assert_eq!(rows(&b, ACTIVE).len(), 1);
}

#[test]
fn second_store_on_the_same_device_waits_for_the_lock() {
    let env = Env::new();
    let shared = env.path("Sync");
    let a = env.store("a", &shared);
    let lock_path = env.path("state").join("a").join(".lock");
    let other = fs::File::open(&lock_path).unwrap();
    assert!(other.try_lock().is_err(), "held while the store is alive");
    drop(a);
    assert!(other.try_lock().is_ok(), "released afterwards");
}

// ---------------------------------------------------------------- undo / redo

const NOTES: &str = "SELECT number, date, COALESCE(note, '') FROM service WHERE deleted_at IS NULL ORDER BY number";

fn notes(store: &Store) -> Vec<String> {
    rows(store, NOTES)
        .into_iter()
        .map(|r| r.2.unwrap_or_default())
        .collect()
}

#[test]
fn undo_and_redo_revert_exactly_one_change() {
    let env = Env::new();
    let mut s = env.store("a", &env.path("Sync"));
    s.create_new().unwrap();
    assert_eq!(s.undo_label(), None);
    let a = add_service(&mut s, "2026-01-06", "Eidenberg", Some("A"));
    add_service(&mut s, "2026-01-13", "Eidenberg", Some("B"));
    update_service(&mut s, &a, &[("note", &"A2")]);
    assert_eq!(notes(&s), ["A2", "B"]);
    assert_eq!(s.undo_label(), Some("Dienst Nr. 1 geändert"));

    assert_eq!(s.undo().unwrap().as_deref(), Some("Dienst Nr. 1 geändert"));
    assert_eq!(notes(&s), ["A", "B"]);
    assert_eq!(s.undo().unwrap().as_deref(), Some("Dienst Nr. 2 angelegt"));
    assert_eq!(notes(&s), ["A"]);
    assert_eq!(s.redo_label(), Some("Dienst Nr. 2 angelegt"));
    assert_eq!(s.redo().unwrap().as_deref(), Some("Dienst Nr. 2 angelegt"));
    assert_eq!(notes(&s), ["A", "B"]);
    assert!(!s.dirty(), "undo and redo are published like any change");

    // a new change ends what could be redone
    add_service(&mut s, "2026-01-20", "Eidenberg", Some("C"));
    assert_eq!(s.redo_label(), None);
    assert_eq!(s.undo().unwrap().as_deref(), Some("Dienst Nr. 3 angelegt"));
    // several at once, deleted
    s.transaction(|tx| {
        tx.execute("UPDATE service SET deleted_at = ?1", [Timestamp::now()])?;
        Ok::<_, StoreError>(())
    })
    .unwrap();
    assert_eq!(s.undo_label(), Some("2 Dienste gelöscht (Nr. 1, 2)"));
    s.undo().unwrap();
    assert_eq!(notes(&s), ["A", "B"]);
    // a transaction that changes nothing is no step
    s.transaction(|_| Ok::<_, StoreError>(())).unwrap();
    assert_eq!(s.undo_label(), Some("Dienst Nr. 2 angelegt"));
}

#[test]
fn undo_keeps_what_another_device_changed_meanwhile() {
    let env = Env::new();
    let (a_dir, b_dir, sid) = two_offline_devices(&env);
    let mut a = env.store("a", &a_dir);
    a.open().unwrap();
    add_service(&mut a, "2026-01-13", "Eidenberg", Some("von A"));
    sync_files(&a_dir, &b_dir, false);
    {
        let mut b = env.store("b", &b_dir);
        b.open().unwrap();
        update_service(&mut b, &sid, &[("note", &"von B")]);
    }
    sync_files(&b_dir, &a_dir, false);
    assert_eq!(a.undo().unwrap().as_deref(), Some("Dienst Nr. 2 angelegt"));
    assert_eq!(notes(&a), ["von B"]);
    assert_eq!(a.redo().unwrap().as_deref(), Some("Dienst Nr. 2 angelegt"));
    assert_eq!(notes(&a), ["von B", "von A"]);
}

#[test]
fn undo_moves_an_unchanged_form_away_and_redo_back() {
    let env = Env::new();
    let shared = env.path("Sync");
    let mut s = env.store("a", &shared);
    s.create_new().unwrap();
    let make = |s: &mut Store, file: &str, content: &[u8]| {
        let path = shared.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        let sha = dienstwerk_core::forms::sha256_hex(content);
        s.transaction(|tx| {
            let venue = ensure_venue(tx, "Eidenberg");
            let payer: String = tx.query_row("SELECT default_payer_id FROM venue WHERE id = ?1", [&venue], |r| {
                r.get(0)
            })?;
            let number: i64 = tx.query_row("SELECT COALESCE(MAX(number), 0) + 1 FROM pay_request", [], |r| r.get(0))?;
            tx.execute(
                "INSERT INTO pay_request (id, number, payer_id, period, status, origin, file_name, file_sha256,
                   created_at, updated_at) VALUES (?1, ?2, ?3, '2026-10', 'draft', 'generated', ?4, ?5, ?6, ?6)",
                params![new_id(), number, payer, file, sha, Timestamp::now()],
            )?;
            Ok::<_, StoreError>(())
        })
        .unwrap();
        path
    };
    let kept = make(&mut s, "requests/2026/Muster_Q4.xlsx", b"form one");
    assert_eq!(
        s.undo_label(),
        Some("Anforderung Nr. 1 angelegt, Ort angelegt, Zahler angelegt")
    );
    s.undo().unwrap();
    assert!(!kept.exists(), "unchanged form moved away");
    s.redo().unwrap();
    assert_eq!(fs::read(&kept).unwrap(), b"form one");

    // changed by hand after it was made: stays where it is
    let edited = make(&mut s, "requests/2026/Muster_Q4_2.xlsx", b"form two");
    fs::write(&edited, b"filled in by hand").unwrap();
    s.undo().unwrap();
    assert_eq!(fs::read(&edited).unwrap(), b"filled in by hand");
    assert_eq!(count(&s, "SELECT COUNT(*) FROM pay_request"), 1);
}

#[test]
fn history_ends_with_the_session() {
    let env = Env::new();
    let shared = env.path("Sync");
    {
        let mut s = env.store("a", &shared);
        s.create_new().unwrap();
        add_service(&mut s, "2026-01-06", "Eidenberg", None);
        assert!(s.undo_label().is_some());
    }
    assert!(!env.path("state/a/tmp").exists(), "copies removed with the store");
    let mut s = env.store("a", &shared);
    s.open().unwrap();
    assert_eq!(s.undo_label(), None);
    assert_eq!(s.undo().unwrap(), None);
}

// ---------------------------------------------------------------- property: merging never loses a service

#[derive(Debug, Clone)]
enum Op {
    Add(u8),
    Edit(u8, u8),
    Delete(u8),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (1u8..28).prop_map(Op::Add),
        (0u8..20, 0u8..5).prop_map(|(i, n)| Op::Edit(i, n)),
        (0u8..20).prop_map(Op::Delete),
    ]
}

fn apply(store: &mut Store, ops: &[Op], tag: &str) -> Vec<String> {
    let mut added = Vec::new();
    for op in ops {
        let ids: Vec<String> = {
            let conn = store.read().unwrap();
            let mut stmt = conn.prepare("SELECT id FROM service ORDER BY number").unwrap();
            stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        match op {
            Op::Add(day) => added.push(add_service(store, &format!("2026-03-{day:02}"), "Eidenberg", Some(tag))),
            Op::Edit(i, n) if !ids.is_empty() => {
                let id = &ids[*i as usize % ids.len()];
                update_service(store, id, &[("note", &format!("{tag}{n}"))]);
            }
            Op::Delete(i) if !ids.is_empty() => {
                let id = &ids[*i as usize % ids.len()];
                update_service(store, id, &[("deleted_at", &Timestamp::now())]);
            }
            _ => {}
        }
    }
    added
}

proptest! {
    // 24 random scenarios per normal run; more with PROPTEST_CASES=… (e.g. before a release).
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(24),
        ..ProptestConfig::default()
    })]

    #[test]
    fn merging_never_loses_a_service(a_ops in prop::collection::vec(op(), 0..6), b_ops in prop::collection::vec(op(), 0..6),
                                     as_conflict_copy in any::<bool>()) {
        let env = Env::new();
        let (a_dir, b_dir, _) = two_offline_devices(&env);
        let added_a = { let mut a = env.store("a", &a_dir); a.open().unwrap(); apply(&mut a, &a_ops, "A") };
        let added_b = { let mut b = env.store("b", &b_dir); b.open().unwrap(); apply(&mut b, &b_ops, "B") };
        sync_files(&a_dir, &b_dir, as_conflict_copy);
        let mut b = env.store("b", &b_dir);
        b.orphan_grace_seconds = 0;
        b.open().unwrap();
        let conn = b.read().unwrap();
        // Every service ever created on either device is still there (deleted ones as soft-deleted rows).
        for id in added_a.iter().chain(&added_b) {
            let present: i64 = conn.query_row("SELECT COUNT(*) FROM service WHERE id = ?1", [id], |r| r.get(0)).unwrap();
            prop_assert_eq!(present, 1, "service {} lost", id);
        }
        // Running numbers stay unique and the database stays consistent.
        let dupes: i64 = conn.query_row("SELECT COUNT(*) FROM (SELECT number FROM service GROUP BY number HAVING COUNT(*) > 1)", [], |r| r.get(0)).unwrap();
        prop_assert_eq!(dupes, 0);
        let broken = conn.prepare("PRAGMA foreign_key_check").unwrap().query_map([], |_| Ok(())).unwrap().count();
        prop_assert_eq!(broken, 0);
    }
}
