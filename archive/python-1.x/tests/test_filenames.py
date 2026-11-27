"""File-name settings, one per form type (A3)."""

import datetime as dt

import pytest

from dienstwerk.domain import catalog, filenames, requests, services, settings
from dienstwerk.profile import Profile, save_profile
from dienstwerk.util import utc_now

from test_web import db_rows, entry, post, web  # noqa: F401  (fixture)

PROFILE = Profile(surname="Muster", given_name="Maria")
TODAY = dt.date(2026, 7, 2)


@pytest.fixture
def venue(db):
    return catalog.ensure_venue(db, "Eidenberg")


def _names(db, ids, mode, tmp_path):
    reserved: set[str] = set()
    names = []
    for g in requests.build_groups(db, ids, mode=mode, today=TODAY):
        names.append(requests.file_name(db, PROFILE, g, tmp_path, reserved))
        reserved.add(names[-1])
    return names


def test_defaults_give_the_familiar_names(db, venue, tmp_path):
    month = [services.create_service(db, date="2026-06-07", venue_id=venue)]
    assert _names(db, month, "month", tmp_path) == ["requests/2026/Muster_Eidenberg_2026_Jun.xlsx"]
    nine = [services.create_service(db, date=f"2026-0{m}-{d:02d}", venue_id=venue)
            for m in (4, 5, 6) for d in (3, 10, 17)]
    assert _names(db, nine, "quarter", tmp_path) == ["requests/2026/Muster_Eidenberg_2026_Q2_Teil1.xlsx",
                                                     "requests/2026/Muster_Eidenberg_2026_Q2_Teil2.xlsx"]


def test_each_form_type_has_its_own_pattern(db, venue, tmp_path):
    settings.set(db, "form.filename_month", "{year}-{month} {payer_short}.xlsx")
    settings.set(db, "form.filename_quarter", "{payer_short} {quarter}-{year}.xlsx")       # without {part}
    settings.set(db, "form.filename_twoday", "{payer_short} {seq} {date1}.xlsx")
    june = services.create_service(db, date="2026-06-07", venue_id=venue)
    assert _names(db, [june], "month", tmp_path) == ["requests/2026/2026-06 Eidenberg.xlsx"]
    assert _names(db, [june], "twoday", tmp_path) == ["requests/2026/Eidenberg 2T01 07.06.2026.xlsx"]
    nine = [services.create_service(db, date=f"2026-0{m}-{d:02d}", venue_id=venue) for m in (4, 5, 6) for d in (3, 10, 17)]
    assert _names(db, nine, "quarter", tmp_path) == ["requests/2026/Eidenberg Q2-2026_Teil1.xlsx",     # parts kept apart
                                                     "requests/2026/Eidenberg Q2-2026_Teil2.xlsx"]


def test_pattern_from_version_1_1_becomes_the_monthly_pattern(db, venue, tmp_path):
    db.execute("INSERT INTO setting (key, value, updated_at) VALUES ('form.filename_pattern', ?, ?)",
               ('"{payer_short}_{year}_{mon}.xlsx"', utc_now()))
    assert settings.get(db, "form.filename_month") == "{payer_short}_{year}_{mon}.xlsx"
    assert settings.get(db, "form.filename_quarter") == settings.DEFAULTS["form.filename_quarter"]
    settings.set(db, "form.filename_month", "{year}_{mon}.xlsx")                            # the new key wins
    assert settings.get(db, "form.filename_month") == "{year}_{mon}.xlsx"


@pytest.mark.parametrize("form_type, pattern, error", [
    ("month", "{surname}.pdf", "auf .xlsx enden"),
    ("month", "{surname.xlsx", "geschweifte Klammern"),
    ("month", "{}.xlsx", "brauchen einen Namen"),
    ("month", "{quarter}.xlsx", "Unbekannte Platzhalter: {quarter}"),
    ("quarter", "{mon}.xlsx", "Unbekannte Platzhalter: {mon}"),
    ("twoday", "{part}.xlsx", "Unbekannte Platzhalter: {part}"),
])
def test_invalid_patterns(form_type, pattern, error):
    assert error in filenames.validate(form_type, pattern)


def test_rendered_names_are_file_system_safe():
    assert filenames.render("month", "{payer_short}/{mon}.xlsx", {"payer_short": "A:B", "mon": "Jän"}) == "A-B-Jän.xlsx"


def test_settings_page_three_fields_with_examples(web):
    save_profile(PROFILE)
    page = web.client.get("/einstellungen").get_data(as_text=True)
    for label, example in (("Dateiname Monatsformular", "Muster_Eidenberg_2026_Jul.xlsx"),
                           ("Dateiname Quartalsformular", "Muster_Eidenberg_2026_Q3.xlsx"),
                           ("Dateiname 2-Tage-Formular", "Muster_Eidenberg_07.06.2026+12.06.2026_2T01.xlsx")):
        assert label in page and example in page
    base = dict(default_fee="20,00", limit_day="30,00", limit_year="1000,00", activity="")
    resp = post(web, "/einstellungen", **base, filename_quarter="{payer_short}_{quarter}{part}.xlsx",
                filename_twoday="{mon}.xlsx", filename_month="")
    assert resp.status_code == 302
    with web.store, web.store.read() as conn:
        assert settings.get(conn, "form.filename_quarter") == "{payer_short}_{quarter}{part}.xlsx"
        assert settings.get(conn, "form.filename_twoday") == "{mon}.xlsx"
        assert settings.get(conn, "form.filename_month") == settings.DEFAULTS["form.filename_month"]  # empty = default
    resp = post(web, "/einstellungen", **base, filename_quarter="{seq}.xlsx")
    assert resp.status_code == 400 and "Unbekannte Platzhalter: {seq}" in resp.get_data(as_text=True)
