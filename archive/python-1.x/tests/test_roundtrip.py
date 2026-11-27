"""Losslessness: JSON export → restore, and CSV export → re-import."""

from dienstwerk.db.connection import connect
from dienstwerk.db.schema import TABLES
from dienstwerk.io import csv_export, json_export
from dienstwerk.io.csv_import import import_csv

from test_import import GUIDE_EXAMPLE, write

PROJECTION = ("SELECT number, date, start_time, venue_name, fee_cents, payer_short, settlement, status, requested_on, paid_on, "
              "payment_method, payment_reference, note FROM v_service ORDER BY number")


def test_json_export_restores_every_row(db, tmp_path):
    assert import_csv(db, write(tmp_path, "s.csv", GUIDE_EXAMPLE), auto_venues=True).ok
    data = json_export.build(db)

    target = connect(tmp_path / "restored.sqlite")
    json_export.restore(target, data)
    for t in TABLES:
        order = ", ".join(t.pk)
        original = [tuple(r) for r in db.execute(f"SELECT * FROM {t.name} ORDER BY {order}")]
        restored = [tuple(r) for r in target.execute(f"SELECT * FROM {t.name} ORDER BY {order}")]
        assert original == restored, t.name
    assert target.execute("SELECT value FROM meta WHERE key = 'dataset_id'").fetchone()[0] != "test"


def test_csv_export_reimports_to_the_same_services(db, tmp_path):
    assert import_csv(db, write(tmp_path, "s.csv", GUIDE_EXAMPLE), auto_venues=True).ok
    services = write(tmp_path, "export-services.csv", csv_export.services_csv(db))
    venues = write(tmp_path, "export-venues.csv", csv_export.venues_csv(db))

    target = connect(tmp_path / "fresh.sqlite")
    from dienstwerk.db.migrate import migrate
    migrate(target)
    report = import_csv(target, services, venues)
    assert report.ok, report.errors
    assert [tuple(r) for r in db.execute(PROJECTION)] == [tuple(r) for r in target.execute(PROJECTION)]
    assert report.requests == 3 and report.payments == 2
