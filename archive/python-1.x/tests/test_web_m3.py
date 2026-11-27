"""Web flows of M3: profile, request generation, submission, payments, quick paid, daily-limit fixes."""

import io
import zipfile

import pytest

from dienstwerk.domain import catalog, services
from dienstwerk.profile import Profile, save_profile
from dienstwerk.web.app import create_app

from conftest import rows

TOKEN = "t"


@pytest.fixture
def web(env, monkeypatch):
    monkeypatch.setenv("DIENSTWERK_CONFIG_DIR", str(env.tmp / "config"))
    data = env.tmp / "Sync"
    store = env.store("laptop", data)
    with store:
        store.create_new()
        with store.transaction() as conn:
            a = catalog.ensure_venue(conn, "Eidenberg")
            b = catalog.ensure_venue(conn, "Musterort")
            ids = [services.create_service(conn, date=d, venue_id=v, note=n) for d, v, n in [
                ("2026-01-06", a, "Dreikönig"), ("2026-01-11", a, None), ("2026-01-18", b, None)]]
    app = create_app(data, store.state_dir, store.device)
    client = app.test_client()
    with client.session_transaction() as s:
        s["csrf_token"] = TOKEN

    class W:
        pass

    w = W()
    w.client, w.store, w.data, w.ids, w.env = client, store, data, ids, env
    return w


def post(w, url, **data):
    return w.client.post(url, data={"csrf_token": TOKEN, **data})


def q(w, sql, params=()):
    with w.store:
        return rows(w.store, sql, params)


def follow(w, resp):
    return w.client.get(resp.headers["Location"]).get_data(as_text=True)


def with_profile():
    save_profile(Profile(surname="Muster", given_name="Maria", svnr="1237010180", birth_date="01.01.1980",
                         address="Hauptstraße 1, 4000 Musterort", iban="AT61 1904 3002 3457 3201"))




def test_all_new_pages_render(web):
    for url in ["/anforderungen", "/anforderungen/neu", "/zahlungen", "/zahlungen/neu", "/profil"]:
        assert web.client.get(url).status_code == 200, url


def test_profile_validates_iban_and_saves(web):
    resp = post(web, "/profil", surname="Muster", given_name="Maria", svnr="1237010180", birth_date="1.1.1980",
                address="x", iban="AT61 1904 3002 3457 3202", bic="", payment_method="transfer", signature_name="")
    assert resp.status_code == 400 and "ungültig" in resp.get_data(as_text=True)
    resp = post(web, "/profil", surname="Muster", given_name="Maria", svnr="1237010180", birth_date="1.1.1980",
                address="x", iban="at611904300234573201", bic="", payment_method="transfer", signature_name="")
    assert resp.status_code == 302
    page = follow(web, resp)
    assert "AT61 1904 3002 3457 3201" in page and "01.01.1980" in page


def test_missing_profile_blocks_generation(web):
    page = web.client.get("/anforderungen/neu").get_data(as_text=True)
    assert "fehlen noch persönliche Daten" in page
    resp = post(web, "/anforderungen/erzeugen", service_id=web.ids[0])
    assert resp.headers["Location"].endswith("/profil")


@pytest.mark.needs_forms
def test_full_request_and_payment_flow(web):
    with_profile()
    page = web.client.get("/anforderungen/neu").get_data(as_text=True)
    assert "Dreikönig" in page and page.count('name="service_id"') == 3

    resp = web.client.post("/anforderungen/vorschau", data={"csrf_token": TOKEN, "service_id": web.ids,
                                                            "activity": "Organist:in", "sign_date": "2026-02-02",
                                                            "payment_method": "transfer", "form_mode": "month"})
    preview = resp.get_data(as_text=True)
    assert "Muster_Eidenberg_2026_Jän.xlsx" in preview and "Muster_Musterort_2026_Jän.xlsx" in preview
    assert "2 Formulare" in preview and "disabled" not in preview.split("erzeugen (als Entwurf)")[0][-200:]

    resp = web.client.post("/anforderungen/erzeugen", data={"csrf_token": TOKEN, "service_id": web.ids,
                                                            "activity": "Organist:in", "sign_date": "2026-02-02",
                                                            "payment_method": "transfer", "form_mode": "month"})
    page = follow(web, resp)
    assert "Formular erzeugt: Muster_Eidenberg_2026_Jän.xlsx" in page and "herunterladen" in page
    assert sorted(p.name for p in (web.data / "requests" / "2026").iterdir()) == [
        "Muster_Eidenberg_2026_Jän.xlsx", "Muster_Musterort_2026_Jän.xlsx"]
    reqs = q(web, "SELECT id, number, status FROM pay_request ORDER BY number")
    assert [r[2] for r in reqs] == ["draft", "draft"]

    download = web.client.get(f"/anforderungen/{reqs[0][0]}/datei")
    assert download.status_code == 200
    assert "Muster_Eidenberg_2026_J" in download.headers["Content-Disposition"]
    assert "xl/worksheets/sheet1.xml" in zipfile.ZipFile(io.BytesIO(download.data)).namelist()

    post(web, f"/anforderungen/{reqs[0][0]}/eingereicht", date="2026-02-03")
    assert q(web, "SELECT status, submitted_on FROM pay_request WHERE id = ?", (reqs[0][0],)) == [("submitted", "2026-02-03")]
    assert "angefordert" in web.client.get(f"/anforderungen/{reqs[0][0]}").get_data(as_text=True)

    page = web.client.get(f"/zahlungen/neu?anforderung={reqs[0][0]}").get_data(as_text=True)
    assert page.count("checked") >= 2
    resp = web.client.post("/zahlungen/neu", data={"csrf_token": TOKEN, "service_id": web.ids[:2],
                                                   "received_on": "2026-03-01", "amount": "30", "method": "transfer"})
    page = follow(web, resp)
    assert "Zahlung über 30,00 €" in page and "Achtung: erhalten 30,00 €" in page
    assert dict(q(web, "SELECT number, status FROM v_service"))[1] == "paid"
    assert "Dienste: 40,00 €" in web.client.get("/zahlungen").get_data(as_text=True)


def test_preview_shows_day_limit_problem(web):
    with_profile()
    with web.store, web.store.transaction() as conn:
        venue = conn.execute("SELECT id FROM venue WHERE name = 'Eidenberg'").fetchone()[0]
        extra = services.create_service(conn, date="2026-01-06", venue_id=venue, start_time="05:30", note="Mette")
    resp = web.client.post("/anforderungen/vorschau", data={"csrf_token": TOKEN, "service_id": [web.ids[0], extra]})
    page = resp.get_data(as_text=True)
    assert "Tageslimit überschritten" in page and "disabled" in page


def test_manual_request(web):
    resp = web.client.post("/anforderungen/manuell", data={"csrf_token": TOKEN, "service_id": web.ids[:2],
                                                           "sign_date": "2026-02-01"})
    assert "als angefordert markiert" in follow(web, resp)
    assert q(web, "SELECT origin, status, file_name FROM pay_request") == [("manual", "submitted", None)]


def test_quick_paid_and_undo(web):
    resp = post(web, f"/dienst/{web.ids[0]}/bezahlt", next="/")
    page = follow(web, resp)
    assert "als bezahlt markiert" in page and "Rückgängig" in page
    payment = q(web, "SELECT id, amount_cents FROM payment")[0]
    assert payment[1] == 2000
    post(web, f"/zahlungen/{payment[0]}/loeschen")
    assert dict(q(web, "SELECT number, status FROM v_service"))[1] == "open"


def test_resolve_day_limit_from_overview(web):
    with web.store, web.store.transaction() as conn:
        venue = conn.execute("SELECT id FROM venue WHERE name = 'Eidenberg'").fetchone()[0]
        night = services.create_service(conn, date="2026-01-06", venue_id=venue, start_time="05:30", note="Osternacht")
    page = web.client.get("/uebersicht?jahr=2026").get_data(as_text=True)
    assert "„Osternacht, 05:30“ auf den Vortag" in page
    post(web, "/tageslimit", date="2026-01-06", action=f"shift:{night}", next="/uebersicht")
    assert q(web, "SELECT date FROM service WHERE id = ?", (night,)) == [("2026-01-05",)]

    with web.store, web.store.transaction() as conn:
        extra = services.create_service(conn, date="2026-01-11", venue_id=venue, note="Abendmesse")
    post(web, "/tageslimit", date="2026-01-11", action=f"reduce:{extra}", next="/uebersicht")
    assert q(web, "SELECT fee_cents FROM service WHERE id = ?", (extra,)) == [(1000,)]


def test_download_rejects_unknown_request(web):
    assert web.client.get("/anforderungen/nope/datei").status_code == 404


def test_preview_offers_fix_buttons_and_returns_to_selection(web):
    with_profile()
    with web.store, web.store.transaction() as conn:
        venue = conn.execute("SELECT id FROM venue WHERE name = 'Eidenberg'").fetchone()[0]
        night = services.create_service(conn, date="2026-01-06", venue_id=venue, start_time="05:30", note="Mette")
    page = web.client.post("/anforderungen/vorschau", data={"csrf_token": TOKEN, "service_id": [web.ids[0], night]}).get_data(as_text=True)
    assert "„Mette, 05:30“ auf den Vortag verschieben" in page
    import re
    back = re.search(r'name="next" value="([^"]+)"', page).group(1).replace("&amp;", "&")
    resp = post(web, "/tageslimit", date="2026-01-06", action=f"shift:{night}", next=back)
    assert resp.headers["Location"].startswith("/anforderungen/neu?d=")
    assert q(web, "SELECT date FROM service WHERE id = ?", (night,)) == [("2026-01-05",)]
