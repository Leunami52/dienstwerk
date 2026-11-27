"""CSV export in exactly the import format (see CSV_IMPORT_GUIDE.md), so a round trip always works."""

from __future__ import annotations

import csv
import io
import sqlite3

from ..util import fmt_amount_csv, fmt_date

SERVICE_HEADER = [
    "nr", "date", "time", "venue", "fee", "payer", "settlement", "requested", "request_group",
    "paid_on", "payment_method", "payment_ref", "payment_group", "note",
]
VENUE_HEADER = ["venue", "full_name", "municipality", "payer", "payer_name", "parent_payer", "fee", "time", "settlement", "note"]
_SETTLEMENT_OUT = {"form": "formular", "cash": "bar"}
_METHOD_OUT = {"transfer": "bank", "cash": "bar", "unknown": ""}


def _writer(buf: io.StringIO) -> csv.writer:
    return csv.writer(buf, delimiter=";", lineterminator="\n")


def services_csv(conn: sqlite3.Connection) -> str:
    buf = io.StringIO()
    w = _writer(buf)
    w.writerow(SERVICE_HEADER)
    for r in conn.execute("SELECT * FROM v_service ORDER BY number"):
        requested = request_group = ""
        if r["fee_cents"] > 0 and r["request_status"] == "submitted":
            requested = fmt_date(r["requested_on"]) or "x"
            request_group = f"R{r['request_number']}"
        paid_on = method = ref = payment_group = ""
        if r["fee_cents"] > 0 and r["payment_id"]:
            paid_on = fmt_date(r["paid_on"]) or "x"
            method = _METHOD_OUT.get(r["payment_method"] or "unknown", "")
            ref = r["payment_reference"] or ""
            payment_group = "Z-" + r["payment_id"][-12:]
        w.writerow([
            r["number"], fmt_date(r["date"]), r["start_time"] or "", r["venue_name"],
            fmt_amount_csv(r["fee_cents"]), r["payer_short"], _SETTLEMENT_OUT[r["settlement"]], requested, request_group,
            paid_on, method, ref, payment_group, r["note"] or "",
        ])
    return buf.getvalue()


def venues_csv(conn: sqlite3.Connection) -> str:
    buf = io.StringIO()
    w = _writer(buf)
    w.writerow(VENUE_HEADER)
    rows = conn.execute(
        "SELECT v.*, p.short_name AS payer_short, p.name AS payer_name, pp.short_name AS parent_short "
        "FROM venue v JOIN payer p ON p.id = v.default_payer_id LEFT JOIN payer pp ON pp.id = p.parent_id "
        "WHERE v.deleted_at IS NULL ORDER BY v.name"
    )
    for r in rows:
        w.writerow([
            r["name"], r["full_name"] or "", r["municipality"] or "", r["payer_short"], r["payer_name"] or "",
            r["parent_short"] or "",
            fmt_amount_csv(r["default_fee_cents"]) if r["default_fee_cents"] is not None else "",
            r["default_time"] or "", _SETTLEMENT_OUT[r["default_settlement"]], r["note"] or "",
        ])
    return buf.getvalue()
