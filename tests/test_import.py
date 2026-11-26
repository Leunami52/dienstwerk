from pathlib import Path

import pytest

from dienstwerk.io.csv_import import import_csv

GUIDE_EXAMPLE = """\
nr;date;time;venue;fee;requested;paid_on;payment_method;payment_ref;note
1;06.01.2025;09:30;Eidenberg;;12.02.2025;03.03.2025;bank;;Hl. Drei Könige
2;19.01.2025;8:45;Musterort;;12.02.2025;03.03.2025;bank;;
3;02.02.2025;10:00;Musterort;0;;;;;"Probe; unbezahlt"
4;16.03.2025;09:30;Eidenberg;25;x;;;;Firmung
5;20.04.2025;05:30;Eidenberg;;;;;;Osternacht
"""


def write(tmp_path: Path, name: str, text: str) -> Path:
    path = tmp_path / name
    path.write_text(text, encoding="utf-8")
    return path


def statuses(db) -> dict[int, str]:
    return dict(db.execute("SELECT number, status FROM v_service").fetchall())


def test_guide_example(db, tmp_path):
    report = import_csv(db, write(tmp_path, "services.csv", GUIDE_EXAMPLE), auto_venues=True)
    assert report.ok, report.errors
    assert statuses(db) == {1: "paid", 2: "paid", 3: "settled", 4: "requested", 5: "open"}
    assert (report.services, report.venues_created, report.payers_created) == (5, 2, 2)
    assert report.requests == 3 and report.payments == 2
    assert [r[0] for r in db.execute("SELECT amount_cents FROM payment")] == [2000, 2000]
    assert tuple(db.execute("SELECT note, start_time FROM service WHERE number = 3").fetchone()) == ("Probe; unbezahlt", "10:00")
    assert db.execute("SELECT start_time FROM service WHERE number = 2").fetchone()[0] == "08:45"
    assert db.execute("SELECT fee_cents FROM service WHERE number = 4").fetchone()[0] == 2500
    req = db.execute("SELECT r.period, r.submitted_on FROM pay_request r JOIN request_item i ON i.request_id = r.id "
                     "JOIN service s ON s.id = i.service_id WHERE s.number = 4").fetchone()
    assert tuple(req) == ("2025-03", None)


def test_dry_run_writes_nothing(db, tmp_path):
    report = import_csv(db, write(tmp_path, "s.csv", GUIDE_EXAMPLE), auto_venues=True, dry_run=True)
    assert report.ok and report.services == 5
    assert db.execute("SELECT COUNT(*) FROM service").fetchone()[0] == 0
    assert db.execute("SELECT COUNT(*) FROM venue").fetchone()[0] == 0


def test_unknown_venue_without_auto_venues(db, tmp_path):
    report = import_csv(db, write(tmp_path, "s.csv", GUIDE_EXAMPLE))
    assert not report.ok
    messages = [str(e) for e in report.errors]
    assert any("Unbekannter Ort „Eidenberg“ (Zeilen 2, 5, 6)" in m for m in messages)
    assert db.execute("SELECT COUNT(*) FROM service").fetchone()[0] == 0


def test_errors_are_reported_with_line_numbers(db, tmp_path):
    text = "nr;date;venue;fee;time\n1;31.02.2025;A;;\n1;01.03.2025;A;zwanzig;\n2;01.03.2025;A;;25:00\n"
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    found = {(e.line, e.column) for e in report.errors}
    assert {(2, "date"), (3, "nr"), (3, "fee"), (4, "time")} <= found
    assert db.execute("SELECT COUNT(*) FROM service").fetchone()[0] == 0


def test_unknown_column_and_missing_required(db, tmp_path):
    report = import_csv(db, write(tmp_path, "s.csv", "nr;datum;kirche\n1;01.01.2025;A\n"))
    columns = {e.column for e in report.errors}
    assert "kirche" in columns and "venue" in columns


def test_german_headers_and_comma_separator(db, tmp_path):
    text = 'Nr,Datum,Beginn,Ort,Betrag,Bezahlt am,Zahlungsart,Notiz\n7,1.5.2025,9.30,Eidenberg,"20,00",x,bar,"Mai, Andacht"\n'
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    assert report.ok, report.errors
    row = db.execute("SELECT number, start_time, note, paid_on, payment_method FROM v_service").fetchone()
    assert tuple(row) == (7, "09:30", "Mai, Andacht", None, "cash")


def test_venues_csv_and_payer_hierarchy(db, tmp_path):
    venues = write(tmp_path, "venues.csv",
                   "venue;payer;payer_name;parent_payer;fee;time\n"
                   "St. Anna;Nordtal;Pfarrteilgemeinde Nordtal;Pfarre Großtal;25;10:00\n"
                   "Kapelle Nordtal;Nordtal;;;;\n")
    services = write(tmp_path, "services.csv", "nr;date;venue\n1;01.06.2025;St. Anna\n2;02.06.2025;Kapelle Nordtal\n")
    report = import_csv(db, services, venues)
    assert report.ok, report.errors
    assert report.payers_created == 2  # Nordtal + Pfarre Großtal
    fees = db.execute("SELECT number, fee_cents, payer_short FROM v_service ORDER BY number").fetchall()
    assert [tuple(r) for r in fees] == [(1, 2500, "Nordtal"), (2, 2000, "Nordtal")]
    parent = db.execute("SELECT pp.short_name FROM payer p JOIN payer pp ON pp.id = p.parent_id "
                        "WHERE p.short_name = 'Nordtal'").fetchone()[0]
    assert parent == "Pfarre Großtal"


def test_payment_group_across_payers(db, tmp_path):
    text = ("nr;date;venue;paid_on;payment_group\n"
            "1;01.06.2025;A;01.08.2025;P1\n2;02.06.2025;B;01.08.2025;P1\n3;03.06.2025;B;01.08.2025;\n")
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    assert report.ok, report.errors
    payments = db.execute("SELECT amount_cents, payer_id IS NULL FROM payment ORDER BY amount_cents").fetchall()
    assert [tuple(p) for p in payments] == [(2000, 0), (4000, 1)]


def test_payment_group_with_different_dates_is_an_error(db, tmp_path):
    text = "nr;date;venue;paid_on;payment_group\n1;01.06.2025;A;01.08.2025;P1\n2;02.06.2025;A;02.08.2025;P1\n"
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    assert any("unterschiedliche Zahlungsdaten" in e.message for e in report.errors)


def test_request_group_splits_requests(db, tmp_path):
    text = ("nr;date;venue;requested;request_group\n"
            "1;01.06.2025;A;01.07.2025;1\n2;08.06.2025;A;01.07.2025;2\n3;15.06.2025;A;01.07.2025;2\n")
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    assert report.ok and report.requests == 2


def test_second_import_continues_and_rejects_existing_numbers(db, tmp_path):
    assert import_csv(db, write(tmp_path, "a.csv", "nr;date;venue\n1;01.01.2025;A\n"), auto_venues=True).ok
    again = import_csv(db, write(tmp_path, "b.csv", "nr;date;venue\n1;02.01.2025;A\n2;03.01.2025;A\n"))
    assert any("existiert bereits" in e.message for e in again.errors)
    more = import_csv(db, write(tmp_path, "c.csv", "nr;date;venue\n2;03.01.2025;A\n"))
    assert more.ok and more.venues_created == 0


def test_warnings_for_day_limit_and_zero_fee_details(db, tmp_path):
    text = ("nr;date;time;venue;fee;paid_on\n1;01.06.2025;09:00;A;;\n2;01.06.2025;18:00;A;;\n"
            "3;01.06.2025;10:00;B;;\n4;02.06.2025;10:00;A;0;x\n")
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    assert report.ok
    messages = " | ".join(w.message for w in report.warnings)
    assert "Tageslimit" in messages and "(A)" in messages and "Betrag 0 €" in messages
    assert "(B)" not in messages  # per payer: B has only 20 € that day


def test_day_limit_over_all_payers_when_configured(db, tmp_path):
    from dienstwerk.domain import settings

    settings.set(db, "limit_scope", "total")
    text = "nr;date;time;venue\n1;01.06.2025;09:00;A\n2;01.06.2025;10:00;B\n"
    report = import_csv(db, write(tmp_path, "s.csv", text), auto_venues=True)
    messages = " | ".join(w.message for w in report.warnings)
    assert "Tageslimit" in messages and "pro Tag sind" in messages


def test_not_utf8(db, tmp_path):
    path = tmp_path / "s.csv"
    path.write_bytes("nr;date;venue\n1;01.01.2025;Großtal\n".encode("latin-1"))
    report = import_csv(db, path, auto_venues=True)
    assert any("UTF-8" in e.message for e in report.errors)


@pytest.mark.parametrize("template", ["services.csv"])
def test_shipped_template_imports(db, template):
    root = Path(__file__).parents[1] / "csv-templates"
    report = import_csv(db, root / "services.csv", root / "venues.csv", dry_run=True)
    assert report.ok, report.errors
