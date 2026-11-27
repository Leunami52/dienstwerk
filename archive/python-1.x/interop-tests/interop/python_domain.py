"""Business-logic results of the Python version for one database, as JSON (tests/interop_python.rs compares
them with the Rust version's). Usage: python python_domain.py <database copy> <today YYYY-MM-DD>"""

import datetime as dt
import json
import sys

from dienstwerk.db.connection import connect
from dienstwerk.domain import form_rules, quarters, requests, rules
from dienstwerk.io import csv_export, json_export

conn = connect(sys.argv[1])
today = dt.date.fromisoformat(sys.argv[2])
qs = quarters.quarter_status(conn, today)
rows = conn.execute("SELECT * FROM v_service WHERE settlement = 'form' AND fee_cents > 0 ORDER BY number").fetchall()
plan = requests.plan(conn, rows, mode="auto", emergency=False, today=today)
export = json_export.dumps(conn).splitlines()
print(json.dumps({
    "services_csv": csv_export.services_csv(conn),
    "venues_csv": csv_export.venues_csv(conn),
    "json_export": [line for line in export if not line.startswith(' "app_version"')],
    "quarter_status": [qs.year, qs.quarter, qs.days_left, qs.current_count, qs.current_total,
                       [[r.label, r.count, r.total, r.drafts, r.overdue] for r in qs.reminders]],
    "year_usage": [[u["year"], u["payer"], u["by_service_date"], u.get("by_payment_date", 0)] for u in rules.year_limit_usage(conn)],
    "day_over": [list(d) for d in rules.day_totals_over_limit(conn)],
    "overlaps": [o.text for o in form_rules.overlaps(conn)],
    "number_gaps": [list(g) for g in rules.number_gaps(conn)],
    "mismatches": [[m["id"], m["amount_cents"], m["expected_cents"]] for m in rules.payment_mismatches(conn)],
    "plan": {r["number"]: [plan[r["id"]].form_type, plan[r["id"]].period, plan[r["id"]].blocked, plan[r["id"]].warning]
             for r in rows},
}, ensure_ascii=False, sort_keys=True))
