"""Web UI through Flask's test client (real store, real files)."""

import re

import pytest

from dienstwerk.domain import catalog, settings
from dienstwerk.web.app import create_app

from conftest import add_service, rows

TOKEN = "test-token"


@pytest.fixture
def web(env):
    data = env.tmp / "Sync"
    store = env.store("laptop", data)
    with store:
        store.create_new()
        with store.transaction() as conn:
            venue = catalog.ensure_venue(conn, "Eidenberg")
            catalog.ensure_venue(conn, "Musterort")
    app = create_app(data, store.state_dir, store.device)
    app.config["TESTING"] = True
    client = app.test_client()
    with client.session_transaction() as s:
        s["csrf_token"] = TOKEN

    class Web:
        pass

    w = Web()
    w.client, w.store, w.venue, w.env, w.data = client, store, venue, env, data
    return w


def post(web, url, **data):
    return web.client.post(url, data={"csrf_token": TOKEN, **data})


def entry(web, **overrides):
    data = {"date": "2025-04-20", "start_time": "10:00", "venue_id": web.venue, "fee": "", "note": "", "then": "list"}
    data.update(overrides)
    return post(web, "/dienst/neu", **data)


def db_rows(web, sql, params=()):
    with web.store:
        return rows(web.store, sql, params)


def test_pages_render(web):
    for url in ["/", "/uebersicht", "/orte", "/papierkorb", "/einstellungen", "/sync", "/ping"]:
        assert web.client.get(url).status_code == 200, url


def test_post_without_csrf_token_is_rejected(web):
    resp = web.client.post("/dienst/neu", data={"date": "2025-01-01", "venue_id": web.venue})
    assert resp.status_code == 400
    assert db_rows(web, "SELECT COUNT(*) FROM service") == [(0,)]


def test_foreign_host_header_is_rejected(env):
    data = env.tmp / "Sync"
    store = env.store("laptop", data)
    with store:
        store.create_new()
    app = create_app(data, store.state_dir, store.device, allowed_hosts={"127.0.0.1:8765"})
    assert app.test_client().get("/", headers={"Host": "evil.example:8765"}).status_code == 400
    assert app.test_client().get("/", headers={"Host": "127.0.0.1:8765"}).status_code == 200


def test_quick_entry_creates_service_with_defaults(web):
    resp = entry(web, note="Ostersonntag")
    assert resp.status_code == 302
    assert db_rows(web, "SELECT number, date, start_time, fee_cents, note FROM service") == [
        (1, "2025-04-20", "10:00", 2000, "Ostersonntag")]
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "Dienst Nr. 1 gespeichert" in page and "Ostersonntag" in page


def test_save_and_next_keeps_date_and_venue(web):
    resp = entry(web, then="next", date="2024-12-24")
    assert "date=2024-12-24" in resp.headers["Location"] and "batch=1" in resp.headers["Location"]
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert 'value="24.12.2024"' in page  # always German format in the field


def test_validation_errors_keep_input(web):
    resp = entry(web, date="31.02.2025", fee="zwanzig", note="bleibt erhalten")
    page = resp.get_data(as_text=True)
    assert resp.status_code == 400
    assert "kein existierendes Datum" in page and "kein gültiger Betrag" in page and "bleibt erhalten" in page


def test_day_limit_suggests_saturday_and_shift_works(web):
    entry(web, note="Ostersonntag")
    resp = entry(web, start_time="05:30", note="Osternacht")
    page = resp.get_data(as_text=True)
    assert resp.status_code == 200 and "Tageslimit überschritten" in page
    assert "auf Samstag, 19.04.2025 verschieben" in page and "10,00 € weniger" in page
    resp = entry(web, start_time="05:30", note="Osternacht", limit_action="shift:pending")
    assert resp.status_code == 302
    assert db_rows(web, "SELECT date, note, fee_cents FROM service ORDER BY number") == [
        ("2025-04-20", "Ostersonntag", 2000), ("2025-04-19", "Osternacht", 2000)]


def test_day_limit_can_move_the_existing_service(web):
    entry(web, start_time="21:00", note="Osternacht")
    entry(web, note="Ostersonntag")  # shows dialog, nothing saved
    with web.store:
        night = rows(web.store, "SELECT id FROM service WHERE note = 'Osternacht'")[0][0]
    resp = entry(web, note="Ostersonntag", limit_action=f"shift:{night}")
    assert resp.status_code == 302
    assert db_rows(web, "SELECT note, date FROM service ORDER BY number") == [
        ("Osternacht", "2025-04-19"), ("Ostersonntag", "2025-04-20")]


def test_day_limit_reduce_lowers_fee_and_warns(web):
    entry(web, note="Ostersonntag")
    resp = entry(web, start_time="05:30", note="Osternacht", limit_action="reduce")
    assert db_rows(web, "SELECT fee_cents FROM service WHERE note = 'Osternacht'") == [(1000,)]
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "10,00 € weniger" in page


def test_day_limit_back_returns_to_form_without_saving(web):
    entry(web, note="Ostersonntag")
    resp = entry(web, start_time="05:30", note="Osternacht", limit_action="back")
    assert resp.status_code == 200 and "Osternacht" in resp.get_data(as_text=True)
    assert db_rows(web, "SELECT COUNT(*) FROM service") == [(1,)]


def test_edit_service(web):
    entry(web)
    sid = db_rows(web, "SELECT id FROM service")[0][0]
    assert web.client.get(f"/dienst/{sid}").status_code == 200
    resp = post(web, f"/dienst/{sid}", date="2025-04-21", start_time="", venue_id=web.venue, payer_id="",
                fee="25", note="Ostermontag")
    assert resp.status_code == 302
    assert db_rows(web, "SELECT date, start_time, fee_cents, note FROM service") == [("2025-04-21", None, 2500, "Ostermontag")]


def test_number_change_rejects_taken_numbers(web):
    entry(web)
    entry(web, date="2025-05-01")
    sid = db_rows(web, "SELECT id FROM service WHERE number = 2")[0][0]
    resp = post(web, f"/dienst/{sid}", date="2025-05-01", venue_id=web.venue, fee="20", change_number="1", number="1")
    assert resp.status_code == 400 and "bereits vergeben" in resp.get_data(as_text=True)
    resp = post(web, f"/dienst/{sid}", date="2025-05-01", venue_id=web.venue, fee="20", change_number="1", number="7")
    assert db_rows(web, "SELECT number FROM service ORDER BY number") == [(1,), (7,)]


def test_delete_and_restore(web):
    entry(web)
    sid = db_rows(web, "SELECT id FROM service")[0][0]
    resp = post(web, f"/dienst/{sid}/loeschen")
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "gelöscht" in page and "Rückgängig" in page
    assert "Noch keine Dienste" in page
    assert "Nr." in web.client.get("/papierkorb").get_data(as_text=True)
    post(web, f"/dienst/{sid}/wiederherstellen")
    assert db_rows(web, "SELECT deleted_at FROM service") == [(None,)]
    entry(web, date="2025-06-01")
    assert db_rows(web, "SELECT number FROM service ORDER BY number") == [(1,), (2,)]


def test_filters(web):
    entry(web, note="Ostersonntag")
    entry(web, date="2024-12-25", note="Christtag")
    page = web.client.get("/?jahr=2024").get_data(as_text=True)
    assert "Christtag" in page and "Ostersonntag" not in page
    page = web.client.get("/?suche=oster").get_data(as_text=True)
    assert "Ostersonntag" in page and "Christtag" not in page
    page = web.client.get("/?status=offen&datum=2024-12-25").get_data(as_text=True)
    assert "Christtag" in page and "Ostersonntag" not in page


def test_live_check_reports_duplicate_and_limit(web):
    entry(web, note="Ostersonntag")
    resp = post(web, "/dienst/pruefen", date="2025-04-20", start_time="10:00", venue_id=web.venue, fee="20")
    warnings = resp.get_json()["warnings"]
    assert any("doppelt" in w for w in warnings)
    assert any("Tageslimit" in w and "Samstag" in w for w in warnings)


def test_create_venue_with_new_payer_and_change_payer(web):
    resp = post(web, "/orte/neu", name="St. Anna", default_payer_id="__neu__", new_payer_short="Nordtal",
                new_payer_name="Pfarrteilgemeinde Nordtal", default_fee="25", default_time="09:30")
    assert resp.status_code == 302
    venue = db_rows(web, "SELECT v.id, p.short_name, v.default_fee_cents, v.default_time FROM venue v "
                         "JOIN payer p ON p.id = v.default_payer_id WHERE v.name = 'St. Anna'")[0]
    assert venue[1:] == ("Nordtal", 2500, "09:30")
    entry(web, venue_id=venue[0], date="2025-07-01")
    assert db_rows(web, "SELECT fee_cents FROM service") == [(2500,)]

    other = db_rows(web, "SELECT id FROM payer WHERE short_name = 'Eidenberg'")[0][0]
    post(web, f"/orte/{venue[0]}", name="St. Anna", default_payer_id=other, default_fee="25", active="1",
         apply_to_open="1")
    assert db_rows(web, "SELECT p.short_name FROM service s JOIN payer p ON p.id = s.payer_id") == [("Eidenberg",)]


def test_venue_name_must_be_unique_and_payer_short_filename_safe(web):
    resp = post(web, "/orte/neu", name="Eidenberg", default_payer_id="__neu__", new_payer_short="X")
    assert resp.status_code == 400 and "bereits einen Ort" in resp.get_data(as_text=True)
    resp = post(web, "/zahler/neu", short_name="A/B")
    assert resp.status_code == 400 and "Dateinamen" in resp.get_data(as_text=True)


def test_venue_with_services_cannot_be_deleted(web):
    entry(web)
    resp = post(web, f"/orte/{web.venue}/loeschen")
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "kann nicht gelöscht werden" in page


def test_payer_cycle_is_rejected(web):
    ids = dict(db_rows(web, "SELECT short_name, id FROM payer"))
    post(web, f"/zahler/{ids['Eidenberg']}", short_name="Eidenberg", parent_id=ids["Musterort"], active="1")
    resp = post(web, f"/zahler/{ids['Musterort']}", short_name="Musterort", parent_id=ids["Eidenberg"], active="1")
    assert resp.status_code == 400 and "Kreis" in resp.get_data(as_text=True)


def test_settings_activity(web):
    resp = post(web, "/einstellungen", default_fee="20,00", limit_day="30,00", limit_year="1000,00",
                activity="Organist:in", filename_pattern="{surname}_{payer_short}_{year}_{mon}.xlsx")
    assert resp.status_code == 302
    with web.store, web.store.read() as conn:
        assert settings.get(conn, "form.activity") == "Organist:in"
    resp = post(web, "/einstellungen", default_fee="20,00", limit_day="30,00", limit_year="1000,00",
                activity="", filename_pattern="{nachname}.xlsx")
    assert resp.status_code == 400 and "Unbekannte Platzhalter" in resp.get_data(as_text=True)


def test_overview_with_data(web):
    entry(web, note="Ostersonntag")
    entry(web, start_time="05:30", note="Osternacht", limit_action="reduce")
    page = web.client.get("/uebersicht?jahr=2025").get_data(as_text=True)
    assert "Betrag pro Monat 2025" in page and "Eidenberg" in page and "30,00 €" in page


def test_sync_auto_detects_changes_from_other_device(web):
    assert web.client.post("/sync/auto", headers={"X-CSRF-Token": TOKEN}).get_json()["changed"] is False
    other = web.env.store("desktop", web.data)
    with other:
        other.join()
        add_service(other, "2025-08-01")
    assert web.client.post("/sync/auto", headers={"X-CSRF-Token": TOKEN}).get_json()["changed"] is True
    assert "01.08.2025" in web.client.get("/").get_data(as_text=True)


def test_merge_notice_banner_and_acknowledge(web):
    with web.store, web.store.transaction() as conn:
        conn.execute("INSERT INTO merge_log (id, happened_at, device, details_json) VALUES "
                     "('x', '2026-01-01T00:00:00Z', 'desktop', '{\"summary\": [\"Nr. 2 war doppelt vergeben\"]}')")
    page = web.client.get("/").get_data(as_text=True)
    assert "1 Hinweis(e)" in page
    assert "Nr. 2 war doppelt vergeben" in web.client.get("/sync").get_data(as_text=True)
    post(web, "/sync/bestaetigen")
    assert "Hinweis(e). " not in web.client.get("/").get_data(as_text=True)
    assert re.search(r"Alle \d+ als gelesen", web.client.get("/sync").get_data(as_text=True)) is None
