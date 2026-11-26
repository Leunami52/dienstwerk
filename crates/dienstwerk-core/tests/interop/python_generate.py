"""Generate request files with the Python version (tests/interop_python.rs does the same with Rust and compares).
Usage: python python_generate.py <database copy> <data folder> <today YYYY-MM-DD> <mode>

Every open service the plan allows goes on a form (groups with day-limit problems are left out); then every
request without a file (paper requests) is regenerated with fixed options. Prints the groups and all requests."""

import datetime as dt
import json
import sys
from pathlib import Path

from dienstwerk.db.connection import connect
from dienstwerk.domain import requests
from dienstwerk.domain.requests import FormOptions
from dienstwerk.profile import Profile

PROFILE = Profile(surname="Muster", given_name="Maria", svnr="1237010180", birth_date="01.01.1980",
                  address="Hauptstraße 1, 4000 Musterort", iban="AT61 1904 3002 3457 3201", bic="BKAUATWW")

conn = connect(sys.argv[1])
data_dir, today, mode = Path(sys.argv[2]), dt.date.fromisoformat(sys.argv[3]), sys.argv[4]
rows = conn.execute("SELECT * FROM v_service WHERE settlement = 'form' AND fee_cents > 0 AND status = 'open' "
                    "ORDER BY number").fetchall()
plan = requests.plan(conn, rows, mode=mode, emergency=False, today=today)
ids = [r["id"] for r in rows if not plan[r["id"]].blocked]
groups = requests.build_groups(conn, ids, mode=mode, today=today) if ids else []
requests.create_requests(conn, [g for g in groups if not g.problems], profile=PROFILE,
                         options=FormOptions("Organist:in", today.isoformat(), "transfer"), data_dir=data_dir)
for (rid,) in conn.execute("SELECT id FROM pay_request WHERE file_name IS NULL AND deleted_at IS NULL "
                           "ORDER BY number").fetchall():
    requests.regenerate(conn, rid, profile=PROFILE, data_dir=data_dir,
                        options=FormOptions("Kantor:in", today.isoformat(), "cash"))
conn.commit()
reqs = conn.execute("SELECT * FROM pay_request ORDER BY number").fetchall()
print(json.dumps({
    "groups": [[g.payer_short, g.period, g.form_type, g.part, g.parts, g.seq,
                [s["number"] for s in g.services], len(g.problems)] for g in groups],
    "requests": [[r["number"], r["payer_id"], r["period"], r["status"], r["origin"], r["file_name"], r["template_id"],
                  r["form_json"], r["form_type"], r["part"], r["parts"], r["seq"],
                  [list(i) for i in conn.execute("SELECT service_id, amount_cents FROM request_item "
                                                 "WHERE request_id = ? ORDER BY service_id", (r["id"],))]]
                 for r in reqs],
}, ensure_ascii=False))
