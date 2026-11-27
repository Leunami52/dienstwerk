"""Two-day form ("2-Tage-Formular", 1–2 services): grouping, numbering, file, locks, check-outs, migration (A2)."""

import datetime as dt
import io
import json
import shutil
import sqlite3
import zipfile
from pathlib import Path

import openpyxl
import pytest

from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import migrate
from dienstwerk.domain import catalog, checkouts, requests, restore, services
from dienstwerk.domain.requests import FormOptions, RequestError
from dienstwerk.forms.xlsx_filler import FormData, FormError, fill, load_template
from dienstwerk.profile import Profile, save_profile

from test_web import TOKEN, db_rows, entry, post, web  # noqa: F401  (fixture)

PROFILE = Profile(surname="Muster", given_name="Maria", svnr="1237010180", birth_date="01.01.1980",
                  address="Hauptstraße 1, 4000 Musterort", iban="AT61 1904 3002 3457 3201")
TODAY = dt.date(2026, 7, 2)     # Q2/2026 has ended
OPTIONS = FormOptions("Organist:in", "2026-07-02", "transfer")
FIXTURES = Path(__file__).parent / "fixtures"


@pytest.fixture
def venues(db):
    return catalog.ensure_venue(db, "Eidenberg"), catalog.ensure_venue(db, "Musterort")


def _svc(db, venue, *dates, **kw):
    return [services.create_service(db, date=d, venue_id=venue, **kw) for d in dates]


def _groups(db, ids, mode="twoday", today=TODAY):
    return requests.build_groups(db, ids, mode=mode, today=today)


# ---------------------------------------------------------------- grouping and numbering

def test_services_are_paired_chronologically_per_payer_and_month(db, venues):
    a, b = venues
    ids = _svc(db, a, "2026-06-19", "2026-06-07", "2026-06-12", "2026-05-31") + _svc(db, b, "2026-06-07")
    groups = _groups(db, ids)
    assert [(g.payer_short, g.dates, g.seq) for g in groups] == [
        ("Eidenberg", ["2026-05-31"], 1),                      # May is never paired with June
        ("Eidenberg", ["2026-06-07", "2026-06-12"], 2),
        ("Eidenberg", ["2026-06-19"], 3),
        ("Musterort", ["2026-06-07"], 1)]                      # numbering per payer
    assert groups[1].label == "07.06.2026 + 12.06.2026 (2T02)" and groups[1].form_label == "2-Tage-Formular"


def test_two_services_of_one_day_are_two_rows(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-06-12", start_time="18:00", fee_cents=1000) + _svc(db, a, "2026-06-12", start_time="08:00",
                                                                                fee_cents=1500)
    [g] = _groups(db, ids)
    assert g.entries == [("12.06.2026", 1500), ("12.06.2026", 1000)]


@pytest.mark.needs_forms
def test_numbering_continues_and_restarts_each_year(db, venues, tmp_path):
    a, _ = venues
    first = requests.create_requests(db, _groups(db, _svc(db, a, "2026-06-07", "2026-06-12")), profile=PROFILE,
                                     options=OPTIONS, data_dir=tmp_path)
    requests.void(db, first[0].request_id)                     # voided forms keep their number
    [g] = _groups(db, _svc(db, a, "2026-06-19"))
    assert g.seq == 2
    [g] = _groups(db, _svc(db, a, "2025-12-28"))
    assert g.seq == 1


# ---------------------------------------------------------------- file

@pytest.mark.needs_forms
def test_file_names_and_cells(db, venues, tmp_path):
    a, _ = venues
    ids = _svc(db, a, "2026-06-12", "2026-06-12", start_time="10:00", fee_cents=1500) + _svc(db, a, "2026-06-14")
    created = requests.create_requests(db, _groups(db, ids), profile=PROFILE, options=OPTIONS, data_dir=tmp_path)
    assert [c.file_name for c in created] == ["requests/2026/Muster_Eidenberg_12.06.2026_2T01.xlsx",       # same day
                                              "requests/2026/Muster_Eidenberg_14.06.2026_2T02.xlsx"]
    ws = openpyxl.load_workbook(tmp_path / created[0].file_name).active
    assert [ws[c].value for c in ("B11", "B12", "I11", "I12")] == ["12.06.2026", "12.06.2026", 15, 15]
    assert ws["E3"].value == "Muster Maria" and ws["E24"].value == PROFILE.iban and ws["B29"].value == "02.07.2026"
    assert ws["B9"].value == "Organist:in" and ws["M13"].value == "=I11+I12"
    rows = db.execute("SELECT form_type, period, seq, template_id FROM pay_request ORDER BY number").fetchall()
    assert [tuple(r) for r in rows] == [("twoday", "2026-06", 1, "linz_kfp_2t_v1"), ("twoday", "2026-06", 2, "linz_kfp_2t_v1")]
    (tmp_path / created[1].file_name).unlink()                 # a lost file is recreated identically
    requests.regenerate(db, created[1].request_id, profile=PROFILE, data_dir=tmp_path)
    assert openpyxl.load_workbook(tmp_path / created[1].file_name).active["B11"].value == "14.06.2026"


@pytest.mark.needs_forms
def test_two_dates_in_file_name(db, venues, tmp_path):
    a, _ = venues
    [c] = requests.create_requests(db, _groups(db, _svc(db, a, "2026-06-07", "2026-06-12")), profile=PROFILE,
                                   options=OPTIONS, data_dir=tmp_path)
    assert c.file_name == "requests/2026/Muster_Eidenberg_07.06.2026+12.06.2026_2T01.xlsx"


@pytest.mark.needs_forms
def test_filler_keeps_everything_else_and_sets_checkboxes():
    tpl = load_template("linz_kfp_2t_v1")
    content = fill(tpl, FormData(name="x", svnr="", birth_date="", address="", activity="",
                                 entries=[("12.06.2026", 2000)], payment_method="cash"))
    z, original = zipfile.ZipFile(io.BytesIO(content)), zipfile.ZipFile(tpl.path)
    assert z.namelist() == original.namelist()
    changed = {n for n in z.namelist() if z.read(n) != original.read(n)}
    assert changed == {"xl/worksheets/sheet1.xml", "xl/drawings/vmlDrawing1.vml", "xl/workbook.xml",
                       "xl/ctrlProps/ctrlProp2.xml", "xl/ctrlProps/ctrlProp4.xml"}
    assert b"<v>20</v>" in z.read("xl/worksheets/sheet1.xml")  # cached total in M13
    with pytest.raises(FormError, match="nur 2 Zeilen"):
        fill(tpl, FormData(name="x", svnr="", birth_date="", address="", activity="",
                           entries=[("12.06.2026", 1000)] * 3))


# ---------------------------------------------------------------- rules with real requests

@pytest.mark.needs_forms
def test_two_day_form_locks_month_and_quarter(db, venues, tmp_path):
    a, b = venues
    requests.create_requests(db, _groups(db, _svc(db, a, "2026-05-10")), profile=PROFILE, options=OPTIONS, data_dir=tmp_path)
    may, june = _svc(db, a, "2026-05-24", "2026-06-07")
    groups = requests.build_groups(db, [may, june], today=TODAY)           # automatisch
    assert sorted((g.form_type, g.period) for g in groups) == [("month", "2026-06"), ("twoday", "2026-05")]
    with pytest.raises(RequestError, match="Überschneidung"):
        requests.build_groups(db, [may], mode="month", today=TODAY)
    with pytest.raises(RequestError, match="Überschneidung"):
        requests.build_groups(db, [june], mode="quarter", today=TODAY)
    [other] = requests.build_groups(db, _svc(db, b, "2026-05-24"), today=TODAY)
    assert other.form_type == "quarter"


def test_two_day_form_only_after_its_days(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-06-07", "2026-06-12")
    with pytest.raises(RequestError, match="erst ab 13.06.2026"):
        _groups(db, ids, today=dt.date(2026, 6, 12))
    assert _groups(db, ids, today=dt.date(2026, 6, 13))[0].seq == 1


# ---------------------------------------------------------------- check-outs and migration

def test_checkout_keeps_two_day_number_and_reads_v2(db, venues, tmp_path):
    a, _ = venues
    requests.mark_manual(db, _svc(db, a, "2026-06-07", "2026-06-12"), "2026-07-01", mode="twoday", today=TODAY)
    created = checkouts.create(db, kind="full", data_dir=tmp_path)
    payload = json.loads((tmp_path / created.json_file).read_text())
    assert payload["v"] == 3 and payload["R"][0][6:] == ["twoday", None, None, 1]
    fresh = connect(tmp_path / "fresh.sqlite")
    migrate(fresh)
    restore.apply(fresh, [payload])
    assert tuple(fresh.execute("SELECT form_type, period, seq FROM pay_request").fetchone()) == ("twoday", "2026-06", 1)
    v2 = dict(payload, v=2, R=[r[:9] for r in payload["R"]])              # written by 1.1: no number
    assert [d.text for d in restore.plan(fresh, [v2]).differences] == ["Anforderung Nr. 1: 2-Tage-Nr.: 1 → –"]


def test_migration_rebuilds_requests_losslessly(tmp_path):
    path = tmp_path / "v4.sqlite"
    shutil.copy(FIXTURES / "schema_v4.sqlite", path)
    before = sqlite3.connect(path)
    old = before.execute("SELECT * FROM pay_request ORDER BY number").fetchall()
    before.close()
    conn = connect(path)
    assert migrate(conn) == [5]
    assert conn.execute("PRAGMA foreign_keys").fetchone()[0] == 1
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok" and not conn.execute("PRAGMA foreign_key_check").fetchall()
    new = conn.execute("SELECT * FROM pay_request ORDER BY number").fetchall()
    assert [tuple(r)[:-1] for r in new] == [tuple(r) for r in old] and all(r["seq"] is None for r in new)
    assert conn.execute("SELECT COUNT(*) FROM v_service").fetchone()[0] > 0
    with pytest.raises(sqlite3.IntegrityError):                            # numbers only on two-day forms
        conn.execute("UPDATE pay_request SET seq = 1 WHERE form_type = 'month'")


# ---------------------------------------------------------------- web

@pytest.mark.needs_forms
def test_web_two_day_form(web, monkeypatch):
    save_profile(PROFILE)
    last_year = dt.date.today().year - 1
    for d in (f"{last_year}-06-07", f"{last_year}-06-12"):
        entry(web, date=d)
    ids = [r[0] for r in db_rows(web, "SELECT id FROM service ORDER BY number")]
    page = web.client.get("/anforderungen/neu?form_mode=twoday").get_data(as_text=True)
    assert "2-Tage-Formular" in page
    preview = post(web, "/anforderungen/vorschau", service_id=ids, form_mode="twoday").get_data(as_text=True)
    assert f"Muster_Eidenberg_07.06.{last_year}+12.06.{last_year}_2T01.xlsx" in preview and "2-Tage-Formular" in preview
    resp = post(web, "/anforderungen/erzeugen", service_id=ids, form_mode="twoday")
    assert db_rows(web, "SELECT form_type, seq FROM pay_request") == [("twoday", 1)]
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "2-Tage-Formular" in page and f"06/{last_year} – 2T01" in page
    assert "2 Tage" in web.client.get("/anforderungen").get_data(as_text=True)
