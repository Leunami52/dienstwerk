"""Check-outs, restore and quitting in the web UI; the desktop launcher."""

import io
import json
import re

from dienstbuch import launcher
from dienstbuch.domain import services

from test_web import TOKEN, db_rows, entry, post, web  # noqa: F401  (fixture)


def test_checkout_page_create_and_download(web):
    page = web.client.get("/checkouts").get_data(as_text=True)
    assert "Seit dem letzten Check-out hat sich nichts geändert" in page
    entry(web, note="Ostersonntag")
    entry(web, date="2025-05-01", note="Maiandacht")
    assert "<strong>2</strong> Dienste" in web.client.get("/checkouts").get_data(as_text=True)
    resp = post(web, "/checkouts/neu", kind="delta")
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "Check-out Nr. 1 (neu und geändert, 2 Dienste) erstellt" in page
    cid = db_rows(web, "SELECT id FROM checkout")[0][0]
    pdf = web.client.get(f"/checkouts/{cid}/datei.pdf")
    assert pdf.status_code == 200 and pdf.data.startswith(b"%PDF")
    data = json.loads(web.client.get(f"/checkouts/{cid}/datei.json").data)
    assert data["f"] == "dbco" and len(data["S"]) == 2
    assert "Maiandacht" in web.client.get(f"/checkouts/{cid}").get_data(as_text=True)
    resp = post(web, "/checkouts/neu", kind="delta")
    assert "nichts geändert" in web.client.get(resp.headers["Location"]).get_data(as_text=True)


def test_request_preselect_from_checkout(web):
    entry(web, note="Ostersonntag")
    post(web, "/checkouts/neu", kind="delta")
    entry(web, date="2025-05-01", note="Maiandacht")
    cid = db_rows(web, "SELECT id FROM checkout")[0][0]
    page = web.client.get(f"/anforderungen/neu?checkout={cid}").get_data(as_text=True)
    assert "aus Check-out Nr. 1" in page
    assert page.count(" checked") == 1  # only the service from the check-out is pre-ticked


def _make_checkout_json(web):
    entry(web, note="Ostersonntag")
    entry(web, date="2025-05-01", note="Maiandacht")
    post(web, "/checkouts/neu", kind="full")
    cid = db_rows(web, "SELECT id FROM checkout")[0][0]
    return web.client.get(f"/checkouts/{cid}/datei.json").data


def test_restore_flow_from_json_upload(web):
    data = _make_checkout_json(web)
    sid = db_rows(web, "SELECT id FROM service WHERE number = 2")[0][0]
    post(web, f"/dienst/{sid}/loeschen")  # simulate loss by deletion → shows as a difference
    with web.store, web.store.transaction() as conn:  # and a real loss: the service row is gone
        conn.execute("DELETE FROM checkout_item")
        conn.execute("DELETE FROM service WHERE number = 1")
    resp = web.client.post("/import/checkout/pruefen", content_type="multipart/form-data",
                           data={"csrf_token": TOKEN, "files": (io.BytesIO(data), "checkout.json")})
    page = resp.get_data(as_text=True)
    assert "Dienste Nr. 1" in page and "Dienst Nr. 2: gelöscht: ja → nein" in page
    token = re.search(r'name="token" value="([0-9a-f]{32})"', page).group(1)
    resp = post(web, "/import/checkout/ausfuehren", token=token, mode="missing")
    assert "Wiederhergestellt aus Check-out Nr. 1" in web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert db_rows(web, "SELECT number, deleted_at IS NULL FROM service ORDER BY number") == [(1, 1), (2, 0)]


def test_restore_flow_from_pasted_qr_texts(web):
    from dienstbuch.io.checkout_codec import encode_qr_texts

    payload = json.loads(_make_checkout_json(web))
    with web.store, web.store.transaction() as conn:
        conn.execute("DELETE FROM checkout_item")
        conn.execute("DELETE FROM service")
    text = "\n".join(reversed(encode_qr_texts(payload)))
    page = post(web, "/import/checkout/pruefen", qr_text=text).get_data(as_text=True)
    assert "Dienste Nr. 1, 2" in page
    token = re.search(r'name="token" value="([0-9a-f]{32})"', page).group(1)
    post(web, "/import/checkout/ausfuehren", token=token)
    assert db_rows(web, "SELECT COUNT(*) FROM service") == [(2,)]


def test_restore_with_unreadable_input(web):
    page = post(web, "/import/checkout/pruefen", qr_text="kein QR-Text").get_data(as_text=True)
    assert "keine Check-out-Daten gelesen" in page


def test_quit_button_calls_shutdown(web):
    called = []
    web.client.application.config["SHUTDOWN"] = lambda: called.append(True)
    assert "Beenden" in web.client.get("/").get_data(as_text=True)
    page = post(web, "/beenden").get_data(as_text=True)
    assert called == [True] and "wurde beendet" in page


def test_launcher_install_and_remove(tmp_path, monkeypatch):
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path))
    monkeypatch.setattr(launcher, "executable", lambda: "/home/x/.local/bin/dienstbuch")
    monkeypatch.setattr(launcher, "_refresh_caches", lambda: None)
    created = launcher.install()
    desktop = (tmp_path / "applications" / "dienstbuch.desktop").read_text()
    assert 'Exec="/home/x/.local/bin/dienstbuch" serve' in desktop and "Icon=dienstbuch" in desktop
    assert (tmp_path / "icons/hicolor/scalable/apps/dienstbuch.svg").read_text().startswith("<svg")
    assert len(created) == 2
    assert len(launcher.remove()) == 2 and not (tmp_path / "applications" / "dienstbuch.desktop").exists()
