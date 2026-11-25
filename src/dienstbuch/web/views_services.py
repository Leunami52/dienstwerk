"""Services: list with quick entry, edit, delete/restore, trash, live checks and the daily-limit dialog."""

from __future__ import annotations

import sqlite3
from dataclasses import dataclass

from flask import Blueprint, abort, flash, g, jsonify, redirect, render_template, request, url_for

from ..domain import repo, rules, services, settings, stats
from ..domain.rules import DayService, day_label
from ..util import fmt_cents, fmt_date, parse_amount_cents, parse_date_input, parse_time_input, today_iso
from .helpers import amount_input, safe_next, valid_iso_date

bp = Blueprint("services", __name__)

STATUS_FILTERS = {
    "unbezahlt": ("open", "draft", "requested"),
    "offen": ("open",),
    "entwurf": ("draft",),
    "angefordert": ("requested",),
    "bezahlt": ("paid",),
    "erledigt": ("settled",),
}
SORTS = {
    "neu": "number DESC",
    "alt": "number ASC",
    "datum": "date DESC, start_time DESC, number DESC",
    "datum_auf": "date ASC, start_time ASC, number ASC",
}
MONTHS = ["Jänner", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober",
          "November", "Dezember"]


@dataclass
class ParsedService:
    date: str
    start_time: str | None
    venue_id: str
    venue_name: str
    payer_id: str
    fee_cents: int
    note: str | None
    settlement: str = "form"   # 'form' (Freiwilligenpauschale) or 'cash' (paid in cash, no form, no limits)
    number: int | None = None  # only when the number is explicitly changed


# ---------------------------------------------------------------- parsing & checks

def _parse_form(conn: sqlite3.Connection, form, *, service_id: str | None = None) -> tuple[ParsedService | None, dict]:
    errors: dict[str, str] = {}
    date = start_time = fee = number = None
    if not form.get("date", "").strip():
        errors["date"] = "Datum fehlt."
    else:
        try:
            date = parse_date_input(form["date"])
        except ValueError as e:
            errors["date"] = str(e)
    if form.get("start_time", "").strip():
        try:
            start_time = parse_time_input(form["start_time"])
        except ValueError as e:
            errors["start_time"] = str(e)
    venue = conn.execute(
        "SELECT * FROM venue WHERE id = ? AND deleted_at IS NULL", (form.get("venue_id", ""),)
    ).fetchone()
    if venue is None:
        errors["venue_id"] = "Bitte einen Ort wählen."
    payer_id = form.get("payer_id") or (venue["default_payer_id"] if venue else None)
    if payer_id and conn.execute("SELECT 1 FROM payer WHERE id = ? AND deleted_at IS NULL", (payer_id,)).fetchone() is None:
        errors["payer_id"] = "Unbekannter Zahler."
    if form.get("fee", "").strip():
        try:
            fee = parse_amount_cents(form["fee"])
        except ValueError as e:
            errors["fee"] = str(e)
    if form.get("change_number"):
        try:
            number = int(form.get("number", ""))
            if number <= 0:
                raise ValueError
        except ValueError:
            errors["number"] = "Bitte eine ganze Zahl größer 0 eingeben."
            number = None
        if number is not None and services.number_taken(conn, number, service_id):
            errors["number"] = (f"Nr. {number} ist bereits vergeben "
                                "(auch Nummern gelöschter Dienste werden nicht wiederverwendet).")
    settlement = form.get("settlement") or (venue["default_settlement"] if venue else "form")
    if settlement not in ("form", "cash"):
        errors["settlement"] = "Bitte „über Formular“ oder „bar, ohne Formular“ wählen."
    if errors:
        return None, errors
    if fee is None:
        fee = services.default_fee(conn, venue["id"], payer_id)
    return ParsedService(date, start_time, venue["id"], venue["name"], payer_id, fee,
                         form.get("note", "").strip() or None, settlement, number), {}


def _pending(p: ParsedService, status: str = "open", number: int | None = None) -> DayService:
    return DayService("pending", number, p.start_time, p.venue_name, p.note, p.fee_cents, status, p.settlement, p.payer_id)


def _service_status(conn: sqlite3.Connection, service_id: str | None) -> str:
    if service_id is None:
        return "open"
    row = conn.execute("SELECT status FROM v_service WHERE id = ?", (service_id,)).fetchone()
    return row[0] if row else "open"


def _warnings(conn: sqlite3.Connection, p: ParsedService, service_id: str | None) -> list[str]:
    out = []
    dups = services.find_duplicates(conn, p.date, p.venue_id, p.start_time, service_id)
    if dups:
        at = f" um {p.start_time}" if p.start_time else ""
        out.append(f"Am {fmt_date(p.date)}{at} gibt es in {p.venue_name} bereits Nr. "
                   f"{', '.join(str(r[0]) for r in dups)} – doppelt erfasst?")
    if p.date > today_iso():
        out.append("Das Datum liegt in der Zukunft.")
    advice = rules.day_limit_advice(conn, p.date, pending=_pending(p, _service_status(conn, service_id)),
                                    exclude_id=service_id)
    if advice:
        out.append("Tageslimit – " + rules.advice_text(advice))
    if p.settlement != "form":
        return out  # cash without the form: no daily or yearly limit
    year = p.date[:4]
    limit = int(settings.get(conn, "limit_year_cents"))
    total = rules.year_used_for(conn, year, p.payer_id, service_id) + p.fee_cents
    who = ""
    if rules.limit_per_payer(conn):
        row = conn.execute("SELECT short_name FROM payer WHERE id = ?", (p.payer_id,)).fetchone()
        who = f" ({row[0]})" if row else ""
    if total > limit:
        out.append(f"{year}{who}: zusammen {fmt_cents(total)} – über der Jahresgrenze von {fmt_cents(limit)}.")
    elif total >= limit * 0.9:
        out.append(f"{year}{who}: Jahresgrenze zu {round(100 * total / limit)} % ausgeschöpft "
                   f"({fmt_cents(total)} von {fmt_cents(limit)}).")
    return out


# ---------------------------------------------------------------- saving (with the daily-limit decision)

def _save(conn: sqlite3.Connection, p: ParsedService, *, service_id: str | None, action: str | None,
          status: str) -> tuple[str, int, list[tuple[str, str]]]:
    notes: list[tuple[str, str]] = []
    advice = rules.day_limit_advice(conn, p.date, pending=_pending(p, status), exclude_id=service_id)
    if advice and action == "reduce":
        new_fee = advice.reduced_fee("pending")
        notes.append(("warning",
                      f"Tageslimit: Für {day_label(p.date)} gibt es insgesamt nur {fmt_cents(advice.limit)} – "
                      f"{fmt_cents(advice.shortfall)} weniger. Der Betrag dieses Dienstes wurde auf "
                      f"{fmt_cents(new_fee)} gesetzt."))
        p.fee_cents = new_fee
    elif advice and action == "cash":
        p.settlement = "cash"
        notes.append(("info", "Dieser Dienst wird bar ohne Formular abgerechnet – er zählt nicht zum Tages- und Jahreslimit."))
    elif advice and action and action.startswith("shift:"):
        key = action.removeprefix("shift:")
        option = next((o for o in advice.options if o.key == key), None)
        if option is not None and key == "pending":
            p.date = advice.previous_date
            notes.append(("info", f"Dienst auf {day_label(p.date)} verschoben."))
        elif option is not None:
            repo.update(conn, "service", key, {"date": advice.previous_date})
            notes.append(("info", f"„{option.label}“ (Nr. {option.number}) auf {day_label(advice.previous_date)} verschoben."))

    values = {"date": p.date, "start_time": p.start_time, "venue_id": p.venue_id, "payer_id": p.payer_id,
              "fee_cents": p.fee_cents, "note": p.note, "settlement": p.settlement}
    if service_id is None:
        service_id = services.create_service(conn, date=p.date, venue_id=p.venue_id, start_time=p.start_time,
                                             fee_cents=p.fee_cents, payer_id=p.payer_id, note=p.note,
                                             settlement=p.settlement)
    else:
        if p.number is not None:
            values["number"] = p.number
        repo.update(conn, "service", service_id, values)
    number = conn.execute("SELECT number FROM service WHERE id = ?", (service_id,)).fetchone()[0]
    return service_id, number, notes


def _render_limit(advice: rules.DayLimitAdvice, form, action_url: str, *, editing: bool):
    hidden = [(k, v) for k, v in form.items(multi=True) if k not in ("csrf_token", "limit_action")]
    return render_template("day_limit.html", advice=advice, hidden=hidden, action_url=action_url,
                           editing=editing, day_label=day_label)


def _after_save(conn: sqlite3.Connection, p: ParsedService, service_id: str, number: int, notes) -> None:
    flash(f"Dienst Nr. {number} gespeichert ({day_label(p.date)}).", "success")
    for category, text in notes:
        flash(text, category)
    for text in _warnings(conn, p, service_id):
        flash(text, "warning")


# ---------------------------------------------------------------- list & quick entry

def _entry_context(conn: sqlite3.Connection, form=None, errors=None) -> dict:
    args = request.args
    venues = services.venue_entry_data(conn)
    by_id = {v["id"]: v for v in venues}
    venue_id = (form or {}).get("venue_id") or args.get("venue") or services.last_used_venue_id(conn) or ""
    if venue_id not in by_id:
        venue_id = venues[0]["id"] if venues else ""
    v = by_id.get(venue_id)
    if form is not None:
        values = {k: form.get(k, "") for k in ("date", "start_time", "venue_id", "payer_id", "fee", "note", "settlement")}
    else:
        values = {
            "date": args.get("date") if valid_iso_date(args.get("date")) else today_iso(),
            "start_time": v["time"] if v else "",
            "venue_id": venue_id,
            "payer_id": v["payer_id"] if v else "",
            "fee": amount_input(v["fee_cents"]) if v else "",
            "note": "",
            "settlement": v["settlement"] if v else "form",
        }
    payers = conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL AND active = 1 ORDER BY short_name").fetchall()
    return {
        "venues": venues,
        "venue_json": {v["id"]: {"fee": amount_input(v["fee_cents"]), "time": v["time"], "payer_id": v["payer_id"],
                                 "settlement": v["settlement"]} for v in venues},
        "payers": payers,
        "form_values": values,
        "errors": errors or {},
        "next_number": repo.next_number(conn, "service"),
        "batch": bool(args.get("batch")) or form is not None,
    }


def _render_index(conn: sqlite3.Connection, form=None, errors=None):
    args = request.args
    f = {k: args.get(k, "").strip() for k in ("jahr", "monat", "ort", "zahler", "status", "suche", "datum", "sort", "abrechnung")}
    query, params = "SELECT * FROM v_service WHERE 1 = 1", []
    if f["jahr"].isdigit():
        query += " AND substr(date, 1, 4) = ?"
        params.append(f["jahr"])
    if f["monat"].isdigit() and 1 <= int(f["monat"]) <= 12:
        query += " AND substr(date, 6, 2) = ?"
        params.append(f"{int(f['monat']):02d}")
    if f["ort"]:
        query += " AND venue_id = ?"
        params.append(f["ort"])
    if f["zahler"]:
        query += " AND payer_id = ?"
        params.append(f["zahler"])
    if f["status"] in STATUS_FILTERS:
        statuses = STATUS_FILTERS[f["status"]]
        query += f" AND status IN ({', '.join('?' * len(statuses))})"
        params.extend(statuses)
    if f["abrechnung"] in ("form", "cash"):
        query += " AND settlement = ?"
        params.append(f["abrechnung"])
    if valid_iso_date(f["datum"]):
        query += " AND date = ?"
        params.append(f["datum"])
    query += f" ORDER BY {SORTS.get(f['sort'], SORTS['neu'])}"
    rows = conn.execute(query, params).fetchall()
    if f["suche"]:
        needle = f["suche"].casefold()
        rows = [r for r in rows if needle in f"{r['note'] or ''} {r['venue_name']}".casefold()]

    def total(statuses: tuple[str, ...]) -> int:
        return sum(r["fee_cents"] for r in rows if r["status"] in statuses)

    totals = {
        "count": len(rows), "sum": total(("open", "draft", "requested", "paid", "settled")),
        "open": total(("open", "draft")), "requested": total(("requested",)), "paid": total(("paid",)),
    }
    return render_template(
        "services.html", rows=rows, f=f, totals=totals, months=MONTHS, years=stats.years(conn),
        filter_active=any(v for k, v in f.items() if k != "sort"),
        venues_all=conn.execute("SELECT id, name FROM venue WHERE deleted_at IS NULL ORDER BY name").fetchall(),
        payers_all=conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchall(),
        entry=_entry_context(conn, form, errors), highlight=args.get("highlight"),
        has_venues=conn.execute("SELECT 1 FROM venue WHERE deleted_at IS NULL").fetchone() is not None,
    )


@bp.get("/")
def index():
    with g.store.read() as conn:
        return _render_index(conn)


@bp.post("/dienst/neu")
def create():
    form, store = request.form, g.store
    action = form.get("limit_action") or None
    with store.read() as conn:
        p, errors = _parse_form(conn, form)
        if errors or action == "back":
            return _render_index(conn, form=form, errors=errors), (400 if errors else 200)
        if not action and (advice := rules.day_limit_advice(conn, p.date, pending=_pending(p))):
            return _render_limit(advice, form, url_for("services.create"), editing=False)
    with store.transaction() as conn:
        service_id, number, notes = _save(conn, p, service_id=None, action=action, status="open")
    with store.read() as conn:
        _after_save(conn, p, service_id, number, notes)
    if form.get("then") == "next":
        return redirect(url_for("services.index", date=p.date, venue=p.venue_id, batch=1, _anchor="erfassen"))
    return redirect(url_for("services.index", highlight=service_id, _anchor=f"nr-{number}"))


@bp.post("/dienst/pruefen")
def check():
    """Live warnings while typing (duplicate, future date, daily and yearly limit)."""
    service_id = request.form.get("service_id") or None
    with g.store.read() as conn:
        p, errors = _parse_form(conn, request.form, service_id=service_id)
        return jsonify(warnings=[] if errors else _warnings(conn, p, service_id))


# ---------------------------------------------------------------- edit

def _load(conn: sqlite3.Connection, service_id: str) -> sqlite3.Row:
    row = conn.execute(
        "SELECT s.*, v.name AS venue_name FROM service s JOIN venue v ON v.id = s.venue_id WHERE s.id = ?", (service_id,)
    ).fetchone()
    if row is None:
        abort(404)
    return row


def _render_edit(conn: sqlite3.Connection, service_id: str, form=None, errors=None, status_code: int = 200):
    row = _load(conn, service_id)
    view = conn.execute("SELECT * FROM v_service WHERE id = ?", (service_id,)).fetchone()
    requests = conn.execute(
        "SELECT r.*, i.amount_cents, p.short_name AS payer_short FROM request_item i "
        "JOIN pay_request r ON r.id = i.request_id JOIN payer p ON p.id = r.payer_id "
        "WHERE i.service_id = ? AND r.deleted_at IS NULL ORDER BY r.created_at", (service_id,)
    ).fetchall()
    payment = None
    if row["payment_id"]:
        payment = conn.execute("SELECT * FROM payment WHERE id = ? AND deleted_at IS NULL", (row["payment_id"],)).fetchone()
    values = {k: form.get(k, "") for k in ("date", "start_time", "venue_id", "payer_id", "fee", "note", "number", "settlement")} if form else {
        "date": row["date"], "start_time": row["start_time"] or "", "venue_id": row["venue_id"],
        "payer_id": row["payer_id"], "fee": amount_input(row["fee_cents"]), "note": row["note"] or "",
        "number": row["number"], "settlement": row["settlement"],
    }
    return render_template(
        "service_edit.html", row=row, view=view, requests=requests, payment=payment, values=values,
        errors=errors or {}, change_number=bool(form and form.get("change_number")),
        venues=services.venue_entry_data(conn, include_id=row["venue_id"]),
        payers=conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL AND (active = 1 OR id = ?) "
                            "ORDER BY short_name", (row["payer_id"],)).fetchall(),
        day_label=day_label,
    ), status_code


@bp.get("/dienst/<service_id>")
def edit(service_id: str):
    with g.store.read() as conn:
        return _render_edit(conn, service_id)


@bp.post("/dienst/<service_id>")
def update(service_id: str):
    form, store = request.form, g.store
    action = form.get("limit_action") or None
    with store.read() as conn:
        row = _load(conn, service_id)
        if row["deleted_at"]:
            flash("Gelöschte Dienste zuerst wiederherstellen.", "warning")
            return redirect(url_for("services.trash"))
        status = _service_status(conn, service_id)
        p, errors = _parse_form(conn, form, service_id=service_id)
        if errors or action == "back":
            return _render_edit(conn, service_id, form, errors, 400 if errors else 200)
        pending = _pending(p, status, p.number or row["number"])
        if not action and (advice := rules.day_limit_advice(conn, p.date, pending=pending, exclude_id=service_id)):
            return _render_limit(advice, form, url_for("services.update", service_id=service_id), editing=True)
    with store.transaction() as conn:
        _, number, notes = _save(conn, p, service_id=service_id, action=action, status=status)
    if status in ("draft", "requested", "paid"):
        what = {"draft": "in einem Formularentwurf", "requested": "bereits angefordert", "paid": "bereits bezahlt"}[status]
        if p.fee_cents != row["fee_cents"] or p.date != row["date"] or p.settlement != row["settlement"]:
            flash(f"Nr. {number} ist {what} – Formular bzw. Zahlung ändern sich dadurch nicht.", "warning")
    with store.read() as conn:
        _after_save(conn, p, service_id, number, notes)
    return redirect(url_for("services.index", highlight=service_id, _anchor=f"nr-{number}"))


# ---------------------------------------------------------------- delete, restore, trash

@bp.post("/dienst/<service_id>/loeschen")
def delete(service_id: str):
    with g.store.transaction() as conn:
        row = _load(conn, service_id)
        if not row["deleted_at"]:
            repo.soft_delete(conn, "service", service_id)
    flash((f"Dienst Nr. {row['number']} gelöscht.", url_for("services.restore", service_id=service_id)), "undo")
    return redirect(url_for("services.index"))


@bp.post("/dienst/<service_id>/wiederherstellen")
def restore(service_id: str):
    store = g.store
    with store.read() as conn:
        row = _load(conn, service_id)
        venue_ok = conn.execute("SELECT 1 FROM venue WHERE id = ? AND deleted_at IS NULL", (row["venue_id"],)).fetchone()
    if not venue_ok:
        flash(f"Der Ort „{row['venue_name']}“ wurde gelöscht – bitte zuerst einen Ort mit diesem Namen wieder anlegen.", "error")
        return redirect(url_for("services.trash"))
    with store.transaction() as conn:
        repo.update(conn, "service", service_id, {"deleted_at": None})
    flash(f"Dienst Nr. {row['number']} wiederhergestellt.", "success")
    return redirect(url_for("services.index", highlight=service_id, _anchor=f"nr-{row['number']}"))


@bp.get("/papierkorb")
def trash():
    with g.store.read() as conn:
        rows = conn.execute(
            "SELECT s.*, v.name AS venue_name FROM service s JOIN venue v ON v.id = s.venue_id "
            "WHERE s.deleted_at IS NOT NULL ORDER BY s.deleted_at DESC"
        ).fetchall()
    return render_template("trash.html", rows=rows)


# ---------------------------------------------------------------- quick actions

@bp.post("/dienst/<service_id>/bezahlt")
def quick_paid(service_id: str):
    """Mark one service as paid today (a single-service payment)."""
    from ..domain import payments
    from ..profile import load_profile

    try:
        with g.store.transaction() as conn:
            row = _load(conn, service_id)
            method = "cash" if row["settlement"] == "cash" else (load_profile().payment_method or "transfer")
            payment_id = payments.record(conn, [service_id], received_on=today_iso(), amount_cents=None, method=method)
    except payments.PaymentError as e:
        flash(str(e), "error")
        return redirect(safe_next(request.form.get("next"), url_for("services.index")))
    flash((f"Nr. {row['number']} als bezahlt markiert (heute, {fmt_cents(row['fee_cents'])}).",
           url_for("payments.delete", payment_id=payment_id)), "undo")
    return redirect(safe_next(request.form.get("next"), url_for("services.index")))


@bp.post("/tageslimit")
def resolve_day_limit():
    """Resolve an existing daily-limit violation: move a service to the previous day, or reduce its fee."""
    date, action = request.form.get("date", ""), request.form.get("action", "")
    target = safe_next(request.form.get("next"), url_for("overview.index"))
    with g.store.transaction() as conn:
        advice = (rules.day_limit_advice(conn, date, payer_id=request.form.get("payer_id") or None)
                  if valid_iso_date(date) else None)
        if advice is None:
            flash("Für diesen Tag ist nichts mehr zu tun.", "info")
            return redirect(target)
        kind, _, key = action.partition(":")
        service = next((s for s in advice.services if s.key == key), None)
        if kind == "shift" and service in advice.options:
            repo.update(conn, "service", key, {"date": advice.previous_date})
            flash(f"„{service.label}“ (Nr. {service.number}) auf {day_label(advice.previous_date)} verschoben.", "success")
        elif kind == "cash" and service is not None and service.status == "open":
            repo.update(conn, "service", key, {"settlement": "cash"})
            flash(f"Nr. {service.number} wird bar ohne Formular abgerechnet – zählt nicht mehr zum Limit.", "success")
        elif kind == "reduce" and service is not None:
            new_fee = advice.reduced_fee(key)
            repo.update(conn, "service", key, {"fee_cents": new_fee})
            flash(f"Betrag von Nr. {service.number} auf {fmt_cents(new_fee)} gesetzt – für {day_label(date)} gibt es "
                  f"insgesamt nur {fmt_cents(advice.limit)} ({fmt_cents(advice.shortfall)} weniger).", "warning")
        else:
            flash("Diese Aktion ist nicht (mehr) möglich.", "error")
    return redirect(target)
