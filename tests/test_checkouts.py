"""Check-outs: planning (delta/full/combined), payload, QR codec, PDF, restore."""

import json
import random

import pytest

from dienstbuch.db.connection import connect
from dienstbuch.db.migrate import migrate
from dienstbuch.domain import catalog, checkouts, payments, repo, restore, services
from dienstbuch.domain.checkouts import CheckoutError
from dienstbuch.io.checkout_codec import decode_qr_texts, encode_qr_texts, read_files

PROJECTION = ("SELECT number, date, start_time, venue_name, payer_short, fee_cents, settlement, status, requested_on, "
              "paid_on, payment_method, payment_reference, note FROM v_service ORDER BY number")


@pytest.fixture
def data(db):
    a = catalog.ensure_venue(db, "Eidenberg")
    b = catalog.ensure_venue(db, "Musterort")
    ids = [services.create_service(db, date=d, venue_id=v, note=n, settlement=st) for d, v, n, st in [
        ("2025-01-06", a, "Dreikönig", None), ("2025-01-12", a, None, None), ("2025-01-19", b, "Hochzeit", "cash")]]
    from dienstbuch.domain import requests
    requests.mark_manual(db, ids[:2], "2025-02-01")
    payments.record(db, ids[:2], received_on="2025-03-01", amount_cents=None, reference="Ref 1")
    return ids


def test_delta_then_nothing_then_changes(db, data, tmp_path):
    first = checkouts.create(db, kind="delta", data_dir=tmp_path)
    assert first.count == 3 and (tmp_path / first.pdf_file).exists() and (tmp_path / first.json_file).exists()
    with pytest.raises(CheckoutError, match="nichts geändert"):
        checkouts.create(db, kind="delta", data_dir=tmp_path)
    repo.update(db, "service", data[2], {"fee_cents": 5000})                 # changed
    repo.soft_delete(db, "service", data[1])                                  # removed
    services.create_service(db, date="2025-02-02", venue_id=catalog.ensure_venue(db, "Eidenberg"))  # new
    items = {i.snapshot["nr"]: i.change for i in checkouts.plan(db, "delta")}
    assert items == {2: "removed", 3: "changed", 4: "new"}
    full = {i.snapshot["nr"] for i in checkouts.plan(db, "full")}
    assert full == {1, 3, 4}


def test_payment_change_marks_its_services_changed(db, data, tmp_path):
    checkouts.create(db, kind="delta", data_dir=tmp_path)
    pid = db.execute("SELECT payment_id FROM service WHERE id = ?", (data[0],)).fetchone()[0]
    payments.update(db, pid, {"reference": "neu"})
    assert sorted(i.snapshot["nr"] for i in checkouts.plan(db, "delta")) == [1, 2]


def test_combined_reproduces_old_state(db, data, tmp_path):
    first = checkouts.create(db, kind="delta", data_dir=tmp_path)
    repo.update(db, "service", data[0], {"note": "geändert"})
    second = checkouts.create(db, kind="delta", data_dir=tmp_path)
    combined = checkouts.plan(db, "combined", [first.checkout_id])
    assert {i.snapshot["nr"]: i.snapshot["note"] for i in combined}[1] == "Dreikönig"
    both = checkouts.plan(db, "combined", [first.checkout_id, second.checkout_id])
    assert {i.snapshot["nr"]: i.snapshot["note"] for i in both}[1] == "geändert"  # newest wins
    created = checkouts.create(db, kind="combined", source_ids=[first.checkout_id], data_dir=tmp_path)
    assert json.loads((tmp_path / created.json_file).read_text())["co"][3] == [1]


def test_qr_codec_roundtrip_any_order_and_problems():
    random.seed(5)
    payload = {"f": "dbco", "v": 1, "co": [9, "full", "2026-01-01T00:00:00.000Z", []], "P": [], "V": [], "R": [], "Z": [],
               "S": [[i, "2025-01-01", None, "Ort " + "".join(random.choices("abcdefgh", k=30)), "Z", 2000, "form", None,
                      None, [], "n", 0] for i in range(1, 400)]}
    texts = encode_qr_texts(payload)
    assert len(texts) > 1 and all(t.startswith("DB1:9:") for t in texts)
    random.shuffle(texts)
    decoded = decode_qr_texts(texts + texts[:1])  # duplicates are fine
    assert decoded.payloads == [payload] and not decoded.problems
    missing = decode_qr_texts(texts[1:])
    assert not missing.payloads and "fehlt" in missing.problems[0]
    broken = [t[:-5] + "AAAAA" if i == 0 else t for i, t in enumerate(texts)]
    assert "beschädigt" in decode_qr_texts(broken).problems[0]


def test_pdf_contains_data_and_scans_restore_it(db, data, tmp_path):
    created = checkouts.create(db, kind="full", data_dir=tmp_path, device="laptop")
    payload = json.loads((tmp_path / created.json_file).read_text())
    assert read_files([tmp_path / created.pdf_file]).payloads == [payload]        # embedded attachment
    import pypdfium2
    pages = []
    pdf = pypdfium2.PdfDocument(str(tmp_path / created.pdf_file))
    for i, page in enumerate(pdf):
        path = tmp_path / f"scan{i}.png"
        page.render(scale=110 / 72).to_pil().convert("L").save(path)              # like a mediocre scan
        pages.append(path)
    pdf.close()
    decoded = read_files(pages)
    assert decoded.payloads == [payload] and not decoded.problems


def test_restore_into_empty_database_is_exact_and_idempotent(db, data, tmp_path):
    created = checkouts.create(db, kind="full", data_dir=tmp_path)
    payload = json.loads((tmp_path / created.json_file).read_text())
    fresh = connect(tmp_path / "fresh.sqlite")
    migrate(fresh)
    restore.apply(fresh, [payload])
    assert [tuple(r) for r in fresh.execute(PROJECTION)] == [tuple(r) for r in db.execute(PROJECTION)]
    again = restore.plan(fresh, [payload])
    assert again.additions == 0 and again.differences == []


def test_restore_only_missing_keeps_newer_edits(db, data, tmp_path):
    created = checkouts.create(db, kind="full", data_dir=tmp_path)
    payload = json.loads((tmp_path / created.json_file).read_text())
    repo.update(db, "service", data[2], {"fee_cents": 9900})                  # newer edit
    pid = db.execute("SELECT payment_id FROM service WHERE id = ?", (data[0],)).fetchone()[0]
    payments.delete(db, pid)                                                  # lost payment
    plan = restore.plan(db, [payload])
    assert plan.add_payments and len(plan.links) == 2
    assert [d.ident for d in plan.differences] == ["3"]
    assert "Betrag: 99,00 € → 20,00 €" in plan.differences[0].text
    restore.apply(db, [payload])
    status = dict(db.execute("SELECT number, status FROM v_service").fetchall())
    assert status[1] == "paid" and status[2] == "paid"                        # payment restored and re-linked
    assert db.execute("SELECT fee_cents FROM service WHERE id = ?", (data[2],)).fetchone()[0] == 9900  # kept


def test_restore_overwrite_takes_checkout_state(db, data, tmp_path):
    created = checkouts.create(db, kind="full", data_dir=tmp_path)
    payload = json.loads((tmp_path / created.json_file).read_text())
    repo.update(db, "service", data[2], {"fee_cents": 9900, "note": "x"})
    repo.soft_delete(db, "service", data[0])
    restore.apply(db, [payload], overwrite=True)
    assert tuple(db.execute("SELECT fee_cents, note FROM service WHERE id = ?", (data[2],)).fetchone()) == (2000, "Hochzeit")
    assert db.execute("SELECT deleted_at FROM service WHERE id = ?", (data[0],)).fetchone()[0] is None


def test_restore_from_several_checkouts_newest_wins(db, data, tmp_path):
    first = checkouts.create(db, kind="delta", data_dir=tmp_path)
    repo.update(db, "service", data[0], {"note": "später"})
    second = checkouts.create(db, kind="delta", data_dir=tmp_path)
    payloads = [json.loads((tmp_path / c.json_file).read_text()) for c in (second, first)]  # order irrelevant
    fresh = connect(tmp_path / "fresh2.sqlite")
    migrate(fresh)
    plan = restore.apply(fresh, payloads)
    assert plan.checkouts == [1, 2]
    assert fresh.execute("SELECT note FROM service WHERE number = 1").fetchone()[0] == "später"
