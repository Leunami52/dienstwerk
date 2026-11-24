"""Sync scenarios: shared folder, offline edits, conflict copies, lost publishes, broken files."""

import datetime as dt
import shutil
import sqlite3
from pathlib import Path

import pytest

from dienstbuch.db.migrate import SchemaTooNew
from dienstbuch.domain import repo
from dienstbuch.sync import store as store_mod
from dienstbuch.sync.store import CANONICAL_NAME, ReadOnly, WrongDataset, snapshots_to_delete

from conftest import add_service, rows, sync_files

ACTIVE = "SELECT number, date, note FROM service WHERE deleted_at IS NULL ORDER BY number"


def test_create_publish_and_join_shared_folder(env):
    shared = env.tmp / "Sync"
    with env.store("laptop", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06", note="Dreikönig")
    assert (shared / CANONICAL_NAME).exists()
    assert (shared / "export" / "dienstbuch.json").exists()
    assert (shared / "export" / "services.csv").read_text().count("\n") == 2
    assert list((shared / "history").glob("*/*/dienstbuch-*.sqlite.gz"))

    with env.store("desktop", shared) as b:
        b.join()
        assert rows(b, ACTIVE) == [(1, "2026-01-06", "Dreikönig")]
        add_service(b, "2026-01-13")

    with env.store("laptop", shared) as a:
        a.open()
        assert [r[0] for r in rows(a, ACTIVE)] == [1, 2]
        assert not a.dirty


def _two_offline_devices(env):
    a_dir, b_dir = env.tmp / "A", env.tmp / "B"
    with env.store("a", a_dir) as a:
        a.create_new()
        sid = add_service(a, "2026-01-06")
    sync_files(a_dir, b_dir)
    with env.store("b", b_dir) as b:
        b.join()
    return a_dir, b_dir, sid


def test_offline_edits_with_number_collision_are_merged(env):
    a_dir, b_dir, _ = _two_offline_devices(env)
    with env.store("a", a_dir) as a:
        a.open()
        add_service(a, "2026-01-13", note="A")
    with env.store("b", b_dir) as b:
        b.open()
        add_service(b, "2026-01-20", note="B")

    sync_files(a_dir, b_dir, conflict=True)  # tool keeps B's file, stores A's as conflict copy
    with env.store("b", b_dir) as b:
        b.open()
        assert rows(b, ACTIVE) == [(1, "2026-01-06", None), (2, "2026-01-13", "A"), (3, "2026-01-20", "B")]
        assert any("Nr. 2 war doppelt vergeben" in m for m in b.messages)
        assert rows(b, "SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0") == [(1,)]
        assert not list(b_dir.glob("*sync-conflict*"))
        assert list((b_dir / "history" / "merged").iterdir())

    sync_files(b_dir, a_dir)  # A was unchanged since: plain overwrite, A fast-forwards
    with env.store("a", a_dir) as a:
        a.open()
        assert [r[2] for r in rows(a, ACTIVE)] == [None, "A", "B"]
        assert not [m for m in a.messages if "Zusammenführung" in m]


def test_different_fields_merge_and_same_field_conflict_is_logged(env):
    a_dir, b_dir, sid = _two_offline_devices(env)
    with env.store("a", a_dir) as a:
        a.open()
        with a.transaction() as c:
            repo.update(c, "service", sid, {"note": "von A", "start_time": "09:30"})
    with env.store("b", b_dir) as b:
        b.open()
        with b.transaction() as c:
            repo.update(c, "service", sid, {"note": "von B", "fee_cents": 2500})

    sync_files(a_dir, b_dir, conflict=True)
    with env.store("b", b_dir) as b:
        b.open()
        assert rows(b, "SELECT note, start_time, fee_cents FROM service") == [("von B", "09:30", 2500)]
        assert any("Feld „note“" in m for m in b.messages)


def test_delete_on_one_device_edit_on_other_keeps_the_edit(env):
    a_dir, b_dir, sid = _two_offline_devices(env)
    with env.store("a", a_dir) as a:
        a.open()
        with a.transaction() as c:
            repo.soft_delete(c, "service", sid)
    with env.store("b", b_dir) as b:
        b.open()
        with b.transaction() as c:
            repo.update(c, "service", sid, {"note": "wichtig"})

    sync_files(a_dir, b_dir, conflict=True)
    with env.store("b", b_dir) as b:
        b.open()
        assert rows(b, ACTIVE) == [(1, "2026-01-06", "wichtig")]


def test_same_venue_created_on_both_devices_is_deduplicated(env):
    a_dir, b_dir, _ = _two_offline_devices(env)
    with env.store("a", a_dir) as a:
        a.open()
        add_service(a, "2026-02-01", venue="Neustadt")
    with env.store("b", b_dir) as b:
        b.open()
        add_service(b, "2026-02-08", venue="Neustadt")

    sync_files(a_dir, b_dir, conflict=True)
    with env.store("b", b_dir) as b:
        b.open()
        venues = rows(b, "SELECT id FROM venue WHERE name = 'Neustadt' AND deleted_at IS NULL")
        assert len(venues) == 1
        assert rows(b, "SELECT COUNT(*) FROM service s JOIN venue v ON v.id = s.venue_id WHERE v.name = 'Neustadt' AND s.venue_id = ?",
                    (venues[0][0],)) == [(2,)]
        assert rows(b, "SELECT COUNT(*) FROM payer WHERE short_name = 'Neustadt' AND deleted_at IS NULL") == [(1,)]


def test_lost_publish_is_recovered_from_history(env, monkeypatch):
    """A sync tool that overwrites instead of creating a conflict copy must not lose data."""
    monkeypatch.setattr(store_mod, "ORPHAN_GRACE", dt.timedelta(0))
    shared, b_dir = env.tmp / "Shared", env.tmp / "B"
    with env.store("a", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
    sync_files(shared, b_dir)
    with env.store("b", b_dir) as b:
        b.join()
    with env.store("a", shared) as a:
        a.open()
        add_service(a, "2026-01-13", note="A")
    with env.store("b", b_dir) as b:
        b.open()
        add_service(b, "2026-01-20", note="B")
    sync_files(b_dir, shared)  # B's canonical silently overwrites A's

    with env.store("c", shared) as c:
        c.join()
        notes = sorted((r[2] or "") for r in rows(c, ACTIVE))
        assert notes == ["", "A", "B"]
        assert len({r[0] for r in rows(c, ACTIVE)}) == 3


def test_unreachable_data_folder_keeps_changes_locally(env):
    shared = env.tmp / "Sync"
    with env.store("a", shared) as a:
        a.create_new()
    offline = env.tmp / "Sync-offline"
    shared.rename(offline)
    with env.store("a", shared) as a:
        a.open()
        add_service(a, "2026-01-06")
        assert a.dirty
        assert any("nicht erreichbar" in m for m in a.messages)
    offline.rename(shared)
    with env.store("a", shared) as a:
        a.open()
        assert not a.dirty
    con = sqlite3.connect(shared / CANONICAL_NAME)
    assert con.execute("SELECT COUNT(*) FROM service").fetchone()[0] == 1
    con.close()


def test_corrupt_canonical_is_rewritten_from_local_copy(env):
    shared = env.tmp / "Sync"
    with env.store("a", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
    (shared / CANONICAL_NAME).write_bytes(b"kaputt")
    with env.store("a", shared) as a:
        a.open()
        assert any("unbrauchbar" in m for m in a.messages)
    con = sqlite3.connect(shared / CANONICAL_NAME)
    assert con.execute("SELECT COUNT(*) FROM service").fetchone()[0] == 1
    con.close()


def test_newer_schema_in_folder_switches_to_read_only(env):
    shared = env.tmp / "Sync"
    with env.store("a", shared) as a:
        a.create_new()
    con = sqlite3.connect(shared / CANONICAL_NAME)
    con.execute("PRAGMA user_version = 99")
    con.close()
    with env.store("a", shared) as a:
        a.open()
        assert a.read_only
        with pytest.raises(ReadOnly):
            with a.transaction():
                pass
    with env.store("b", shared) as b:
        with pytest.raises(SchemaTooNew):
            b.join()


def test_foreign_dataset_is_refused(env):
    one, two = env.tmp / "one", env.tmp / "two"
    with env.store("a", one) as a:
        a.create_new()
    with env.store("x", two) as x:
        x.create_new()
    shutil.copy2(two / CANONICAL_NAME, one / CANONICAL_NAME)
    with env.store("a", one) as a:
        with pytest.raises(WrongDataset):
            a.open()


def test_failed_transaction_publishes_nothing(env):
    shared = env.tmp / "Sync"
    with env.store("a", shared) as a:
        a.create_new()
        before = (shared / CANONICAL_NAME).read_bytes()
        with pytest.raises(RuntimeError):
            with a.transaction() as c:
                repo.insert(c, "payer", {"short_name": "X", "name": "X"})
                raise RuntimeError("boom")
        assert not a.dirty
        assert rows(a, "SELECT COUNT(*) FROM payer") == [(0,)]
    assert (shared / CANONICAL_NAME).read_bytes() == before


def test_history_retention():
    now = dt.datetime(2026, 11, 24, 12, 0, tzinfo=dt.timezone.utc)

    def entry(days_ago: float, gen: str):
        ts = now - dt.timedelta(days=days_ago)
        return ts, gen, Path(f"{gen}.gz")

    entries = [
        entry(1, "recent"),
        entry(40, "old-day-a"), entry(40.1, "old-day-b"),      # same day: keep newest only
        entry(400, "ancient-a"), entry(401, "ancient-b"),      # same month: keep newest only
        entry(500, "orphan"),                                  # never integrated: always kept
    ]
    known = {e[1] for e in entries} - {"orphan"}
    deleted = {p.name for p in snapshots_to_delete(entries, known, now)}
    assert deleted == {"old-day-b.gz", "ancient-b.gz"}
