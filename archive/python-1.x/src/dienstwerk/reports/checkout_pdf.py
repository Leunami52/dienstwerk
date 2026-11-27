"""Render a check-out payload as a printable PDF with the data embedded and printed as QR codes."""

from __future__ import annotations

import hashlib
import json

from jinja2 import Environment, PackageLoader, select_autoescape

from ..domain.checkouts import CHANGE_FROM_CODE, CHANGE_LABELS, KIND_LABELS, canonical
from ..domain.payments import METHOD_LABELS
from ..domain.rules import SETTLEMENT_LABELS, WEEKDAYS
from ..domain.requests import period_label
from ..domain.restore import request_fields
from ..domain.services import STATUS_LABELS
from ..io.checkout_codec import encode_qr_texts
from ..util import fmt_cents, fmt_date, parse_utc

REQUEST_STATUS = {"draft": "Entwurf", "submitted": "eingereicht", "void": "verworfen"}
QR_PER_PAGE = 6

_env = Environment(loader=PackageLoader("dienstwerk.reports"), autoescape=select_autoescape(["html"]))
_env.filters.update(cents=fmt_cents, date_de=fmt_date)


def _weekday(iso: str | None) -> str:
    import datetime as dt

    return WEEKDAYS[dt.date.fromisoformat(iso).weekday()][:2] if iso else ""


_env.filters["weekday"] = _weekday


def view_model(payload: dict) -> dict:
    number, kind, created_at, sources = payload["co"]
    payments = {z[0]: {"key": z[0], "received_on": z[1], "amount": z[2], "method": METHOD_LABELS.get(z[3], z[3]),
                       "payer": z[4], "reference": z[5], "note": z[6], "services": []} for z in payload["Z"]}
    requests = {}
    for row in payload["R"]:
        nr, payer, period, status, submitted_on, origin, form_type, part, parts, seq = request_fields(row)
        requests[nr] = {"nr": nr, "payer": payer, "period": period, "status": REQUEST_STATUS.get(status, status),
                        "raw_status": status, "submitted_on": submitted_on, "origin": origin, "services": [], "total": 0,
                        "label": period_label(form_type, period, part, parts, seq),
                        "form": {"quarter": "Quartal", "twoday": "2 Tage"}.get(form_type, "Monat")}
    services, years = [], {}
    for s in payload["S"]:
        nr, date, time, venue, payer, fee, settlement, note, zkey, reqs, change_code, deleted = s
        statuses = [requests[r[0]]["raw_status"] for r in reqs if r[0] in requests]
        if fee == 0:
            status = "settled"
        elif zkey:
            status = "paid"
        elif "submitted" in statuses:
            status = "requested"
        elif "draft" in statuses:
            status = "draft"
        else:
            status = "open"
        live_requests = [requests[r[0]] for r in reqs if r[0] in requests and requests[r[0]]["raw_status"] != "void"]
        services.append({
            "nr": nr, "date": date, "time": time, "venue": venue, "payer": payer, "fee": fee,
            "settlement": "bar" if settlement == "cash" else "Formular", "note": note, "deleted": bool(deleted),
            "status": "gelöscht" if deleted else STATUS_LABELS[status],
            "change": CHANGE_LABELS[CHANGE_FROM_CODE[change_code]],
            "request": live_requests[-1] if live_requests else None,
            "payment": payments.get(zkey),
        })
        for r in reqs:
            if r[0] in requests:
                requests[r[0]]["services"].append(nr)
                requests[r[0]]["total"] += r[1]
        if zkey in payments:
            payments[zkey]["services"].append(nr)
        if not deleted:
            y = years.setdefault((date[:4], payer), {"year": date[:4], "payer": payer, "count": 0, "total": 0,
                                                    "cash": 0, "paid": 0})
            y["count"] += 1
            y["total"] += fee
            y["cash"] += fee if settlement == "cash" else 0
            y["paid"] += fee if status in ("paid",) else 0
    return {
        "number": number, "kind": kind, "kind_label": KIND_LABELS[kind], "sources": sources,
        "created": parse_utc(created_at).astimezone().strftime("%d.%m.%Y %H:%M"),
        "services": services, "requests": list(requests.values()), "payments": list(payments.values()),
        "venues": [{"name": v[0], "full_name": v[1], "municipality": v[2], "payer": v[3],
                    "settlement": SETTLEMENT_LABELS[v[4]]} for v in payload["V"]],
        "payers": [{"short": p[0], "name": p[1], "parent": p[2]} for p in payload["P"]],
        "totals": sorted(years.values(), key=lambda t: (t["year"], t["payer"])),
        "show_changes": kind == "delta",
        "counts": {k: sum(1 for s in payload["S"] if CHANGE_FROM_CODE[s[10]] == k) for k in CHANGE_LABELS},
    }


def render_html(payload: dict, *, device: str = "") -> str:
    import segno

    texts = encode_qr_texts(payload)
    codes = [{"svg": segno.make(t, error="m", mode="alphanumeric", micro=False).svg_data_uri(scale=4, border=4),
              "part": i, "total": len(texts)} for i, t in enumerate(texts, 1)]
    pages = [codes[i:i + QR_PER_PAGE] for i in range(0, len(codes), QR_PER_PAGE)]
    checksum = hashlib.sha256(canonical(payload).encode("utf-8")).hexdigest()[:16]
    return _env.get_template("checkout.html").render(v=view_model(payload), qr_pages=pages, checksum=checksum,
                                                     device=device)


def render_pdf(payload: dict, *, device: str = "") -> bytes:
    import weasyprint

    number = payload["co"][0]
    attachment = weasyprint.Attachment(
        string=json.dumps(payload, ensure_ascii=False, indent=1), name=f"dienstwerk-checkout-{number:04d}.json",
        description=f"Dienstwerk Check-out Nr. {number} – Daten zur Wiederherstellung",
    )
    return weasyprint.HTML(string=render_html(payload, device=device)).write_pdf(attachments=[attachment])
