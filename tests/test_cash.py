"""Services paid in cash without the form: no daily or yearly limit, never on a request form."""

import pytest

from dienstbuch.domain import catalog, payments, requests, rules, services, stats
from dienstbuch.domain.requests import RequestError
from dienstbuch.domain.rules import DayService
from dienstbuch.io import csv_export
from dienstbuch.io.csv_import import import_csv

from test_import import write
from test_web import TOKEN, db_rows, entry, post, web  # noqa: F401  (fixture)


@pytest.fixture
def venue(db):
    return catalog.ensure_venue(db, "Eidenberg")


def test_cash_does_not_count_towards_daily_limit(db, venue):
    services.create_service(db, date="2025-04-20", venue_id=venue, note="Ostersonntag")
    services.create_service(db, date="2025-04-20", venue_id=venue, note="Hochzeit", settlement="cash")
    assert rules.day_limit_advice(db, "2025-04-20") is None
    assert rules.day_totals_over_limit(db) == []
    pending_cash = DayService("pending", None, "15:00", "Eidenberg", "Taufe", 2000, settlement="cash")
    assert rules.day_limit_advice(db, "2025-04-20", pending=pending_cash) is None
    pending_form = DayService("pending", None, "05:30", "Eidenberg", "Osternacht", 2000)
    advice = rules.day_limit_advice(db, "2025-04-20", pending=pending_form)
    assert advice.total == 4000  # the cash wedding is not part of it


def test_cash_does_not_count_towards_yearly_limit(db, venue):
    form_id = services.create_service(db, date="2025-05-01", venue_id=venue, fee_cents=2000)
    cash_id = services.create_service(db, date="2025-05-02", venue_id=venue, fee_cents=90000, settlement="cash")
    payments.record(db, [form_id], received_on="2025-06-01", amount_cents=None)
    payments.record(db, [cash_id], received_on="2025-05-02", amount_cents=None, method="cash")
    assert rules.year_totals(db)["2025"] == {"by_service_date": 2000, "by_payment_date": 2000}
    year = stats.per_year(db)[0]
    assert (year["total"], year["form_total"], year["cash"], year["received"]) == (92000, 2000, 90000, 2000)


def test_cash_services_never_go_on_a_form(db, venue):
    cash_id = services.create_service(db, date="2025-05-02", venue_id=venue, settlement="cash")
    assert requests.selectable(db, include_requested=True) == []
    with pytest.raises(RequestError, match="bar ohne Formular"):
        requests.build_groups(db, [cash_id], include_requested=True)


def test_venue_default_settlement(db):
    payer = catalog.create_payer(db, "Privat")
    venue = catalog.create_venue(db, "Friedhofskapelle", payer, default_settlement="cash")
    sid = services.create_service(db, date="2025-05-02", venue_id=venue)
    assert db.execute("SELECT settlement FROM service WHERE id = ?", (sid,)).fetchone()[0] == "cash"


def test_csv_import_and_export_with_settlement(db, tmp_path):
    venues = write(tmp_path, "venues.csv", "venue;settlement\nEidenberg;formular\nFriedhof;bar\n")
    services_csv = write(tmp_path, "services.csv",
                         "nr;date;venue;settlement;requested;paid_on\n"
                         "1;20.04.2025;Eidenberg;;;\n"
                         "2;20.04.2025;Eidenberg;bar;x;20.04.2025\n"
                         "3;21.04.2025;Friedhof;;;\n")
    report = import_csv(db, services_csv, venues)
    assert report.ok, report.errors
    assert dict(db.execute("SELECT number, settlement FROM service").fetchall()) == {1: "form", 2: "cash", 3: "cash"}
    messages = " | ".join(w.message for w in report.warnings)
    assert "Tageslimit" not in messages and "angefordert“ wird ignoriert" in messages
    assert report.requests == 0
    exported = csv_export.services_csv(db).splitlines()
    assert exported[0].split(";")[6] == "settlement"
    assert exported[2].split(";")[6] == "bar"


def test_cash_and_form_payments_are_not_merged_on_import(db, tmp_path):
    csv = write(tmp_path, "s.csv", "nr;date;time;venue;fee;abrechnung;bezahlt_am;zahlungsart\n"
                                   "1;14.06.2025;10:00;Eidenberg;;;14.06.2025;bar\n"
                                   "2;14.06.2025;14:00;Eidenberg;50;bar;14.06.2025;bar\n")
    report = import_csv(db, csv, auto_venues=True)
    assert report.ok and report.warnings == [] and report.payments == 2
    assert rules.year_totals(db)["2025"] == {"by_service_date": 2000, "by_payment_date": 2000}


def test_unknown_settlement_value(db, tmp_path):
    report = import_csv(db, write(tmp_path, "s.csv", "nr;date;venue;abrechnung\n1;01.01.2025;A;scheck\n"), auto_venues=True)
    assert any(e.column == "settlement" for e in report.errors)


# ---------------------------------------------------------------- web

def test_web_cash_entry_skips_daily_limit(web):
    entry(web, note="Ostersonntag")
    resp = entry(web, start_time="14:00", note="Hochzeit", settlement="cash")
    assert resp.status_code == 302  # no dialog
    assert db_rows(web, "SELECT note, settlement, fee_cents FROM service ORDER BY number") == [
        ("Ostersonntag", "form", 2000), ("Hochzeit", "cash", 2000)]
    page = web.client.get("/?abrechnung=cash").get_data(as_text=True)
    assert "Hochzeit" in page and "Ostersonntag" not in page


def test_web_dialog_offers_cash(web):
    entry(web, note="Ostersonntag")
    page = entry(web, start_time="05:30", note="Osternacht").get_data(as_text=True)
    assert "Bar, ohne Formular – voller Betrag, kein Limit" in page
    entry(web, start_time="05:30", note="Osternacht", limit_action="cash")
    assert db_rows(web, "SELECT settlement, fee_cents, date FROM service WHERE note = 'Osternacht'") == [("cash", 2000, "2025-04-20")]


def test_web_cash_payment_flow(web):
    entry(web, note="Hochzeit", settlement="cash")
    sid = db_rows(web, "SELECT id FROM service")[0][0]
    page = web.client.get("/zahlungen/neu").get_data(as_text=True)
    assert "Bar, ohne Formular" in page and "Hochzeit" in page  # listed without the "alle" toggle
    assert "Hochzeit" not in web.client.get("/anforderungen/neu").get_data(as_text=True)
    post(web, f"/dienst/{sid}/bezahlt", next="/")
    assert db_rows(web, "SELECT method FROM payment") == [("cash",)]


def test_web_resolve_existing_violation_with_cash(web):
    """An imported day over the limit can be fixed from the overview by marking one service as cash."""
    with web.store, web.store.transaction() as conn:
        services.create_service(conn, date="2025-04-20", venue_id=web.venue, start_time="10:00", note="Ostersonntag")
        sid = services.create_service(conn, date="2025-04-20", venue_id=web.venue, start_time="14:00", note="Hochzeit")
    page = web.client.get("/uebersicht?jahr=2025").get_data(as_text=True)
    assert "„Hochzeit, 14:00“ war bar, ohne Formular" in page
    post(web, "/tageslimit", date="2025-04-20", action=f"cash:{sid}", next="/uebersicht")
    assert db_rows(web, "SELECT settlement FROM service WHERE id = ?", (sid,)) == [("cash",)]
    assert "Tageslimit überschritten" not in web.client.get("/uebersicht?jahr=2025").get_data(as_text=True)


def test_web_venue_default_settlement_prefills_entry(web):
    post(web, "/orte/neu", name="Friedhofskapelle", default_payer_id="__neu__", new_payer_short="Privat",
         default_settlement="cash")
    page = web.client.get("/").get_data(as_text=True)
    assert '"settlement": "cash"' in page
