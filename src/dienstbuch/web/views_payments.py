"""Payments: record a (bulk) payment, edit, unlink services, delete."""

from __future__ import annotations

from flask import Blueprint, abort, flash, g, redirect, render_template, request, url_for

from ..domain import payments
from ..domain.payments import METHOD_LABELS, PaymentError
from ..profile import load_profile
from ..util import fmt_cents, fmt_date, parse_amount_cents, parse_date_input, today_iso
from .helpers import amount_input, request_period

bp = Blueprint("payments", __name__)


def _request_label(conn, request_id: str) -> str:
    row = conn.execute("SELECT period, form_type, part, parts FROM pay_request WHERE id = ?", (request_id,)).fetchone()
    return request_period(row) if row else ""


@bp.get("/zahlungen")
def index():
    with g.store.read() as conn:
        rows = conn.execute(
            "SELECT pm.*, p.short_name AS payer_short, "
            " (SELECT COUNT(*) FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL) AS count, "
            " (SELECT COALESCE(SUM(s.fee_cents), 0) FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL) AS expected "
            "FROM payment pm LEFT JOIN payer p ON p.id = pm.payer_id WHERE pm.deleted_at IS NULL "
            "ORDER BY pm.received_on IS NULL, pm.received_on DESC, pm.created_at DESC"
        ).fetchall()
        unpaid = conn.execute("SELECT COUNT(*), COALESCE(SUM(fee_cents), 0) FROM v_service WHERE status = 'requested'").fetchone()
    return render_template("payments.html", rows=rows, methods=METHOD_LABELS, unpaid=unpaid)


def _candidates(conn, include_open: bool, payer_id: str | None):
    """Unpaid services: submitted requests, open cash services (no form) – and, on request, everything unpaid."""
    if include_open:
        query, params = "SELECT * FROM v_service WHERE status IN ('requested', 'draft', 'open')", []
    else:
        query, params = ("SELECT * FROM v_service WHERE (status = 'requested' "
                         "OR (settlement = 'cash' AND status = 'open'))"), []
    if payer_id:
        query += " AND payer_id = ?"
        params.append(payer_id)
    rows = conn.execute(query + " ORDER BY request_number IS NULL, request_number, settlement DESC, date, start_time",
                        params).fetchall()
    groups: dict[str, dict] = {}
    for r in rows:
        key = r["request_id"] or ("cash" if r["settlement"] == "cash" else "none")
        if key not in groups:
            if r["request_id"]:
                label = (f"Anforderung Nr. {r['request_number']} – {r['payer_short']}, {_request_label(conn, r['request_id'])}"
                         + (" (Entwurf)" if r["request_status"] == "draft" else ""))
            else:
                label = "Bar, ohne Formular" if key == "cash" else "Über Formular, noch nicht angefordert"
            groups[key] = {"label": label, "rows": []}
        groups[key]["rows"].append(r)
    return groups


@bp.get("/zahlungen/neu")
def new():
    args = request.args
    request_id = args.get("anforderung") or None
    include_open = bool(args.get("alle"))
    with g.store.read() as conn:
        groups = _candidates(conn, include_open, args.get("zahler") or None)
        payers = conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchall()
    checked = set(args.getlist("d"))
    if request_id and request_id in groups:
        checked |= {r["id"] for r in groups[request_id]["rows"]}
    values = {"received_on": today_iso(), "amount": "", "method": load_profile().payment_method or "transfer",
              "reference": "", "note": ""}
    return render_template("payment_new.html", groups=groups, checked=checked, payers=payers, args=args,
                           include_open=include_open, values=values, methods=METHOD_LABELS, errors={})


@bp.post("/zahlungen/neu")
def create():
    form = request.form
    ids = form.getlist("service_id")
    errors: dict[str, str] = {}
    received_on = amount = None
    try:
        received_on = parse_date_input(form.get("received_on", "")) if form.get("received_on", "").strip() else None
    except ValueError as e:
        errors["received_on"] = str(e)
    if form.get("amount", "").strip():
        try:
            amount = parse_amount_cents(form["amount"])
        except ValueError as e:
            errors["amount"] = str(e)
    method = form.get("method", "transfer")
    if not ids:
        errors["services"] = "Bitte die bezahlten Dienste ankreuzen."
    if not errors:
        try:
            with g.store.transaction() as conn:
                payment_id = payments.record(conn, ids, received_on=received_on, amount_cents=amount, method=method,
                                             reference=form.get("reference", "").strip(), note=form.get("note", "").strip())
                row = payments.load(conn, payment_id)
                expected = payments.expected_cents(conn, payment_id)
        except PaymentError as e:
            errors["services"] = str(e)
    if errors:
        with g.store.read() as conn:
            groups = _candidates(conn, True, None)
            payers = conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchall()
        return render_template("payment_new.html", groups=groups, checked=set(ids), payers=payers, args={},
                               include_open=True, values=form, methods=METHOD_LABELS, errors=errors), 400
    flash(f"Zahlung über {fmt_cents(row['amount_cents'])} für {len(ids)} Dienst(e) erfasst.", "success")
    if row["amount_cents"] != expected:
        diff = row["amount_cents"] - expected
        flash(f"Achtung: erhalten {fmt_cents(row['amount_cents'])}, die Dienste ergeben {fmt_cents(expected)} "
              f"({'+' if diff > 0 else ''}{fmt_cents(diff)}). Fehlt etwas, oder stimmt ein Betrag nicht?", "warning")
    return redirect(url_for("payments.index"))


def _load(conn, payment_id: str):
    try:
        return payments.load(conn, payment_id)
    except PaymentError:
        abort(404)


def _render_edit(conn, payment_id: str, form=None, errors=None, status_code: int = 200):
    row = _load(conn, payment_id)
    services = conn.execute(
        "SELECT * FROM v_service WHERE payment_id = ? ORDER BY date, start_time", (payment_id,)).fetchall()
    values = form or {"received_on": row["received_on"] or "", "amount": amount_input(row["amount_cents"]),
                      "method": row["method"], "reference": row["reference"] or "", "note": row["note"] or ""}
    args = request.args
    others = bool(args.get("andere"))
    payer_filter = args.get("zahler", row["payer_id"] or "") if "zahler" in args or row["payer_id"] else ""
    year_filter = args.get("jahr", "")
    return render_template(
        "payment_edit.html", row=row, services=services, values=values, errors=errors or {},
        methods=METHOD_LABELS, expected=sum(s["fee_cents"] for s in services),
        add_groups=_add_candidates(conn, payment_id, others=others, payer_id=payer_filter or None, year=year_filter or None),
        others=others, payer_filter=payer_filter, year_filter=year_filter,
        payers=conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchall(),
        years=[r[0] for r in conn.execute("SELECT DISTINCT substr(date, 1, 4) FROM v_service ORDER BY 1 DESC")],
    ), status_code


def _add_candidates(conn, payment_id: str, *, others: bool, payer_id: str | None, year: str | None) -> dict:
    """Services that can be added: unpaid ones, and – with `others` – those of other payments (to be moved)."""
    statuses = ("open", "draft", "requested", "paid") if others else ("open", "draft", "requested")
    query = (
        "SELECT v.*, pm.received_on AS cur_received, pm.amount_cents AS cur_amount FROM v_service v "
        "LEFT JOIN payment pm ON pm.id = v.payment_id AND pm.deleted_at IS NULL "
        f"WHERE v.fee_cents > 0 AND v.status IN ({', '.join('?' * len(statuses))}) AND v.payment_id IS NOT ?"
    )
    params: list = [*statuses, payment_id]
    if payer_id:
        query += " AND v.payer_id = ?"
        params.append(payer_id)
    if year:
        query += " AND substr(v.date, 1, 4) = ?"
        params.append(year)
    rows = conn.execute(query + " ORDER BY v.status = 'paid', v.request_number IS NULL, v.request_number, v.date", params)
    groups: dict[str, dict] = {}
    for r in rows:
        if r["status"] == "paid":
            key = "pay:" + r["payment_id"]
            label = (f"Aus der Zahlung vom {fmt_date(r['cur_received']) or '(Datum unbekannt)'} "
                     f"über {fmt_cents(r['cur_amount'])} – wird hierher verschoben")
        elif r["request_id"]:
            key = "req:" + r["request_id"]
            label = f"Anforderung Nr. {r['request_number']} – {r['payer_short']}, {_request_label(conn, r['request_id'])}"
        elif r["settlement"] == "cash":
            key, label = "cash", "Bar, ohne Formular"
        else:
            key, label = "none", "Über Formular, noch nicht angefordert"
        groups.setdefault(key, {"label": label, "moving": r["status"] == "paid", "rows": []})["rows"].append(r)
    return groups


@bp.post("/zahlungen/<payment_id>/hinzufuegen")
def add(payment_id: str):
    ids = request.form.getlist("service_id")
    back = url_for("payments.edit", payment_id=payment_id)
    try:
        with g.store.transaction() as conn:
            _load(conn, payment_id)
            result = payments.add_services(conn, payment_id, ids, allow_move=bool(request.form.get("allow_move")))
            row = payments.load(conn, payment_id)
            expected = payments.expected_cents(conn, payment_id)
            sources = {pid: payments.load(conn, pid) for pid in result.moved_from}
    except PaymentError as e:
        flash(str(e), "error")
        return redirect(back)
    numbers = ", ".join(str(n) for n in result.added)
    flash(f"{len(result.added)} Dienst(e) hinzugefügt: Nr. {numbers}." if result.added else "Keine Änderung.", "success")
    for pid, moved in result.moved_from.items():
        src = sources[pid]
        flash(f"Aus der Zahlung vom {fmt_date(src['received_on']) or '?'} übernommen: Nr. {', '.join(map(str, moved))}.", "info")
    for pid in result.emptied:
        flash((f"Die Zahlung vom {fmt_date(sources[pid]['received_on']) or '?'} über {fmt_cents(sources[pid]['amount_cents'])} "
               "hat jetzt keine Dienste mehr – ansehen und ggf. löschen.", url_for("payments.edit", payment_id=pid)), "link")
    if row["amount_cents"] != expected:
        flash(f"Erhalten {fmt_cents(row['amount_cents'])}, die Dienste ergeben jetzt {fmt_cents(expected)} – "
              "falls der Betrag angepasst werden soll: „Betrag auf Summe setzen“.", "warning")
    return redirect(back)


@bp.post("/zahlungen/<payment_id>/betrag-angleichen")
def match_amount(payment_id: str):
    with g.store.transaction() as conn:
        _load(conn, payment_id)
        amount = payments.match_amount(conn, payment_id)
    flash(f"Betrag auf {fmt_cents(amount)} gesetzt (= Summe der Dienste).", "success")
    return redirect(url_for("payments.edit", payment_id=payment_id))


@bp.get("/zahlungen/<payment_id>")
def edit(payment_id: str):
    with g.store.read() as conn:
        return _render_edit(conn, payment_id)


@bp.post("/zahlungen/<payment_id>")
def update(payment_id: str):
    form = request.form
    errors: dict[str, str] = {}
    values: dict = {"reference": form.get("reference", "").strip() or None, "note": form.get("note", "").strip() or None}
    try:
        values["received_on"] = parse_date_input(form["received_on"]) if form.get("received_on", "").strip() else None
    except ValueError as e:
        errors["received_on"] = str(e)
    try:
        values["amount_cents"] = parse_amount_cents(form.get("amount", ""))
    except ValueError as e:
        errors["amount"] = str(e)
    if form.get("method") not in METHOD_LABELS:
        errors["method"] = "Bitte eine Zahlungsart wählen."
    values["method"] = form.get("method")
    if errors:
        with g.store.read() as conn:
            return _render_edit(conn, payment_id, form, errors, 400)
    with g.store.transaction() as conn:
        _load(conn, payment_id)
        payments.update(conn, payment_id, values)
        expected = payments.expected_cents(conn, payment_id)
    flash("Zahlung gespeichert.", "success")
    if values["amount_cents"] != expected:
        flash(f"Betrag {fmt_cents(values['amount_cents'])} weicht von der Summe der Dienste ({fmt_cents(expected)}) ab.", "warning")
    return redirect(url_for("payments.edit", payment_id=payment_id))


@bp.post("/zahlungen/<payment_id>/entfernen/<service_id>")
def unlink(payment_id: str, service_id: str):
    try:
        with g.store.transaction() as conn:
            _load(conn, payment_id)
            payments.unlink(conn, payment_id, service_id)
    except PaymentError as e:
        flash(str(e), "error")
    else:
        flash("Dienst aus der Zahlung entfernt – er gilt wieder als unbezahlt.", "info")
    return redirect(url_for("payments.edit", payment_id=payment_id))


@bp.post("/zahlungen/<payment_id>/loeschen")
def delete(payment_id: str):
    with g.store.transaction() as conn:
        _load(conn, payment_id)
        count = payments.delete(conn, payment_id)
    flash(f"Zahlung gelöscht – {count} Dienst(e) gelten wieder als unbezahlt.", "info")
    return redirect(request.form.get("next") or url_for("payments.index"))
