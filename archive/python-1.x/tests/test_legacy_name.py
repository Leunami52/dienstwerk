"""Until 1.1 the program was called "Dienstbuch". Everything written under the old name must still be usable."""

import gzip
import json
import os
import sqlite3

from dienstwerk import config
from dienstwerk.db.schema import get_meta, set_meta
from dienstwerk.domain.checkouts import validate_payload
from dienstwerk.io import json_export
from dienstwerk.io.checkout_codec import decode_qr_texts, encode_qr_texts
from dienstwerk.sync.store import CANONICAL_NAME, LEGACY_CANONICAL_NAME, SNAPSHOT_RE

from conftest import add_service, rows

ACTIVE = "SELECT number, date FROM service WHERE deleted_at IS NULL ORDER BY number"


def _rename_to_legacy(shared):
    """Turn a freshly published data folder into one as Dienstbuch 1.1 would have left it."""
    os.replace(shared / CANONICAL_NAME, shared / LEGACY_CANONICAL_NAME)
    (shared / "export" / "dienstwerk.json").rename(shared / "export" / "dienstbuch.json")


def test_legacy_database_is_renamed_on_open(env):
    shared = env.tmp / "Sync"
    with env.store("laptop", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
    _rename_to_legacy(shared)

    with env.store("laptop", shared) as a:
        a.open()
        assert rows(a, ACTIVE) == [(1, "2026-01-06")]
    assert (shared / CANONICAL_NAME).exists() and not (shared / LEGACY_CANONICAL_NAME).exists()
    assert (shared / "export" / "dienstbuch.json").exists()  # old export stays until a new one is written

    with env.store("laptop", shared) as a:
        a.open()
        add_service(a, "2026-01-13")
    assert not (shared / "export" / "dienstbuch.json").exists()
    assert (shared / "export" / "dienstwerk.json").exists()


def test_legacy_app_id_is_updated_and_published(env):
    shared = env.tmp / "Sync"
    with env.store("laptop", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
        with a.transaction() as conn:  # as a data set created by Dienstbuch 1.1 would be
            set_meta(conn, "app_id", "dienstbuch")
    _rename_to_legacy(shared)
    with env.store("laptop", shared) as a:
        a.open()
        with a.read() as conn:
            assert get_meta(conn, "app_id") == "dienstwerk"
    assert (shared / "export" / "dienstwerk.json").exists()
    assert not (shared / "export" / "dienstbuch.json").exists()
    with sqlite3.connect(shared / CANONICAL_NAME) as conn:
        assert conn.execute("SELECT value FROM meta WHERE key = 'app_id'").fetchone() == ("dienstwerk",)


def test_new_device_joins_legacy_folder(env):
    shared = env.tmp / "Sync"
    with env.store("laptop", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
    _rename_to_legacy(shared)

    with env.store("desktop", shared) as b:
        b.join()
        assert rows(b, ACTIVE) == [(1, "2026-01-06")]
    assert (shared / CANONICAL_NAME).exists()


def test_legacy_database_written_alongside_new_one_is_merged(env):
    """An old 1.1 device wrote dienstbuch.sqlite again although dienstwerk.sqlite already exists."""
    shared = env.tmp / "Sync"
    with env.store("laptop", shared) as a:
        a.create_new()
        add_service(a, "2026-01-06")
    with env.store("old-device", shared) as old:
        old.join()
        add_service(old, "2026-01-13")
    os.replace(shared / CANONICAL_NAME, shared / LEGACY_CANONICAL_NAME)
    with env.store("laptop", shared) as a:
        a.open()
        add_service(a, "2026-01-20")  # laptop publishes dienstwerk.sqlite without the 13th
    with env.store("laptop", shared) as a:
        a.open()
        assert [r[1] for r in rows(a, ACTIVE)] == ["2026-01-06", "2026-01-13", "2026-01-20"]
    assert not (shared / LEGACY_CANONICAL_NAME).exists()


def test_legacy_history_snapshots_still_recognised():
    assert SNAPSHOT_RE.match("dienstbuch-20260101T120000Z-0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.sqlite.gz")
    assert SNAPSHOT_RE.match("dienstwerk-20260101T120000Z-0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.sqlite.gz")
    assert not SNAPSHOT_RE.match("other-20260101T120000Z-0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.sqlite.gz")


def test_legacy_checkout_qr_codes_and_payload_still_restore():
    payload = {"f": "dbco", "v": 1, "co": [3, "full", "2026-01-01T00:00:00.000Z", []],
               "P": [], "V": [], "R": [], "Z": [], "S": []}
    old_texts = [t.replace("DW1:", "DB1:", 1) for t in encode_qr_texts(payload)]
    decoded = decode_qr_texts(old_texts)
    assert decoded.payloads == [payload] and not decoded.problems
    assert validate_payload(payload) == payload


def test_legacy_json_export_still_loads(tmp_path, db):
    data = json_export.build(db)
    data["format"] = "dienstbuch-export"
    data["app"] = "dienstbuch"
    path = tmp_path / "dienstbuch.json"
    path.write_text(json.dumps(data))
    assert json_export.load(path)["format"] == "dienstbuch-export"


def test_per_device_folders_move_over(tmp_path, monkeypatch):
    monkeypatch.delenv("DIENSTWERK_CONFIG_DIR", raising=False)
    monkeypatch.delenv("DIENSTWERK_STATE_DIR", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "cfg"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "share"))
    (tmp_path / "cfg" / "dienstbuch").mkdir(parents=True)
    (tmp_path / "cfg" / "dienstbuch" / "profile.toml").write_text('surname = "X"\n')
    (tmp_path / "share" / "dienstbuch").mkdir(parents=True)
    (tmp_path / "share" / "dienstbuch" / "working.sqlite").write_bytes(gzip.compress(b""))

    assert config.config_dir() == tmp_path / "cfg" / "dienstwerk"
    assert (tmp_path / "cfg" / "dienstwerk" / "profile.toml").exists()
    assert not (tmp_path / "cfg" / "dienstbuch").exists()
    assert config.state_dir() == tmp_path / "share" / "dienstwerk"
    assert (tmp_path / "share" / "dienstwerk" / "working.sqlite").exists()


def test_existing_new_folder_wins(tmp_path, monkeypatch):
    monkeypatch.delenv("DIENSTWERK_CONFIG_DIR", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    (tmp_path / "dienstbuch").mkdir()
    (tmp_path / "dienstwerk").mkdir()
    assert config.config_dir() == tmp_path / "dienstwerk"
    assert (tmp_path / "dienstbuch").exists()  # left alone, nothing is overwritten
