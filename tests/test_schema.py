import pytest

from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import SCHEMA_VERSION, SchemaTooNew, migrate, schema_version
from dienstwerk.db.schema import TABLES, table_names
from dienstwerk.domain import catalog, repo, services


def test_fresh_database_has_all_tables(tmp_path):
    conn = connect(tmp_path / "x.sqlite")
    assert migrate(conn) == list(range(1, SCHEMA_VERSION + 1))
    assert schema_version(conn) == SCHEMA_VERSION
    assert {t.name for t in TABLES} | {"meta"} <= table_names(conn)
    assert migrate(conn) == []  # idempotent


def test_too_new_schema_is_refused(tmp_path):
    conn = connect(tmp_path / "x.sqlite")
    conn.execute(f"PRAGMA user_version = {SCHEMA_VERSION + 1}")
    with pytest.raises(SchemaTooNew):
        migrate(conn)


def test_derived_status(db):
    venue = catalog.ensure_venue(db, "Eidenberg")
    open_ = services.create_service(db, date="2026-01-01", venue_id=venue)
    free = services.create_service(db, date="2026-01-02", venue_id=venue, fee_cents=0)
    requested = services.create_service(db, date="2026-01-03", venue_id=venue)
    paid = services.create_service(db, date="2026-01-04", venue_id=venue)
    payer = db.execute("SELECT default_payer_id FROM venue WHERE id = ?", (venue,)).fetchone()[0]
    req = repo.insert(db, "pay_request", {"number": 1, "payer_id": payer, "period": "2026-01",
                                          "status": "submitted", "submitted_on": "2026-02-01", "origin": "manual"})
    for sid in (requested, paid):
        repo.insert(db, "request_item", {"request_id": req, "service_id": sid, "amount_cents": 2000})
    pay = repo.insert(db, "payment", {"received_on": "2026-03-01", "amount_cents": 2000})
    repo.update(db, "service", paid, {"payment_id": pay})

    status = dict(db.execute("SELECT id, status FROM v_service").fetchall())
    assert status == {open_: "open", free: "settled", requested: "requested", paid: "paid"}
    assert db.execute("SELECT fee_cents FROM service WHERE id = ?", (open_,)).fetchone()[0] == 2000


def test_numbers_are_never_reused(db):
    venue = catalog.ensure_venue(db, "Eidenberg")
    first = services.create_service(db, date="2026-01-01", venue_id=venue)
    repo.soft_delete(db, "service", first)
    services.create_service(db, date="2026-01-02", venue_id=venue)
    assert [r[0] for r in db.execute("SELECT number FROM service ORDER BY number")] == [1, 2]
