"""Request lifecycle, file generation, payments – on the domain level."""

import pytest

from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import migrate, schema_version
from dienstwerk.domain import catalog, payments, requests, services, settings
from dienstwerk.domain.payments import PaymentError
from dienstwerk.domain.requests import FormOptions, RequestError
from dienstwerk.forms.xlsx_filler import load_template
from dienstwerk.profile import Profile

PROFILE = Profile(surname="Muster", given_name="Maria", svnr="1237010180", birth_date="01.01.1980",
                  address="Hauptstraße 1, 4000 Musterort", iban="AT61 1904 3002 3457 3201")


def status(db):
    return dict(db.execute("SELECT number, status FROM v_service").fetchall())


@pytest.fixture
def data(db):
    a = catalog.ensure_venue(db, "Eidenberg")
    b = catalog.ensure_venue(db, "Musterort")
    ids = [
        services.create_service(db, date="2026-01-06", venue_id=a),
        services.create_service(db, date="2026-01-11", venue_id=a),
        services.create_service(db, date="2026-01-18", venue_id=b),
        services.create_service(db, date="2026-02-01", venue_id=a),
        services.create_service(db, date="2026-02-08", venue_id=a, fee_cents=0),
    ]
    return ids


def test_groups_one_form_per_payer_and_month(db, data):
    groups = requests.build_groups(db, data[:4], mode="month")
    assert [(g.payer_short, g.period, g.total) for g in groups] == [
        ("Eidenberg", "2026-01", 4000), ("Musterort", "2026-01", 2000), ("Eidenberg", "2026-02", 2000)]
    assert groups[0].day_amounts == {6: 2000, 11: 2000}


def test_zero_fee_and_paid_services_are_rejected(db, data):
    with pytest.raises(RequestError, match="0 €"):
        requests.build_groups(db, [data[4]])
    payments.record(db, [data[0]], received_on="2026-03-01", amount_cents=None)
    with pytest.raises(RequestError, match="bereits bezahlt"):
        requests.build_groups(db, [data[0]], include_requested=True)


@pytest.mark.needs_forms
def test_create_submit_void_and_file_names(db, data, tmp_path):
    groups = requests.build_groups(db, data[:3], mode="month")
    created = requests.create_requests(db, groups, profile=PROFILE,
                                       options=FormOptions("", "2026-02-02", "transfer"), data_dir=tmp_path)
    assert [c.file_name for c in created] == ["requests/2026/Muster_Eidenberg_2026_Jän.xlsx",
                                              "requests/2026/Muster_Musterort_2026_Jän.xlsx"]
    assert all((tmp_path / c.file_name).exists() for c in created)
    assert status(db)[1] == "draft"
    with pytest.raises(RequestError, match="Formularentwurf"):  # drafts are not offered again …
        requests.build_groups(db, [data[0]])
    assert requests.build_groups(db, [data[0]], include_requested=True)  # … except in an emergency

    requests.submit(db, created[0].request_id, "2026-02-03")
    assert status(db)[1] == "requested"
    requests.void(db, created[1].request_id)
    assert status(db)[3] == "open"

    # same payer and month again (after voiding) → a new, unique file name
    again = requests.create_requests(db, requests.build_groups(db, [data[2]], mode="month"),
                                     profile=PROFILE, options=FormOptions(), data_dir=tmp_path)
    assert again[0].file_name == "requests/2026/Muster_Musterort_2026_Jän_2.xlsx"


def test_day_limit_blocks_generation(db, data, tmp_path):
    venue = db.execute("SELECT venue_id FROM service WHERE id = ?", (data[0],)).fetchone()[0]
    extra = services.create_service(db, date="2026-01-06", venue_id=venue, note="Abendmesse")
    groups = requests.build_groups(db, [data[0], extra], mode="month")
    assert groups[0].problems and groups[0].problem_dates == ["2026-01-06"]
    with pytest.raises(RequestError, match="Tageslimit"):
        requests.create_requests(db, groups, profile=PROFILE, options=FormOptions(), data_dir=tmp_path)
    assert not list(tmp_path.rglob("*.xlsx"))


@pytest.mark.needs_forms
def test_failed_generation_removes_written_files(db, data, tmp_path, monkeypatch):
    calls = {"n": 0}
    original = requests.fill

    def flaky(template, form):
        calls["n"] += 1
        if calls["n"] == 2:
            raise RuntimeError("boom")
        return original(template, form)

    monkeypatch.setattr(requests, "fill", flaky)
    with pytest.raises(RuntimeError):
        requests.create_requests(db, requests.build_groups(db, data[:3], mode="month"), profile=PROFILE,
                                 options=FormOptions(), data_dir=tmp_path)
    assert not list(tmp_path.rglob("*.xlsx"))


@pytest.mark.needs_forms
def test_regenerate_and_manual(db, data, tmp_path):
    count = requests.mark_manual(db, data[:2], "2026-02-01", mode="month")
    assert count == 1 and status(db)[1] == "requested"
    rid = db.execute("SELECT id FROM pay_request").fetchone()[0]
    rel = requests.regenerate(db, rid, profile=PROFILE, data_dir=tmp_path)
    assert (tmp_path / rel).exists()
    assert db.execute("SELECT file_sha256 IS NOT NULL FROM pay_request").fetchone()[0] == 1


def test_month_abbreviations_follow_settings(db, data, tmp_path):
    settings.set(db, "form.filename_month", "{year}-{month}_{payer_short}.xlsx")
    g = requests.build_groups(db, [data[3]], mode="month")[0]
    assert requests.file_name(db, PROFILE, g, tmp_path) == "requests/2026/2026-02_Eidenberg.xlsx"


def test_bulk_payment_and_mismatch(db, data):
    pid = payments.record(db, data[:3], received_on="2026-03-01", amount_cents=4000, method="transfer", reference="R-1")
    assert {k: v for k, v in status(db).items() if k <= 3} == {1: "paid", 2: "paid", 3: "paid"}
    assert payments.expected_cents(db, pid) == 6000
    assert db.execute("SELECT payer_id FROM payment").fetchone()[0] is None  # two payers
    with pytest.raises(PaymentError, match="Bereits bezahlt"):
        payments.record(db, [data[0]], received_on=None, amount_cents=None)
    payments.unlink(db, pid, data[2])
    assert status(db)[3] == "open"
    assert payments.delete(db, pid) == 2
    assert status(db)[1] == "open"


def test_migration_from_v1_keeps_data(tmp_path):
    """A database written by schema v1 (plain SQL, as the old program would have) migrates losslessly."""
    conn = connect(tmp_path / "v1.sqlite")
    migrate(conn, target=1)
    conn.executescript("""
        INSERT INTO payer (id, name, short_name, created_at, updated_at) VALUES ('p', 'Eidenberg', 'Eidenberg', 'x', 'x');
        INSERT INTO venue (id, name, default_payer_id, created_at, updated_at) VALUES ('v', 'Eidenberg', 'p', 'x', 'x');
        INSERT INTO service (id, number, date, venue_id, payer_id, fee_cents, created_at, updated_at)
            VALUES ('s', 1, '2025-01-06', 'v', 'p', 2000, 'x', 'x');
        INSERT INTO pay_request (id, number, payer_id, period, status, origin, created_at, updated_at)
            VALUES ('r', 1, 'p', '2025-01', 'submitted', 'imported', 'x', 'x');
        INSERT INTO request_item (request_id, service_id, amount_cents, created_at) VALUES ('r', 's', 2000, 'x');
    """)
    assert migrate(conn) == [2, 3, 4, 5]
    assert schema_version(conn) == 5
    assert tuple(conn.execute("SELECT number, form_json FROM pay_request").fetchone()) == (1, None)
    assert tuple(conn.execute("SELECT number, settlement, status FROM v_service").fetchone()) == (1, "form", "requested")
    assert conn.execute("SELECT default_settlement FROM venue").fetchone()[0] == "form"
