"""Payment requests: select services → preview → generate forms (drafts) → submit / void."""

from __future__ import annotations

from pathlib import Path

from flask import Blueprint, abort, current_app, flash, g, redirect, render_template, request, send_file, url_for

from ..domain import requests as req
from ..domain import settings, stats
from ..domain.requests import FormOptions, RequestError
from ..domain import form_rules, quarters
from ..forms.xlsx_filler import FormError
from ..profile import load_profile, missing_fields
from ..util import parse_date_input, today_iso
from .helpers import valid_iso_date

bp = Blueprint("requests", __name__)

STATUS_LABELS = {"draft": "Entwurf", "submitted": "eingereicht", "void": "verworfen"}


def _options(form) -> tuple[FormOptions, dict]:
    errors = {}
    sign_date = form.get("sign_date", "").strip()
    try:
        sign_date = parse_date_input(sign_date) if sign_date else today_iso()
    except ValueError as e:
        errors["sign_date"] = str(e)
    method = form.get("payment_method", "transfer")
    if method not in ("transfer", "cash"):
        errors["payment_method"] = "Bitte Überweisung oder bar wählen."
    activity = form.get("activity", "").strip()[:200]
    return FormOptions(activity, sign_date, method), errors


def _selection_url(ids: list[str], form) -> str:
    return url_for("requests.new", d=ids, notfall=form.get("notfall") or None, zahler=form.get("zahler") or None,
                   jahr=form.get("jahr") or None, activity=form.get("activity"), sign_date=form.get("sign_date"),
                   payment_method=form.get("payment_method"), form_mode=_mode(form) if _mode(form) != "auto" else None,
                   quartal=form.get("quartal") or None)


def _mode(form) -> str:
    mode = form.get("form_mode", "auto")
    return mode if mode in req.FORM_MODES else "auto"


# ---------------------------------------------------------------- list & detail

@bp.get("/anforderungen")
def index():
    status = request.args.get("status", "")
    query = (
        "SELECT r.*, p.short_name AS payer_short, "
        " (SELECT COUNT(*) FROM request_item i WHERE i.request_id = r.id) AS count, "
        " (SELECT COALESCE(SUM(i.amount_cents), 0) FROM request_item i WHERE i.request_id = r.id) AS total, "
        " (SELECT COUNT(*) FROM request_item i JOIN service s ON s.id = i.service_id "
        "   JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL WHERE i.request_id = r.id) AS paid_count "
        "FROM pay_request r JOIN payer p ON p.id = r.payer_id WHERE r.deleted_at IS NULL"
    )
    params = []
    if status in STATUS_LABELS:
        query += " AND r.status = ?"
        params.append(status)
    with g.store.read() as conn:
        rows = conn.execute(query + " ORDER BY r.number DESC", params).fetchall()
        open_count = conn.execute("SELECT COUNT(*) FROM v_service WHERE status = 'open'").fetchone()[0]
    return render_template("requests.html", rows=rows, status=status, labels=STATUS_LABELS, open_count=open_count)


def _load(conn, request_id: str):
    try:
        return req.load(conn, request_id)
    except RequestError:
        abort(404)


@bp.get("/anforderungen/<request_id>")
def detail(request_id: str):
    with g.store.read() as conn:
        row = _load(conn, request_id)
        payer = conn.execute("SELECT * FROM payer WHERE id = ?", (row["payer_id"],)).fetchone()
        items = conn.execute(
            "SELECT s.id, s.number, s.date, s.start_time, s.note, s.deleted_at, v.name AS venue_name, i.amount_cents, "
            " pm.received_on AS paid_on, pm.id AS payment_id "
            "FROM request_item i JOIN service s ON s.id = i.service_id JOIN venue v ON v.id = s.venue_id "
            "LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL "
            "WHERE i.request_id = ? ORDER BY s.date, s.start_time", (request_id,)).fetchall()
        overlaps = [o for o in form_rules.overlaps(conn) if request_id in (o.a.request_id, o.b.request_id)]
    file_exists = bool(row["file_name"]) and (current_app.config["DATA_DIR"] / row["file_name"]).exists()
    options = FormOptions.from_json(row["form_json"]) if row["form_json"] else None
    return render_template("request_detail.html", row=row, payer=payer, items=items, labels=STATUS_LABELS,
                           file_exists=file_exists, options=options, today=today_iso(), overlaps=overlaps,
                           form_labels=form_rules.FORM_LABELS,
                           total=sum(i["amount_cents"] for i in items),
                           paid_count=sum(1 for i in items if i["paid_on"] or i["payment_id"]))


@bp.get("/anforderungen/<request_id>/datei")
def download(request_id: str):
    with g.store.read() as conn:
        row = _load(conn, request_id)
    data_dir: Path = current_app.config["DATA_DIR"].resolve()
    if not row["file_name"]:
        abort(404)
    path = (data_dir / row["file_name"]).resolve()
    if data_dir not in path.parents or not path.exists():
        abort(404)
    return send_file(path, as_attachment=True, download_name=path.name)


@bp.post("/anforderungen/<request_id>/eingereicht")
def submit(request_id: str):
    try:
        date = parse_date_input(request.form.get("date", "")) if request.form.get("date") else today_iso()
    except ValueError as e:
        flash(str(e), "error")
        return redirect(url_for("requests.detail", request_id=request_id))
    with g.store.transaction() as conn:
        row = _load(conn, request_id)
        req.submit(conn, request_id, date)
    flash(f"Anforderung Nr. {row['number']} als eingereicht markiert ({date[8:]}.{date[5:7]}.{date[:4]}).", "success")
    return redirect(url_for("requests.detail", request_id=request_id))


@bp.post("/anforderungen/<request_id>/zuruecknehmen")
def unsubmit(request_id: str):
    with g.store.transaction() as conn:
        row = _load(conn, request_id)
        req.unsubmit(conn, request_id)
    flash(f"Anforderung Nr. {row['number']} ist wieder ein Entwurf.", "info")
    return redirect(url_for("requests.detail", request_id=request_id))


@bp.post("/anforderungen/<request_id>/verwerfen")
def void(request_id: str):
    with g.store.transaction() as conn:
        row = _load(conn, request_id)
        req.void(conn, request_id)
    flash(f"Anforderung Nr. {row['number']} verworfen – ihre Dienste sind wieder offen. Die Datei bleibt erhalten.", "info")
    return redirect(url_for("requests.detail", request_id=request_id))


@bp.post("/anforderungen/<request_id>/neu-erzeugen")
def regenerate(request_id: str):
    profile = load_profile()
    with g.store.read() as conn:
        row = _load(conn, request_id)
        options = FormOptions.from_json(row["form_json"])
    if missing := missing_fields(profile, options.payment_method):
        flash(f"Persönliche Daten unvollständig: {', '.join(missing)}.", "error")
        return redirect(url_for("settings.profile"))
    try:
        with g.store.transaction() as conn:
            rel = req.regenerate(conn, request_id, profile=profile, data_dir=current_app.config["DATA_DIR"])
    except (FormError, RequestError) as e:
        flash(str(e), "error")
        return redirect(url_for("requests.detail", request_id=request_id))
    flash(f"Datei neu erzeugt: {Path(rel).name}", "success")
    return redirect(url_for("requests.detail", request_id=request_id))


# ---------------------------------------------------------------- new: select → preview → generate

@bp.get("/anforderungen/neu")
def new():
    args = request.args
    include = bool(args.get("notfall"))
    years_selected = args.get("jahr") or None
    mode = _mode(args)
    quarter = quarters.parse_quarter_key(args.get("quartal"))
    with g.store.read() as conn:
        rows = req.selectable(conn, include_requested=include, payer_id=args.get("zahler") or None, year=years_selected,
                              quarter=quarter)
        payers = conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchall()
        years = stats.years(conn)
        default_activity = settings.get(conn, "form.activity")
    profile = load_profile()
    preselected = set(args.getlist("d"))
    checkout_number = None
    if args.get("checkout"):
        with g.store.read() as conn:
            row = conn.execute("SELECT number FROM checkout WHERE id = ?", (args["checkout"],)).fetchone()
            preselected |= {r[0] for r in conn.execute("SELECT service_id FROM checkout_item WHERE checkout_id = ?",
                                                       (args["checkout"],))}
            checkout_number = row[0] if row else None
        preselected &= {r["id"] for r in rows}
        if not preselected:
            flash("Keiner der Dienste aus diesem Check-out kann noch angefordert werden.", "info")
    with g.store.read() as conn:
        choices = req.plan(conn, rows, mode=mode, emergency=include)
    groups: dict[tuple, dict] = {}
    blocked = []
    for r in rows:
        choice = choices[r["id"]]
        if choice.blocked:
            blocked.append((r, choice))
            continue
        key = (r["payer_short"], choice.period, choice.form_type)
        if key not in groups:
            groups[key] = {"payer": r["payer_short"], "label": req.period_label(choice.form_type, choice.period),
                           "form_label": choice.form_label, "form_type": choice.form_type, "rows": [], "warnings": []}
        groups[key]["rows"].append(r)
        if choice.warning and choice.warning not in groups[key]["warnings"]:
            groups[key]["warnings"].append(choice.warning)
    preselected -= {r["id"] for r, _ in blocked}
    values = {
        "activity": args.get("activity", default_activity),
        "sign_date": args.get("sign_date") or today_iso(),
        "payment_method": args.get("payment_method") or profile.payment_method or "transfer",
    }
    return render_template("requests_new.html", groups=[groups[k] for k in sorted(groups)], preselected=preselected,
                           blocked=blocked,
                           mode=mode, modes=req.FORM_MODES, quarter_key=args.get("quartal") if quarter else None,
                           quarter_label=quarters.quarter_label(*quarter) if quarter else None,
                           all_checked=not preselected and not args.get("checkout"), checkout_number=checkout_number,
                           include=include, payers=payers, years=years, args=args, values=values,
                           missing=missing_fields(profile, values["payment_method"]))


@bp.post("/anforderungen/vorschau")
def preview():
    form = request.form
    ids = form.getlist("service_id")
    include = bool(form.get("notfall"))
    options, errors = _options(form)
    profile = load_profile()
    try:
        with g.store.read() as conn:
            groups = req.build_groups(conn, ids, include_requested=include, mode=_mode(form))
            reserved: set[str] = set()
            names = []
            for grp in groups:
                name = req.file_name(conn, profile, grp, current_app.config["DATA_DIR"], reserved)
                reserved.add(name)
                names.append(Path(name).name)
    except RequestError as e:
        flash(str(e), "error")
        return redirect(_selection_url(ids, form))
    return render_template("requests_preview.html", groups=list(zip(groups, names)), ids=ids, form=form,
                           options=options, errors=errors, missing=missing_fields(profile, options.payment_method),
                           back_url=_selection_url(ids, form), has_problems=any(grp.problems for grp in groups))


@bp.post("/anforderungen/erzeugen")
def generate():
    form = request.form
    ids = form.getlist("service_id")
    include = bool(form.get("notfall"))
    options, errors = _options(form)
    profile = load_profile()
    if errors:
        flash(" ".join(errors.values()), "error")
        return redirect(_selection_url(ids, form))
    if missing := missing_fields(profile, options.payment_method):
        flash(f"Persönliche Daten unvollständig: {', '.join(missing)}.", "error")
        return redirect(url_for("settings.profile"))
    try:
        with g.store.transaction() as conn:
            groups = req.build_groups(conn, ids, include_requested=include, mode=_mode(form))
            created = req.create_requests(conn, groups, profile=profile, options=options,
                                          data_dir=current_app.config["DATA_DIR"])
    except (RequestError, FormError) as e:
        flash(str(e), "error")
        return redirect(_selection_url(ids, form))
    for c in created:
        flash((f"Formular erzeugt: {Path(c.file_name).name} (Anforderung Nr. {c.number}, Entwurf)",
               url_for("requests.download", request_id=c.request_id)), "download")
    flash("Nach dem Abgeben bitte jede Anforderung als „eingereicht“ markieren – erst dann gelten die Dienste als angefordert.", "info")
    if len(created) == 1:
        return redirect(url_for("requests.detail", request_id=created[0].request_id))
    return redirect(url_for("requests.index"))


@bp.post("/anforderungen/manuell")
def manual():
    form = request.form
    ids = form.getlist("service_id")
    try:
        date = parse_date_input(form.get("sign_date", "")) if form.get("sign_date") else today_iso()
        with g.store.transaction() as conn:
            count = req.mark_manual(conn, ids, date, include_requested=bool(form.get("notfall")), mode=_mode(form))
    except (ValueError, RequestError) as e:
        flash(str(e), "error")
        return redirect(_selection_url(ids, form))
    flash(f"{len(ids)} Dienste als angefordert markiert ({count} Anforderung(en), ohne Datei).", "success")
    return redirect(url_for("requests.index"))
