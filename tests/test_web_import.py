"""CSV import through the web UI."""

import io

import pytest

from dienstwerk.domain import catalog
from dienstwerk.web.app import create_app

from conftest import rows
from test_import import GUIDE_EXAMPLE

TOKEN = "t"


@pytest.fixture
def web(env):
    data = env.tmp / "Sync"
    store = env.store("laptop", data)
    with store:
        store.create_new()
    app = create_app(data, store.state_dir, store.device)
    client = app.test_client()
    with client.session_transaction() as s:
        s["csrf_token"] = TOKEN
    return client, store, data


def upload(client, services: str, venues: str | None = None, auto: bool = True):
    data = {"csrf_token": TOKEN, "services": (io.BytesIO(services.encode("utf-8")), "meine_dienste.csv")}
    if venues is not None:
        data["venues"] = (io.BytesIO(venues.encode("utf-8")), "orte.csv")
    if auto:
        data["auto_venues"] = "1"
    return client.post("/import/pruefen", data=data, content_type="multipart/form-data")


def count(store, sql="SELECT COUNT(*) FROM service"):
    with store:
        return rows(store, sql)[0][0]


def token_of(page: str) -> str:
    import re
    return re.search(r'name="token" value="([0-9a-f]{32})"', page).group(1)


def test_page_and_templates(web):
    client, _, _ = web
    page = client.get("/import").get_data(as_text=True)
    assert "Papieraufzeichnungen importieren" in page and "bezahlt_am" in page
    resp = client.get("/import/vorlage/services.csv")
    assert resp.data.decode("utf-8-sig").startswith("nr;date;time;venue;fee;payer;settlement;requested")
    assert client.get("/import/vorlage/x.csv").status_code == 404


def test_check_then_import(web):
    client, store, data = web
    page = upload(client, GUIDE_EXAMPLE).get_data(as_text=True)
    assert "Keine Fehler" in page and "5 Dienste, 2 neue Orte" in page and "Jetzt importieren" in page
    assert count(store) == 0  # check writes nothing
    assert "services-" not in page
    token = token_of(page)
    resp = client.post("/import/ausfuehren", data={"csrf_token": TOKEN, "token": token, "auto_venues": "1"})
    assert resp.status_code == 302
    assert count(store) == 5
    assert "Importiert: 5 Dienste" in client.get(resp.headers["Location"]).get_data(as_text=True)
    assert not (store.state_dir / "uploads" / token).exists()
    assert list((data / "history" / "pre-import").iterdir())


def test_errors_block_and_show_line_numbers(web):
    client, store, _ = web
    page = upload(client, "nr;date;venue\n1;31.02.2025;A\n1;01.03.2025;A\n").get_data(as_text=True)
    assert "2 Fehler" in page and "meine_dienste.csv, Zeile 2" in page and "services-meine" not in page and "Jetzt importieren" not in page
    assert count(store) == 0


def test_with_venues_file(web):
    client, store, _ = web
    page = upload(client, "nr;date;venue\n1;01.06.2025;St. Anna\n",
                  "venue;payer;payer_name;fee\nSt. Anna;Nordtal;Pfarrteilgemeinde Nordtal;25\n", auto=False).get_data(as_text=True)
    token = token_of(page)
    client.post("/import/ausfuehren", data={"csrf_token": TOKEN, "token": token})
    assert count(store, "SELECT fee_cents FROM service") == 2500


def test_data_changed_between_check_and_import(web):
    client, store, _ = web
    token = token_of(upload(client, "nr;date;venue\n1;01.06.2025;A\n").get_data(as_text=True))
    with store, store.transaction() as conn:
        from dienstwerk.domain import services
        services.create_service(conn, date="2025-01-01", venue_id=catalog.ensure_venue(conn, "B"))  # takes Nr. 1
    resp = client.post("/import/ausfuehren", data={"csrf_token": TOKEN, "token": token, "auto_venues": "1"})
    assert resp.status_code == 409 and "existiert bereits" in resp.get_data(as_text=True)
    assert count(store) == 1


def test_cancel_and_bad_token(web):
    client, store, _ = web
    token = token_of(upload(client, GUIDE_EXAMPLE).get_data(as_text=True))
    client.post("/import/abbrechen", data={"csrf_token": TOKEN, "token": token})
    assert not (store.state_dir / "uploads" / token).exists()
    assert client.post("/import/ausfuehren", data={"csrf_token": TOKEN, "token": token}).status_code == 400
    assert client.post("/import/ausfuehren", data={"csrf_token": TOKEN, "token": "../../etc"}).status_code == 400
    assert count(store) == 0
