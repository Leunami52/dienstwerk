"""Check-outs with the Python version (tests/interop_checkouts.rs compares with the Rust version).

  snapshots <db>                                  – snapshot (canonical JSON) and hash per service, delta/full plans
  payload <db> <kind> <number> <created_at>       – the payload as JSON file text, canonical text and QR texts
  encode <payload file>                           – QR texts of a payload
  decode <texts file>                             – payloads (canonical) and problems from QR texts, one per line
  create <db> <data dir> <kind>                   – create a check-out (with PDF), commit
  restore <db> <overwrite 0|1> <payload file>…    – plan and apply a restore, commit; prints the plan
"""

import json
import sys
from pathlib import Path

from dienstwerk.db.connection import connect
from dienstwerk.domain import checkouts, restore
from dienstwerk.io.checkout_codec import decode_qr_texts, encode_qr_texts

command, args = sys.argv[1], sys.argv[2:]
if command == "snapshots":
    conn = connect(args[0])
    snaps = checkouts.service_snapshots(conn)
    out = {
        "snapshots": {sid: [checkouts.canonical(s), checkouts.snapshot_hash(s)] for sid, s in snaps.items()},
        "delta": [[i.snapshot["nr"], i.change] for i in checkouts.plan(conn, "delta")],
        "full": [[i.snapshot["nr"], i.change] for i in checkouts.plan(conn, "full")],
    }
elif command == "payload":
    conn = connect(args[0])
    payload = checkouts.build_payload(int(args[2]), args[1], args[3], [], checkouts.plan(conn, args[1]))
    out = {"json": json.dumps(payload, ensure_ascii=False, indent=1) + "\n", "canonical": checkouts.canonical(payload),
           "qr": encode_qr_texts(payload)}
elif command == "encode":
    out = {"qr": encode_qr_texts(json.loads(Path(args[0]).read_text(encoding="utf-8")))}
elif command == "decode":
    decoded = decode_qr_texts(Path(args[0]).read_text(encoding="utf-8").splitlines())
    out = {"payloads": [checkouts.canonical(p) for p in decoded.payloads], "problems": decoded.problems}
elif command == "create":
    conn = connect(args[0])
    created = checkouts.create(conn, kind=args[2], data_dir=Path(args[1]))
    conn.commit()
    out = {"number": created.number, "count": created.count, "json_file": created.json_file}
elif command == "restore":
    conn = connect(args[0])
    payloads = [json.loads(Path(p).read_text(encoding="utf-8")) for p in args[2:]]
    plan = restore.apply(conn, payloads, overwrite=args[1] == "1")
    conn.commit()
    out = {"checkouts": plan.checkouts, "summary": plan.summary(), "links": plan.links,
           "differences": [d.text for d in plan.differences], "add_payers": plan.add_payers,
           "add_venues": plan.add_venues, "add_requests": plan.add_requests, "add_payments": plan.add_payments,
           "add_services": plan.add_services}
else:
    raise SystemExit(f"unknown command {command}")
print(json.dumps(out, ensure_ascii=False))
