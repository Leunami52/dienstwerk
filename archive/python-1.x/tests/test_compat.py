"""Every released schema version must stay readable: frozen sample data is migrated and compared (DESIGN.md §9)."""

import json
import shutil
from pathlib import Path

import pytest

from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import SCHEMA_VERSION, migrate, schema_version
from dienstwerk.domain import checkouts
from dienstwerk.io import json_export

FIXTURES = Path(__file__).parent / "fixtures"
# Samples of newer versions (2.0 writes schema 6 and later) are beyond 1.x by design – it opens them read-only.
VERSIONS = sorted(v for v in (int(p.stem.split("_v")[1]) for p in FIXTURES.glob("schema_v*.sqlite"))
                  if v <= SCHEMA_VERSION)
SERVICES_SQL = ("SELECT number, date, start_time, venue_name, payer_short, fee_cents, status, requested_on, paid_on, note "
                "FROM v_service ORDER BY number")


def test_there_is_a_fixture_for_the_current_schema():
    assert SCHEMA_VERSION in VERSIONS, "New schema version released? Create its fixture: tests/fixtures/make_fixture.py"


@pytest.mark.parametrize("version", VERSIONS)
def test_old_database_migrates_losslessly(version, tmp_path):
    expected = json.loads((FIXTURES / f"expected_v{version}.json").read_text(encoding="utf-8"))
    path = tmp_path / "db.sqlite"
    shutil.copy(FIXTURES / f"schema_v{version}.sqlite", path)
    conn = connect(path)
    assert schema_version(conn) == version
    migrate(conn)
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert conn.execute("PRAGMA foreign_key_check").fetchall() == []
    assert [list(r) for r in conn.execute(SERVICES_SQL)] == expected["services"]
    for table, count in expected["counts"].items():
        assert conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0] == count, table
    assert checkouts.plan(conn, "full")  # old check-out snapshots remain usable


@pytest.mark.parametrize("version", VERSIONS)
def test_old_export_restores_losslessly(version, tmp_path):
    expected = json.loads((FIXTURES / f"expected_v{version}.json").read_text(encoding="utf-8"))
    conn = connect(tmp_path / "restored.sqlite")
    json_export.restore(conn, json_export.load(FIXTURES / f"export_v{version}.json"))
    assert schema_version(conn) == SCHEMA_VERSION
    assert [list(r) for r in conn.execute(SERVICES_SQL)] == expected["services"]
