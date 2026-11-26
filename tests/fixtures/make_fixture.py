"""Create the frozen sample data of the CURRENT schema version: schema_vN.sqlite, export_vN.json, expected_vN.json.

Run ONCE when a schema version is released (`uv run python tests/fixtures/make_fixture.py`).
Released fixture files must never be changed or regenerated – they prove that every later program
version can still read data written by this one (tests/test_compat.py).
"""

import json
import sys
from pathlib import Path

from dienstwerk import APP_ID
from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import SCHEMA_VERSION, migrate
from dienstwerk.db.schema import set_meta
from dienstwerk.domain import catalog, checkouts, payments, repo, requests, services, settings
from dienstwerk.io import json_export

here = Path(__file__).parent
db_path = here / f"schema_v{SCHEMA_VERSION}.sqlite"
if db_path.exists():
    sys.exit(f"{db_path.name} exists – released fixtures must never be regenerated.")

conn = connect(db_path)
migrate(conn)
set_meta(conn, "app_id", APP_ID)
set_meta(conn, "dataset_id", "fixture")
set_meta(conn, "generation", "")
parish = catalog.create_payer(conn, "Pfarre Großtal", "Pfarre Großtal")
p1 = catalog.create_payer(conn, "Eidenberg", "Pfarrteilgemeinde Eidenberg", parent_id=parish)
p2 = catalog.create_payer(conn, "Musterort", "Pfarrteilgemeinde Musterort", default_fee_cents=2500)
v1 = catalog.create_venue(conn, "Eidenberg", p1, full_name="Pfarrkirche Eidenberg", default_time="09:30")
v2 = catalog.create_venue(conn, "Musterort", p2)
v3 = catalog.create_venue(conn, "Friedhofskapelle", p1, default_settlement="cash", default_fee_cents=5000)
ids = [services.create_service(conn, date=d, venue_id=v, start_time=t, note=n) for d, v, t, n in [
    ("2025-01-06", v1, "09:30", "Hl. Drei Könige"), ("2025-01-12", v1, "09:30", None), ("2025-01-19", v2, "10:00", None),
    ("2025-02-02", v1, None, "Lichtmess; mit Chor"), ("2025-02-09", v3, "14:00", "Begräbnis"), ("2025-03-02", v2, "10:00", None),
    ("2025-03-09", v1, "09:30", None), ("2025-04-19", v1, "21:00", "Osternacht"), ("2025-04-20", v1, "10:00", "Ostersonntag")]]
services.create_service(conn, date="2025-05-01", venue_id=v1, fee_cents=0, note="Probe")
repo.soft_delete(conn, "service", services.create_service(conn, date="2025-05-04", venue_id=v2, note="doppelt erfasst"))
requests.mark_manual(conn, ids[:3], "2025-02-01")
draft = repo.insert(conn, "pay_request", {"number": 3, "payer_id": p1, "period": "2025-02", "status": "draft",
                                          "origin": "generated", "file_name": "requests/2025/x.xlsx",
                                          "form_json": json.dumps({"activity": "Organist:in", "sign_date": "2025-03-01",
                                                                   "payment_method": "transfer"})})
repo.insert(conn, "request_item", {"request_id": draft, "service_id": ids[3], "amount_cents": 2000})
void = repo.insert(conn, "pay_request", {"number": 4, "payer_id": p2, "period": "2025-03", "status": "void", "origin": "manual"})
repo.insert(conn, "request_item", {"request_id": void, "service_id": ids[5], "amount_cents": 2500})
# from schema 5 on: a quarterly and a two-day request (the two-day form gets running number 1)
quarterly = [services.create_service(conn, date=d, venue_id=v2, note="Quartal") for d in ("2025-07-06", "2025-08-03")]
requests.mark_manual(conn, quarterly, "2025-10-02", mode="quarter")
twoday = [services.create_service(conn, date="2025-11-01", venue_id=v1, start_time=t, note="Allerheiligen")
          for t in ("08:30", "10:00")]
for sid in twoday:
    repo.update(conn, "service", sid, {"fee_cents": 1500})
requests.mark_manual(conn, twoday, "2025-11-03", mode="twoday")
payments.record(conn, ids[:2], received_on="2025-03-01", amount_cents=None, reference="Ref 1")
payments.record(conn, [ids[2]], received_on=None, amount_cents=1500, method="unknown")
payments.record(conn, [ids[4]], received_on="2025-02-09", amount_cents=None, method="cash")
settings.set(conn, "form.activity", "Organist:in")
items = checkouts.plan(conn, "full")
co = repo.insert(conn, "checkout", {"number": 1, "kind": "full", "file_name": "checkouts/2025/checkout-0001-full.pdf",
                                    "file_sha256": "0" * 64})
for it in items:
    repo.insert(conn, "checkout_item", {"checkout_id": co, "service_id": it.service_id, "change": it.change,
                                        "snapshot_json": checkouts.canonical(it.snapshot), "snapshot_hash": it.hash})
repo.insert(conn, "merge_log", {"id": "m1", "happened_at": "2025-06-01T00:00:00.000Z", "device": "desktop",
                                "details_json": json.dumps({"summary": ["Beispiel"]})})
conn.execute("INSERT INTO generation_log (id, parent_id, merged_ids, device, written_at) VALUES ('g1', NULL, NULL, 'laptop', '2025-06-01T00:00:00.000Z')")
expected = {
    "status": dict(conn.execute("SELECT status, COUNT(*) FROM v_service GROUP BY status").fetchall()),
    "services": [list(r) for r in conn.execute(
        "SELECT number, date, start_time, venue_name, payer_short, fee_cents, status, requested_on, paid_on, note "
        "FROM v_service ORDER BY number")],
    "counts": {t: conn.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
               for t in ("payer", "venue", "service", "payment", "pay_request", "request_item", "checkout", "checkout_item")},
}
(here / f"export_v{SCHEMA_VERSION}.json").write_text(json_export.dumps(conn), encoding="utf-8")
(here / f"expected_v{SCHEMA_VERSION}.json").write_text(json.dumps(expected, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
conn.close()
print(f"created fixtures for schema version {SCHEMA_VERSION}")
