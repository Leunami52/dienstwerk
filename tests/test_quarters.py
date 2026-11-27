"""Quarterly forms, quarter countdown/reminders, per-payer limits, German date/time input."""

import datetime as dt
import io
import json
import re
import zipfile

import openpyxl
import pytest

from dienstwerk.domain import catalog, checkouts, quarters, requests, restore, rules, services, settings
from dienstwerk.domain.requests import FormOptions
from dienstwerk.forms.xlsx_filler import FormData, FormError, fill, load_template
from dienstwerk.profile import Profile, save_profile
from dienstwerk.util import parse_date_input, parse_time_input

from test_web import TOKEN, db_rows, entry, post, web  # noqa: F401  (fixture)

PROFILE = Profile(surname="Muster", given_name="Maria", svnr="1237010180", birth_date="01.01.1980",
                  address="Hauptstraße 1, 4000 Musterort", iban="AT61 1904 3002 3457 3201")
TODAY = dt.date(2026, 4, 5)   # Q1/2026 has ended, Q2 is running


# ---------------------------------------------------------------- quarter arithmetic

def test_quarter_bounds_and_form_type():
    assert quarters.quarter_bounds(2026, 1) == (dt.date(2026, 1, 1), dt.date(2026, 3, 31))
    assert quarters.quarter_bounds(2026, 4) == (dt.date(2026, 10, 1), dt.date(2026, 12, 31))
    assert quarters.form_type_for("2026-03-31", today=TODAY) == "quarter"
    assert quarters.form_type_for("2026-04-01", today=TODAY) == "month"
    assert quarters.form_type_for("2026-04-01", mode="quarter", today=TODAY) == "quarter"
    assert quarters.form_type_for("2025-12-01", mode="month", today=TODAY) == "month"
    assert quarters.parse_quarter_key("2026-Q3") == (2026, 3) and quarters.parse_quarter_key("x") is None


@pytest.fixture
def venues(db):
    return catalog.ensure_venue(db, "Eidenberg"), catalog.ensure_venue(db, "Musterort")


def _services(db, venue, dates, **kw):
    return [services.create_service(db, date=d, venue_id=venue, **kw) for d in dates]


def test_finished_quarter_goes_on_quarterly_form_current_on_monthly(db, venues):
    a, _ = venues
    ids = _services(db, a, ["2026-01-11", "2026-02-08", "2026-03-15", "2026-04-02"])
    groups = requests.build_groups(db, ids, today=dt.date(2026, 5, 3))  # Q1 ended, April ended, Q2 running
    assert [(g.form_type, g.label, len(g.services)) for g in groups] == [
        ("quarter", "Q1/2026", 3), ("month", "04/2026", 1)]


def test_more_than_eight_days_are_split_chronologically(db, venues):
    a, _ = venues
    dates = [f"2026-01-{d:02d}" for d in (4, 6, 11, 18, 25)] + ["2026-02-01", "2026-02-08", "2026-02-15", "2026-03-01", "2026-03-08"]
    ids = _services(db, a, list(reversed(dates)))  # created out of order on purpose
    groups = requests.build_groups(db, ids, today=TODAY)
    assert [(g.label, g.dates[0], g.dates[-1], len(g.dates)) for g in groups] == [
        ("Q1/2026 – Teil 1/2", "2026-01-04", "2026-02-15", 8), ("Q1/2026 – Teil 2/2", "2026-03-01", "2026-03-08", 2)]
    assert groups[0].entries[:2] == [("04.01.2026", 2000), ("06.01.2026", 2000)]


def test_two_services_on_one_day_share_a_row(db, venues):
    a, _ = venues
    ids = _services(db, a, ["2026-02-08"], fee_cents=1500) + _services(db, a, ["2026-02-08"], fee_cents=1000, start_time="18:00")
    group = requests.build_groups(db, ids, today=TODAY)[0]
    assert group.entries == [("08.02.2026", 2500)]


@pytest.mark.needs_forms
def test_quarterly_files_names_and_cells(db, venues, tmp_path):
    a, _ = venues
    dates = [f"2026-0{m}-{d:02d}" for m in (1, 2, 3) for d in (4, 11, 18)]  # 9 days → 2 parts
    ids = _services(db, a, dates)
    created = requests.create_requests(db, requests.build_groups(db, ids, today=TODAY), profile=PROFILE,
                                       options=FormOptions("Organist:in", "2026-04-05", "transfer"), data_dir=tmp_path)
    assert [c.file_name for c in created] == ["requests/2026/Muster_Eidenberg_2026_Q1_Teil1.xlsx",
                                              "requests/2026/Muster_Eidenberg_2026_Q1_Teil2.xlsx"]
    ws = openpyxl.load_workbook(tmp_path / created[0].file_name).active
    assert str(ws["B1"].value).startswith("QUARTALS")
    assert [ws[c].value for c in ("B11", "B12", "B13", "B14", "O11", "O14")] == [
        "04.01.2026", "11.01.2026", "18.01.2026", "04.02.2026", "11.02.2026", "11.03.2026"]
    assert ws["D11"].value == 20 and ws["V14"].value == 20 and ws["B9"].value == "Organist:in"
    second = openpyxl.load_workbook(tmp_path / created[1].file_name).active
    assert second["B11"].value == "18.03.2026" and second["B12"].value is None
    rows = db.execute("SELECT form_type, period, part, parts, template_id FROM pay_request ORDER BY number").fetchall()
    assert [tuple(r) for r in rows] == [("quarter", "2026-01", 1, 2, "linz_kfp_q_v1"), ("quarter", "2026-01", 2, 2, "linz_kfp_q_v1")]
    # regenerate a lost quarterly file
    (tmp_path / created[1].file_name).unlink()
    requests.regenerate(db, created[1].request_id, profile=PROFILE, data_dir=tmp_path)
    assert openpyxl.load_workbook(tmp_path / created[1].file_name).active["B11"].value == "18.03.2026"


@pytest.mark.needs_forms
def test_quarterly_filler_refuses_more_than_eight_rows():
    tpl = load_template("linz_kfp_q_v1")
    data = FormData(name="x", svnr="", birth_date="", address="", activity="",
                    entries=[(f"0{i}.01.2026", 2000) for i in range(1, 10)])
    with pytest.raises(FormError, match="nur 8 Zeilen"):
        fill(tpl, data)


@pytest.mark.needs_forms
def test_quarterly_form_keeps_checkboxes_and_logo():
    tpl = load_template("linz_kfp_q_v1")
    content = fill(tpl, FormData(name="x", svnr="", birth_date="", address="", activity="", entries=[("04.01.2026", 2000)],
                                 payment_method="cash"))
    z, original = zipfile.ZipFile(io.BytesIO(content)), zipfile.ZipFile(tpl.path)
    assert z.namelist() == original.namelist()
    assert {n for n in z.namelist() if n.startswith("xl/ctrlProps/") and b'checked="Checked"' in z.read(n)} == {
        "xl/ctrlProps/ctrlProp2.xml", "xl/ctrlProps/ctrlProp4.xml"}


# ---------------------------------------------------------------- countdown & reminders

def test_quarter_status_due_then_overdue(db, venues):
    a, b = venues
    _services(db, a, ["2026-02-08", "2026-03-15"])
    _services(db, b, ["2026-03-01"], settlement="cash")         # cash without form: no reminder
    _services(db, a, ["2026-04-02"])                             # running quarter
    status = quarters.quarter_status(db, today=TODAY)
    assert (status.label, status.end, status.days_left, status.current_count) == ("Q2/2026", dt.date(2026, 6, 30), 86, 1)
    assert [(r.label, r.count, r.total, r.overdue) for r in status.reminders] == [("Q1/2026", 2, 4000, False)]
    assert status.reminders[0].deadline == dt.date(2026, 4, 14)
    later = quarters.quarter_status(db, today=dt.date(2026, 4, 15))
    assert later.overdue and not later.due


@pytest.mark.needs_forms
def test_submitted_quarter_is_no_longer_reminded(db, venues, tmp_path):
    a, _ = venues
    ids = _services(db, a, ["2026-02-08"])
    created = requests.create_requests(db, requests.build_groups(db, ids, today=TODAY), profile=PROFILE,
                                       options=FormOptions(), data_dir=tmp_path)
    assert quarters.quarter_status(db, today=TODAY).reminders[0].drafts == 1   # still reminded: only a draft
    requests.submit(db, created[0].request_id, "2026-04-06")
    assert quarters.quarter_status(db, today=TODAY).reminders == []


# ---------------------------------------------------------------- per-payer limits

def test_limits_per_payer_by_default_and_total_when_configured(db, venues):
    a, b = venues
    _services(db, a, ["2026-05-03"])
    _services(db, b, ["2026-05-03"], start_time="18:00")
    assert rules.day_totals_over_limit(db) == []                 # 20 € each, per payer fine
    settings.set(db, "limit_scope", "total")
    assert [d for d, _p, _t in rules.day_totals_over_limit(db)] == ["2026-05-03"]
    settings.set(db, "limit_scope", "payer")
    _services(db, a, ["2026-05-03"], start_time="20:00")
    [(date, payer_id, total)] = rules.day_totals_over_limit(db)
    advice = rules.day_limit_advice(db, date, payer_id=payer_id)
    assert total == 4000 and "(Eidenberg)" in rules.advice_text(advice) and "pro Tag und Zahler" in rules.advice_text(advice)


def test_yearly_limit_usage_per_payer(db, venues):
    a, b = venues
    _services(db, a, [f"2026-0{m}-0{d}" for m in range(1, 4) for d in range(1, 8)])   # 21 × 20 € = 420 €
    _services(db, b, ["2026-01-01"])
    usage = {u["payer"]: u["used"] for u in rules.year_limit_usage(db)}
    assert usage == {"Eidenberg": 42000, "Musterort": 2000}
    settings.set(db, "limit_scope", "total")
    assert [u["used"] for u in rules.year_limit_usage(db)] == [44000]


# ---------------------------------------------------------------- check-outs keep the form type

def test_checkout_restores_quarterly_requests_and_reads_v1(db, venues, tmp_path):
    a, _ = venues
    ids = _services(db, a, ["2026-02-08", "2026-03-15"])
    requests.mark_manual(db, ids, "2026-04-06")
    created = checkouts.create(db, kind="full", data_dir=tmp_path)
    payload = json.loads((tmp_path / created.json_file).read_text())
    assert payload["v"] == 3 and payload["R"][0][6:] == ["quarter", None, None, None]
    fresh_path = tmp_path / "fresh.sqlite"
    from dienstwerk.db.connection import connect
    from dienstwerk.db.migrate import migrate
    fresh = connect(fresh_path)
    migrate(fresh)
    restore.apply(fresh, [payload])
    assert tuple(fresh.execute("SELECT form_type, period FROM pay_request").fetchone()) == ("quarter", "2026-01")
    old = dict(payload, v=1, R=[r[:6] for r in payload["R"]])            # a check-out written by version 1.0
    plan = restore.plan(fresh, [old])
    assert [d.text for d in plan.differences] == ["Anforderung Nr. 1: Formular: quarter → month"]


# ---------------------------------------------------------------- German date/time input

@pytest.mark.parametrize("text, expected", [
    ("6.1.", "2026-01-06"), ("6.1", "2026-01-06"), ("06.01.25", "2025-01-06"), ("6.1.2025", "2025-01-06"),
    ("2025-01-06", "2025-01-06")])
def test_lenient_date_input(text, expected):
    assert parse_date_input(text, today=dt.date(2026, 11, 26)) == expected


@pytest.mark.parametrize("text, expected", [("930", "09:30"), ("1830", "18:30"), ("18", "18:00"), ("9.30", "09:30"),
                                            ("9h30", "09:30"), ("9 Uhr", "09:00"), ("09:30", "09:30")])
def test_lenient_time_input(text, expected):
    assert parse_time_input(text) == expected


def test_lenient_time_rejects_12_hour_format():
    with pytest.raises(ValueError, match="24-Stunden"):
        parse_time_input("9:30 PM")


# ---------------------------------------------------------------- web

def test_web_fields_use_german_format(web):
    page = web.client.get("/").get_data(as_text=True)
    assert 'type="date"' not in page and 'type="time"' not in page
    assert 'placeholder="TT.MM.JJJJ"' in page and 'placeholder="HH:MM"' in page
    today = dt.date.today()
    assert f'value="{today:%d.%m.%Y}"' in page
    resp = entry(web, date="20.4.2025", start_time="930", note="Kurzform")
    assert resp.status_code == 302
    assert db_rows(web, "SELECT date, start_time FROM service") == [("2025-04-20", "09:30")]
    sid = db_rows(web, "SELECT id FROM service")[0][0]
    edit = web.client.get(f"/dienst/{sid}").get_data(as_text=True)
    assert 'value="20.04.2025"' in edit and 'value="09:30"' in edit


@pytest.mark.needs_forms
def test_web_auto_quarterly_preview_and_reminder(web, monkeypatch):
    monkeypatch.setenv("DIENSTWERK_CONFIG_DIR", str(web.env.tmp / "config"))
    save_profile(PROFILE)
    last_year = dt.date.today().year - 1
    for d in (f"{last_year}-01-11", f"{last_year}-02-08"):
        entry(web, date=d, note="alt")
    ids = [r[0] for r in db_rows(web, "SELECT id FROM service ORDER BY number")]
    page = web.client.get("/").get_data(as_text=True)
    assert "Überfällig" in page and f"Q1/{last_year}" in page                       # reminder banner on every page
    page = web.client.get(f"/anforderungen/neu?quartal={last_year}-Q1").get_data(as_text=True)
    assert f"alle noch nicht angeforderten Dienste aus Q1/{last_year}" in page and "Quartalsformular" in page
    preview = web.client.post("/anforderungen/vorschau", data={"csrf_token": TOKEN, "service_id": ids}).get_data(as_text=True)
    assert f"Muster_Eidenberg_{last_year}_Q1.xlsx" in preview and "quarter-grid" in preview
    month = web.client.post("/anforderungen/vorschau", data={"csrf_token": TOKEN, "service_id": ids,
                                                            "form_mode": "month"}).get_data(as_text=True)
    assert f"Muster_Eidenberg_{last_year}_Jän.xlsx" in month and f"Muster_Eidenberg_{last_year}_Feb.xlsx" in month
    resp = web.client.post("/anforderungen/erzeugen", data={"csrf_token": TOKEN, "service_id": ids})
    assert db_rows(web, "SELECT form_type, status FROM pay_request") == [("quarter", "draft")]
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert f"Q1/{last_year}" in page and "Quartalsformular" in page
    rid = db_rows(web, "SELECT id FROM pay_request")[0][0]
    post(web, f"/anforderungen/{rid}/eingereicht", date="1.2.")
    assert "Überfällig" not in web.client.get("/").get_data(as_text=True)


def test_web_overview_countdown_and_limit_setting(web):
    page = web.client.get("/uebersicht").get_data(as_text=True)
    assert "Das laufende Quartal" in page and "einreichen" in page
    page = web.client.get("/einstellungen").get_data(as_text=True)
    assert re.search(r'name="limit_scope" value="payer" checked', page)
    post(web, "/einstellungen", default_fee="20,00", limit_day="30,00", limit_year="1000,00", activity="",
         filename_month="{surname}_{payer_short}_{year}_{mon}.xlsx", limit_scope="total")
    with web.store, web.store.read() as conn:
        assert settings.get(conn, "limit_scope") == "total"
