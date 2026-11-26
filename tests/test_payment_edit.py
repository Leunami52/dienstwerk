"""Adding services to an existing payment, moving ("stealing") them from other payments."""

import re

import pytest

from dienstwerk.domain import catalog, payments, services
from dienstwerk.domain.payments import PaymentError

from test_web import TOKEN, db_rows, post, web  # noqa: F401  (fixture)


@pytest.fixture
def setup(db):
    a = catalog.ensure_venue(db, "Eidenberg")
    b = catalog.ensure_venue(db, "Musterort")
    ids = [services.create_service(db, date=d, venue_id=v) for d, v in
           [("2025-01-06", a), ("2025-01-12", a), ("2025-01-19", b), ("2025-01-26", a)]]
    first = payments.record(db, ids[:1], received_on="2025-02-01", amount_cents=None)
    second = payments.record(db, ids[1:2], received_on="2025-02-15", amount_cents=None)
    return ids, first, second


def paid_by(db):
    return dict(db.execute("SELECT number, payment_id FROM service ORDER BY number").fetchall())


def test_add_unpaid_service_and_refresh_payer(db, setup):
    ids, first, _ = setup
    result = payments.add_services(db, first, [ids[2]])
    assert result.added == [3] and result.moved_from == {}
    assert paid_by(db)[3] == first
    assert db.execute("SELECT payer_id FROM payment WHERE id = ?", (first,)).fetchone()[0] is None  # two payers now
    assert payments.expected_cents(db, first) == 4000
    assert db.execute("SELECT amount_cents FROM payment WHERE id = ?", (first,)).fetchone()[0] == 2000  # unchanged
    assert payments.match_amount(db, first) == 4000


def test_moving_requires_explicit_permission(db, setup):
    ids, first, second = setup
    with pytest.raises(PaymentError, match="Bereits in einer anderen Zahlung: Nr. 2 \\(Zahlung vom 15.02.2025\\)"):
        payments.add_services(db, first, [ids[1]])
    assert paid_by(db)[2] == second


def test_steal_from_other_payment_and_report_emptied(db, setup):
    ids, first, second = setup
    result = payments.add_services(db, first, [ids[1], ids[3]], allow_move=True)
    assert result.added == [2, 4]
    assert result.moved_from == {second: [2]}
    assert result.emptied == [second]
    assert paid_by(db)[2] == first and paid_by(db)[4] == first
    # the emptied payment still exists (the user decides whether to delete it)
    assert db.execute("SELECT deleted_at FROM payment WHERE id = ?", (second,)).fetchone()[0] is None


def test_already_in_this_payment_is_ignored(db, setup):
    ids, first, _ = setup
    assert payments.add_services(db, first, [ids[0]]).added == []


def test_deleted_service_cannot_be_added(db, setup):
    ids, first, _ = setup
    db.execute("UPDATE service SET deleted_at = 'x' WHERE id = ?", (ids[3],))
    with pytest.raises(PaymentError, match="existiert nicht mehr"):
        payments.add_services(db, first, [ids[3]])


# ---------------------------------------------------------------- web

def _payments(web):
    return db_rows(web, "SELECT id, received_on FROM payment ORDER BY received_on")


def test_web_add_and_steal(web):
    for d in ("2025-01-06", "2025-01-12", "2025-01-19"):
        post(web, "/dienst/neu", date=d, start_time="10:00", venue_id=web.venue, fee="", note="", then="list")
    ids = [r[0] for r in db_rows(web, "SELECT id FROM service ORDER BY number")]
    web.client.post("/zahlungen/neu", data={"csrf_token": TOKEN, "service_id": ids[0], "received_on": "2025-02-01", "method": "transfer"})
    web.client.post("/zahlungen/neu", data={"csrf_token": TOKEN, "service_id": ids[1], "received_on": "2025-02-15", "method": "transfer"})
    (first, _), (second, _) = _payments(web)

    page = web.client.get(f"/zahlungen/{first}").get_data(as_text=True)
    section = page.split('id="hinzufuegen"')[1]
    assert "19.01.2025" in section and "12.01.2025" not in section  # only unpaid ones by default
    page = web.client.get(f"/zahlungen/{first}?andere=1&zahler=").get_data(as_text=True)
    assert "Aus der Zahlung vom 15.02.2025" in page and "wird hierher verschoben" in page

    # without permission, a service of another payment is refused
    resp = web.client.post(f"/zahlungen/{first}/hinzufuegen", data={"csrf_token": TOKEN, "service_id": ids[1]})
    assert "Bereits in einer anderen Zahlung" in web.client.get(resp.headers["Location"]).get_data(as_text=True)

    resp = web.client.post(f"/zahlungen/{first}/hinzufuegen",
                           data={"csrf_token": TOKEN, "service_id": [ids[1], ids[2]], "allow_move": "1"})
    page = web.client.get(resp.headers["Location"]).get_data(as_text=True)
    assert "2 Dienst(e) hinzugefügt: Nr. 2, 3." in page
    assert "Aus der Zahlung vom 15.02.2025 übernommen: Nr. 2." in page
    assert "hat jetzt keine Dienste mehr" in page and f"/zahlungen/{second}" in page
    assert "Betrag auf 60,00 € setzen" in page

    post(web, f"/zahlungen/{first}/betrag-angleichen")
    assert db_rows(web, "SELECT amount_cents FROM payment WHERE id = ?", (first,)) == [(6000,)]
    assert not re.search(r"Betrag auf [\d,]+ € setzen", web.client.get(f"/zahlungen/{first}").get_data(as_text=True))
