"""Overview (statistics), settings and sync status."""

from __future__ import annotations

import json

from flask import Blueprint, flash, g, jsonify, redirect, render_template, request, url_for

from ..db.migrate import SchemaTooNew
from ..db.schema import get_meta
from ..domain import filenames, form_rules, rules, settings, stats
from ..profile import LABELS as PROFILE_LABELS
from ..profile import Profile, iban_valid, load_profile, missing_fields, normalize_iban, profile_path, save_profile, svnr_warnings
from ..util import parse_amount_cents, parse_date
from .helpers import amount_input, safe_next

overview_bp = Blueprint("overview", __name__)
settings_bp = Blueprint("settings", __name__)
sync_bp = Blueprint("sync", __name__)

MONTHS_SHORT = ["Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"]
FILENAME_LABELS = {"month": "Dateiname Monatsformular", "quarter": "Dateiname Quartalsformular",
                   "twoday": "Dateiname 2-Tage-Formular"}


# ---------------------------------------------------------------- overview

@overview_bp.get("/uebersicht")
def index():
    with g.store.read() as conn:
        years = stats.years(conn)
        year = request.args.get("jahr") or (years[0] if years else "alle")
        if year != "alle" and year not in years:
            year = years[0] if years else "alle"
        selected = None if year == "alle" else year
        limit_year = int(settings.get(conn, "limit_year_cents"))
        limit_issues = [
            (date, rules.advice_text(advice), advice)
            for date, payer_id, _ in rules.day_totals_over_limit(conn)
            if (selected is None or date.startswith(selected))
            and (advice := rules.day_limit_advice(conn, date, payer_id=payer_id))
        ]
        months = stats.per_month(conn, selected) if selected else None
        per_payer_limit = rules.limit_per_payer(conn)
        usage = rules.year_limit_usage(conn)
        limit_by_year: dict[str, dict] = {}
        for u in usage:
            if u["year"] not in limit_by_year or u["used"] > limit_by_year[u["year"]]["used"]:
                limit_by_year[u["year"]] = u
        limit_by_payer = {u["payer_id"]: u["used"] for u in usage if u["year"] == selected} if per_payer_limit else {}
        return render_template(
            "overview.html", years=years, year=year, totals=stats.totals(conn, selected),
            per_year=stats.per_year(conn), per_venue=stats.per_venue(conn, selected),
            per_payer=stats.per_payer(conn, selected), months=months, months_short=MONTHS_SHORT,
            month_max=max((m["total"] for m in months), default=0) if months else 0,
            limit_year=limit_year, limit_issues=limit_issues, mismatches=rules.payment_mismatches(conn),
            limit_by_year=limit_by_year, limit_by_payer=limit_by_payer, per_payer_limit=per_payer_limit,
            overlaps=form_rules.overlaps(conn),
        )


# ---------------------------------------------------------------- settings

@settings_bp.get("/einstellungen")
def index():
    with g.store.read() as conn:
        return _render(conn)


def _render(conn, form=None, errors=None, status_code: int = 200):
    stored = {
        "default_fee": amount_input(int(settings.get(conn, "default_fee_cents"))),
        "limit_day": amount_input(int(settings.get(conn, "limit_day_cents"))),
        "limit_year": amount_input(int(settings.get(conn, "limit_year_cents"))),
        "activity": settings.get(conn, "form.activity"),
        "limit_scope": settings.get(conn, "limit_scope"),
        **{f"filename_{t}": settings.get(conn, key) for t, key in filenames.SETTING_KEYS.items()},
    }
    values = {**stored, **form.to_dict()} if form else stored   # fields missing from a submission: stored value
    defaults = {
        "default_fee": amount_input(settings.DEFAULTS["default_fee_cents"]),
        "limit_day": amount_input(settings.DEFAULTS["limit_day_cents"]),
        "limit_year": amount_input(settings.DEFAULTS["limit_year_cents"]),
    }
    errors = errors or {}
    profile = load_profile()
    payer = conn.execute("SELECT short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name").fetchone()
    file_names = []
    for form_type, key in filenames.SETTING_KEYS.items():
        field = f"filename_{form_type}"
        pattern = str(values.get(field) or "")
        example = None if errors.get(field) or filenames.validate(form_type, pattern) else filenames.example(
            form_type, pattern, profile.surname, profile.given_name, payer[0] if payer else "Eidenberg")
        file_names.append({"field": field, "label": FILENAME_LABELS[form_type], "default": settings.DEFAULTS[key],
                           "example": example, "placeholders": filenames.PLACEHOLDERS[form_type]})
    return render_template("settings.html", values=values, defaults=defaults, errors=errors,
                           file_names=file_names), status_code


@settings_bp.post("/einstellungen")
def save():
    form, store = request.form, g.store
    errors: dict[str, str] = {}
    parsed: dict[str, object] = {}
    for field, key in (("default_fee", "default_fee_cents"), ("limit_day", "limit_day_cents"), ("limit_year", "limit_year_cents")):
        try:
            parsed[key] = parse_amount_cents(form.get(field, ""))
        except ValueError as e:
            errors[field] = str(e)
    parsed["form.activity"] = form.get("activity", "").strip()
    parsed["limit_scope"] = "total" if form.get("limit_scope") == "total" else "payer"
    for form_type, key in filenames.SETTING_KEYS.items():
        field = f"filename_{form_type}"
        if field not in form:
            continue                                  # not on the submitted page: keep the stored value
        pattern = form.get(field, "").strip() or str(settings.DEFAULTS[key])
        if error := filenames.validate(form_type, pattern):
            errors[field] = error
        parsed[key] = pattern
    with store.read() as conn:
        if errors:
            return _render(conn, form, errors, 400)
        changed = {k: v for k, v in parsed.items() if settings.get(conn, k) != v}
    if changed:
        with store.transaction() as conn:
            for key, value in changed.items():
                settings.set(conn, key, value)
        flash("Einstellungen gespeichert.", "success")
    else:
        flash("Keine Änderungen.", "info")
    return redirect(url_for("settings.index"))


# ---------------------------------------------------------------- sync

@sync_bp.get("/sync")
def index():
    store = g.store
    with store.read() as conn:
        logs = [
            dict(r, summary=json.loads(r["details_json"]).get("summary", []))
            for r in conn.execute("SELECT * FROM merge_log ORDER BY happened_at DESC LIMIT 30")
        ]
        info = {
            "dataset_id": get_meta(conn, "dataset_id"),
            "written_at": get_meta(conn, "written_at"),
            "written_by": get_meta(conn, "written_by_device"),
            "generations": conn.execute("SELECT COUNT(*) FROM generation_log").fetchone()[0],
            "devices": [r[0] for r in conn.execute("SELECT DISTINCT device FROM generation_log ORDER BY device")],
        }
    snapshots = len(store._snapshot_entries()) if store.data_dir_available else 0
    return render_template("sync.html", info=info, logs=logs, snapshots=snapshots)


@sync_bp.post("/sync")
def sync_now():
    g.store.sync()
    flash("Synchronisiert." if not g.store.dirty else "Änderungen konnten noch nicht übertragen werden.",
          "success" if not g.store.dirty else "warning")
    return redirect(safe_next(request.form.get("next"), url_for("sync.index")))


@sync_bp.post("/sync/bestaetigen")
def acknowledge():
    store = g.store
    with store.read() as conn:
        pending = conn.execute("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0").fetchone()[0]
    if pending:
        with store.transaction() as conn:
            conn.execute("UPDATE merge_log SET acknowledged = 1 WHERE acknowledged = 0")
    flash(f"{pending} Hinweis(e) als gelesen markiert.", "success")
    return redirect(url_for("sync.index"))


@sync_bp.post("/sync/auto")
def auto():
    """Called by the browser when the tab becomes visible again."""
    store = g.store
    query = "SELECT COUNT(*) FROM generation_log WHERE device <> ?"
    with store.read() as conn:
        before = conn.execute(query, (store.device.name,)).fetchone()[0]
    try:
        store.sync()
    except SchemaTooNew:
        return jsonify(changed=False, read_only=True)
    with store.read() as conn:
        after = conn.execute(query, (store.device.name,)).fetchone()[0]
    return jsonify(changed=after != before, read_only=False)


# ---------------------------------------------------------------- personal data (this device only)

@settings_bp.get("/profil")
def profile():
    p = load_profile()
    return render_template("profile.html", values=vars(p), errors={}, labels=PROFILE_LABELS, path=profile_path(),
                           missing=missing_fields(p), warnings=svnr_warnings(p.svnr, p.birth_date))


@settings_bp.post("/profil")
def save_profile_view():
    form = request.form
    errors: dict[str, str] = {}
    values = {k: form.get(k, "").strip() for k in PROFILE_LABELS}
    if values["birth_date"]:
        try:
            iso = parse_date(values["birth_date"])
            values["birth_date"] = f"{iso[8:]}.{iso[5:7]}.{iso[:4]}"
        except ValueError as e:
            errors["birth_date"] = str(e)
    if values["iban"]:
        if iban_valid(values["iban"]):
            values["iban"] = normalize_iban(values["iban"])
        else:
            errors["iban"] = "Diese IBAN ist ungültig (Prüfsumme stimmt nicht) – Tippfehler?"
    values["bic"] = values["bic"].replace(" ", "").upper()
    if values["payment_method"] not in ("transfer", "cash"):
        values["payment_method"] = "transfer"
    p = Profile(**values)
    if errors:
        return render_template("profile.html", values=values, errors=errors, labels=PROFILE_LABELS, path=profile_path(),
                               missing=[], warnings=[]), 400
    save_profile(p)
    flash("Persönliche Daten gespeichert (nur auf diesem Gerät).", "success")
    for w in svnr_warnings(p.svnr, p.birth_date):
        flash(w, "warning")
    return redirect(url_for("settings.profile"))
