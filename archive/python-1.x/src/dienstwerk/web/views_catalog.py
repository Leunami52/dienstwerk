"""Venues (churches) and payers (paying entities)."""

from __future__ import annotations

import sqlite3

from flask import Blueprint, abort, flash, g, redirect, render_template, request, url_for

from ..domain import catalog, repo
from ..util import parse_amount_cents, parse_time_input
from .helpers import amount_input

bp = Blueprint("catalog", __name__)

NEW_PAYER = "__neu__"
_FORBIDDEN_IN_FILENAMES = set('/\\:*?"<>|')


def _venue_rows(conn: sqlite3.Connection) -> list[sqlite3.Row]:
    return conn.execute(
        "SELECT v.*, p.short_name AS payer_short, "
        "(SELECT COUNT(*) FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL) AS uses "
        "FROM venue v JOIN payer p ON p.id = v.default_payer_id WHERE v.deleted_at IS NULL "
        "ORDER BY v.active DESC, v.name"
    ).fetchall()


def _payer_rows(conn: sqlite3.Connection) -> list[sqlite3.Row]:
    return conn.execute(
        "SELECT p.*, pp.short_name AS parent_short, "
        "(SELECT COUNT(*) FROM venue v WHERE v.default_payer_id = p.id AND v.deleted_at IS NULL) AS venue_count, "
        "(SELECT COUNT(*) FROM service s WHERE s.payer_id = p.id AND s.deleted_at IS NULL) AS uses "
        "FROM payer p LEFT JOIN payer pp ON pp.id = p.parent_id WHERE p.deleted_at IS NULL "
        "ORDER BY p.active DESC, p.short_name"
    ).fetchall()


def _optional_amount(form, key: str, errors: dict) -> int | None:
    text = form.get(key, "").strip()
    if not text:
        return None
    try:
        return parse_amount_cents(text)
    except ValueError as e:
        errors[key] = str(e)
        return None


def _check_short_name(conn: sqlite3.Connection, short: str, payer_id: str | None, key: str, errors: dict) -> None:
    if not short:
        errors[key] = "Kurzname fehlt."
    elif _FORBIDDEN_IN_FILENAMES & set(short):
        errors[key] = "Der Kurzname erscheint in Dateinamen und darf keines dieser Zeichen enthalten: / \\ : * ? \" < > |"
    elif conn.execute("SELECT 1 FROM payer WHERE short_name = ? AND deleted_at IS NULL AND id IS NOT ?",
                      (short, payer_id)).fetchone():
        errors[key] = f"Es gibt bereits einen Zahler „{short}“."


# ---------------------------------------------------------------- venues

def _parse_venue(conn: sqlite3.Connection, form, venue_id: str | None) -> tuple[dict, dict, dict | None]:
    errors: dict[str, str] = {}
    name = form.get("name", "").strip()
    if not name:
        errors["name"] = "Name fehlt."
    elif conn.execute("SELECT 1 FROM venue WHERE name = ? AND deleted_at IS NULL AND id IS NOT ?", (name, venue_id)).fetchone():
        errors["name"] = f"Es gibt bereits einen Ort „{name}“."
    time = None
    if form.get("default_time", "").strip():
        try:
            time = parse_time_input(form["default_time"])
        except ValueError as e:
            errors["default_time"] = str(e)
    new_payer = None
    payer_id = form.get("default_payer_id", "")
    if payer_id == NEW_PAYER:
        short = form.get("new_payer_short", "").strip() or name
        _check_short_name(conn, short, None, "new_payer_short", errors)
        new_payer = {"short_name": short, "name": form.get("new_payer_name", "").strip() or short}
    elif not conn.execute("SELECT 1 FROM payer WHERE id = ? AND deleted_at IS NULL", (payer_id,)).fetchone():
        errors["default_payer_id"] = "Bitte einen Zahler wählen."
    values = {
        "name": name,
        "full_name": form.get("full_name", "").strip() or None,
        "municipality": form.get("municipality", "").strip() or None,
        "default_payer_id": payer_id,
        "default_fee_cents": _optional_amount(form, "default_fee", errors),
        "default_time": time,
        "note": form.get("note", "").strip() or None,
        "active": 1 if (venue_id is None or form.get("active")) else 0,
        "default_settlement": form.get("default_settlement") if form.get("default_settlement") in ("form", "cash") else "form",
    }
    return values, errors, new_payer


@bp.get("/orte")
def index():
    with g.store.read() as conn:
        return _render_index(conn)


def _render_index(conn: sqlite3.Connection, venue_form=None, venue_errors=None, payer_form=None, payer_errors=None,
                  status_code: int = 200):
    return render_template(
        "catalog.html", venues=_venue_rows(conn), payers=_payer_rows(conn),
        venue_form=venue_form or {}, venue_errors=venue_errors or {},
        payer_form=payer_form or {}, payer_errors=payer_errors or {}, new_payer=NEW_PAYER,
    ), status_code


@bp.post("/orte/neu")
def create_venue():
    store = g.store
    with store.read() as conn:
        values, errors, new_payer = _parse_venue(conn, request.form, None)
        if errors:
            return _render_index(conn, venue_form=request.form, venue_errors=errors, status_code=400)
    with store.transaction() as conn:
        if new_payer:
            values["default_payer_id"] = catalog.create_payer(conn, new_payer["short_name"], new_payer["name"])
        repo.insert(conn, "venue", values)
    flash(f"Ort „{values['name']}“ angelegt.", "success")
    return redirect(url_for("catalog.index"))


def _load_venue(conn: sqlite3.Connection, venue_id: str) -> sqlite3.Row:
    row = conn.execute("SELECT * FROM venue WHERE id = ? AND deleted_at IS NULL", (venue_id,)).fetchone()
    if row is None:
        abort(404)
    return row


def _render_venue(conn: sqlite3.Connection, venue_id: str, form=None, errors=None, status_code: int = 200):
    row = _load_venue(conn, venue_id)
    values = form or {k: (row[k] if row[k] is not None else "") for k in row.keys()}
    if not form:
        values["default_fee"] = amount_input(row["default_fee_cents"])
    open_count = conn.execute("SELECT COUNT(*) FROM v_service WHERE venue_id = ? AND status = 'open'", (venue_id,)).fetchone()[0]
    uses = conn.execute("SELECT COUNT(*) FROM service WHERE venue_id = ? AND deleted_at IS NULL", (venue_id,)).fetchone()[0]
    return render_template("venue_edit.html", row=row, values=values, errors=errors or {}, payers=_payer_rows(conn),
                           new_payer=NEW_PAYER, open_count=open_count, uses=uses), status_code


@bp.get("/orte/<venue_id>")
def edit_venue(venue_id: str):
    with g.store.read() as conn:
        return _render_venue(conn, venue_id)


@bp.post("/orte/<venue_id>")
def update_venue(venue_id: str):
    store = g.store
    with store.read() as conn:
        old = _load_venue(conn, venue_id)
        values, errors, new_payer = _parse_venue(conn, request.form, venue_id)
        if errors:
            return _render_venue(conn, venue_id, request.form, errors, 400)
    moved = 0
    with store.transaction() as conn:
        if new_payer:
            values["default_payer_id"] = catalog.create_payer(conn, new_payer["short_name"], new_payer["name"])
        repo.update(conn, "venue", venue_id, values)
        if values["default_payer_id"] != old["default_payer_id"] and request.form.get("apply_to_open"):
            ids = [r[0] for r in conn.execute(
                "SELECT id FROM v_service WHERE venue_id = ? AND status = 'open'", (venue_id,))]
            for sid in ids:
                repo.update(conn, "service", sid, {"payer_id": values["default_payer_id"]})
            moved = len(ids)
    flash(f"Ort „{values['name']}“ gespeichert.", "success")
    if values["default_payer_id"] != old["default_payer_id"]:
        if moved:
            flash(f"{moved} offene Dienste wurden dem neuen Zahler zugeordnet; angeforderte und bezahlte behalten ihren Zahler.", "info")
        else:
            flash("Neue Dienste gehen ab jetzt an den neuen Zahler; bereits erfasste Dienste behalten ihren Zahler.", "info")
    return redirect(url_for("catalog.index"))


@bp.post("/orte/<venue_id>/loeschen")
def delete_venue(venue_id: str):
    store = g.store
    with store.read() as conn:
        row = _load_venue(conn, venue_id)
        uses = conn.execute("SELECT COUNT(*) FROM service WHERE venue_id = ? AND deleted_at IS NULL", (venue_id,)).fetchone()[0]
    if uses:
        flash(f"„{row['name']}“ hat {uses} Dienste und kann nicht gelöscht werden – stattdessen deaktivieren.", "error")
        return redirect(url_for("catalog.edit_venue", venue_id=venue_id))
    with store.transaction() as conn:
        repo.soft_delete(conn, "venue", venue_id)
    flash(f"Ort „{row['name']}“ gelöscht.", "success")
    return redirect(url_for("catalog.index"))


# ---------------------------------------------------------------- payers

def _parse_payer(conn: sqlite3.Connection, form, payer_id: str | None) -> tuple[dict, dict]:
    errors: dict[str, str] = {}
    short = form.get("short_name", "").strip()
    _check_short_name(conn, short, payer_id, "short_name", errors)
    parent_id = form.get("parent_id") or None
    if parent_id:
        if parent_id == payer_id:
            errors["parent_id"] = "Ein Zahler kann nicht seine eigene Pfarre sein."
        else:
            seen, current = set(), parent_id
            while current and current not in seen:
                if current == payer_id:
                    errors["parent_id"] = "Diese Zuordnung ergäbe einen Kreis."
                    break
                seen.add(current)
                row = conn.execute("SELECT parent_id FROM payer WHERE id = ?", (current,)).fetchone()
                current = row[0] if row else None
    values = {
        "short_name": short,
        "name": form.get("name", "").strip() or short,
        "parent_id": parent_id,
        "default_fee_cents": _optional_amount(form, "default_fee", errors),
        "note": form.get("note", "").strip() or None,
        "active": 1 if (payer_id is None or form.get("active")) else 0,
    }
    return values, errors


@bp.post("/zahler/neu")
def create_payer():
    store = g.store
    with store.read() as conn:
        values, errors = _parse_payer(conn, request.form, None)
        if errors:
            return _render_index(conn, payer_form=request.form, payer_errors=errors, status_code=400)
    with store.transaction() as conn:
        repo.insert(conn, "payer", values)
    flash(f"Zahler „{values['short_name']}“ angelegt.", "success")
    return redirect(url_for("catalog.index"))


def _load_payer(conn: sqlite3.Connection, payer_id: str) -> sqlite3.Row:
    row = conn.execute("SELECT * FROM payer WHERE id = ? AND deleted_at IS NULL", (payer_id,)).fetchone()
    if row is None:
        abort(404)
    return row


def _render_payer(conn: sqlite3.Connection, payer_id: str, form=None, errors=None, status_code: int = 200):
    row = _load_payer(conn, payer_id)
    values = form or {k: (row[k] if row[k] is not None else "") for k in row.keys()}
    if not form:
        values["default_fee"] = amount_input(row["default_fee_cents"])
    others = [p for p in _payer_rows(conn) if p["id"] != payer_id]
    return render_template("payer_edit.html", row=row, values=values, errors=errors or {}, others=others), status_code


@bp.get("/zahler/<payer_id>")
def edit_payer(payer_id: str):
    with g.store.read() as conn:
        return _render_payer(conn, payer_id)


@bp.post("/zahler/<payer_id>")
def update_payer(payer_id: str):
    store = g.store
    with store.read() as conn:
        _load_payer(conn, payer_id)
        values, errors = _parse_payer(conn, request.form, payer_id)
        if errors:
            return _render_payer(conn, payer_id, request.form, errors, 400)
    with store.transaction() as conn:
        repo.update(conn, "payer", payer_id, values)
    flash(f"Zahler „{values['short_name']}“ gespeichert.", "success")
    return redirect(url_for("catalog.index"))


@bp.post("/zahler/<payer_id>/loeschen")
def delete_payer(payer_id: str):
    store = g.store
    with store.read() as conn:
        row = _load_payer(conn, payer_id)
        refs = conn.execute(
            "SELECT (SELECT COUNT(*) FROM venue WHERE default_payer_id = :id AND deleted_at IS NULL)"
            " + (SELECT COUNT(*) FROM service WHERE payer_id = :id AND deleted_at IS NULL)"
            " + (SELECT COUNT(*) FROM payment WHERE payer_id = :id AND deleted_at IS NULL)"
            " + (SELECT COUNT(*) FROM pay_request WHERE payer_id = :id AND deleted_at IS NULL)"
            " + (SELECT COUNT(*) FROM payer WHERE parent_id = :id AND deleted_at IS NULL)",
            {"id": payer_id},
        ).fetchone()[0]
    if refs:
        flash(f"„{row['short_name']}“ wird noch verwendet und kann nicht gelöscht werden – stattdessen deaktivieren.", "error")
        return redirect(url_for("catalog.edit_payer", payer_id=payer_id))
    with store.transaction() as conn:
        repo.soft_delete(conn, "payer", payer_id)
    flash(f"Zahler „{row['short_name']}“ gelöscht.", "success")
    return redirect(url_for("catalog.index"))
