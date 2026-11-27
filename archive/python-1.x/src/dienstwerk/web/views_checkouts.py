"""Check-outs: create (delta / full / reconstruction), list, download."""

from __future__ import annotations

import json
from pathlib import Path

from flask import Blueprint, abort, current_app, flash, g, redirect, render_template, request, send_file, url_for

from ..domain import checkouts
from ..domain.checkouts import CHANGE_LABELS, KIND_LABELS, CheckoutError

bp = Blueprint("checkouts", __name__)


@bp.get("/checkouts")
def index():
    with g.store.read() as conn:
        rows = conn.execute(
            "SELECT c.*, (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id) AS count, "
            " (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'new') AS new_count, "
            " (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'changed') AS changed_count, "
            " (SELECT COUNT(*) FROM checkout_item i WHERE i.checkout_id = c.id AND i.change = 'removed') AS removed_count "
            "FROM checkout c WHERE c.deleted_at IS NULL ORDER BY c.number DESC").fetchall()
        pending = checkouts.pending_changes(conn)
        total = conn.execute("SELECT COUNT(*) FROM v_service").fetchone()[0]
    data_dir: Path = current_app.config["DATA_DIR"]
    present = {r["id"]: (data_dir / r["file_name"]).exists() for r in rows}
    sources = {r["id"]: json.loads(r["source_checkout_ids"]) if r["source_checkout_ids"] else [] for r in rows}
    numbers = {r["id"]: r["number"] for r in rows}
    return render_template("checkouts.html", rows=rows, pending=pending, total=total, labels=KIND_LABELS,
                           present=present, sources=sources, numbers=numbers)


@bp.post("/checkouts/neu")
def create():
    kind = request.form.get("kind", "delta")
    if kind not in KIND_LABELS:
        abort(400)
    source_ids = request.form.getlist("source") if kind == "combined" else None
    try:
        with g.store.transaction() as conn:
            created = checkouts.create(conn, kind=kind, data_dir=current_app.config["DATA_DIR"], source_ids=source_ids,
                                       device=g.store.device.name)
    except CheckoutError as e:
        flash(str(e), "info" if kind == "delta" else "error")
        return redirect(url_for("checkouts.index"))
    flash((f"Check-out Nr. {created.number} ({KIND_LABELS[kind]}, {created.count} Dienste) erstellt",
           url_for("checkouts.download", checkout_id=created.checkout_id, fmt="pdf")), "download")
    return redirect(url_for("checkouts.index"))


def _load(conn, checkout_id: str):
    row = conn.execute("SELECT * FROM checkout WHERE id = ? AND deleted_at IS NULL", (checkout_id,)).fetchone()
    if row is None:
        abort(404)
    return row


@bp.get("/checkouts/<checkout_id>")
def detail(checkout_id: str):
    with g.store.read() as conn:
        row = _load(conn, checkout_id)
        items = [dict(json.loads(i["snapshot_json"]), change=CHANGE_LABELS[i["change"]], service_id=i["service_id"])
                 for i in conn.execute("SELECT * FROM checkout_item WHERE checkout_id = ?", (checkout_id,))]
    items.sort(key=lambda s: s["nr"])
    return render_template("checkout_detail.html", row=row, items=items, labels=KIND_LABELS,
                           present=(current_app.config["DATA_DIR"] / row["file_name"]).exists())


@bp.get("/checkouts/<checkout_id>/datei.<fmt>")
def download(checkout_id: str, fmt: str):
    if fmt not in ("pdf", "json"):
        abort(404)
    with g.store.read() as conn:
        row = _load(conn, checkout_id)
    data_dir = current_app.config["DATA_DIR"].resolve()
    path = (data_dir / row["file_name"]).resolve()
    if fmt == "json":
        path = path.with_suffix(".json")
    if data_dir not in path.parents or not path.exists():
        abort(404)
    return send_file(path, as_attachment=fmt == "json", download_name=path.name)
