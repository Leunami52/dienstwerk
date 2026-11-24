"""CSV import in the browser: upload → check (dry run, nothing written) → confirm (all or nothing)."""

from __future__ import annotations

import re
import secrets
import shutil
import time
from pathlib import Path

from flask import Blueprint, Response, abort, current_app, flash, g, redirect, render_template, request, url_for

from ..io.csv_import import SERVICE_SPEC, VENUE_SPEC, import_csv
from ..sync.store import StoreError

bp = Blueprint("imports", __name__)

_TOKEN = re.compile(r"[0-9a-f]{32}")
_SAFE_NAME = re.compile(r"[^A-Za-z0-9ÄÖÜäöüß._ -]")
_MAX_AGE_SECONDS = 24 * 3600

COLUMN_HELP = {
    "services": [
        ("nr", "ja", "laufende Nummer vom Papier (eindeutig, Lücken erlaubt)"),
        ("date", "ja", "Datum, z. B. 06.01.2025"),
        ("time", "", "Beginn, z. B. 9:30"),
        ("venue", "ja", "Ort – wie in venues.csv"),
        ("fee", "", "Betrag; leer = Standard des Orts (meist 20 €), 0 = unbezahlt"),
        ("payer", "", "nur wenn ausnahmsweise ein anderer Zahler gezahlt hat"),
        ("settlement", "", "formular oder bar (= bar ohne Formular, kein Limit); leer = Vorgabe des Orts"),
        ("requested", "", "angefordert? leer = nein, x = ja (Datum unbekannt), oder Datum"),
        ("request_group", "", "nur zum Aufteilen in getrennte Anforderungen"),
        ("paid_on", "", "bezahlt? leer = nein, x = ja (Datum unbekannt), oder Datum"),
        ("payment_method", "", "bank / überweisung oder bar"),
        ("payment_ref", "", "Zahlungsreferenz, falls bekannt"),
        ("payment_group", "", "gleiche Bezeichnung = eine gemeinsame Zahlung"),
        ("note", "", "Notiz"),
    ],
    "venues": [
        ("venue", "ja", "Name des Orts, genau wie in services.csv"),
        ("full_name", "", "z. B. Pfarrkirche Eidenberg"),
        ("municipality", "", "Gemeinde"),
        ("payer", "", "Kurzname des Zahlers (Standard: wie der Ort)"),
        ("payer_name", "", "voller Name, z. B. Pfarrteilgemeinde Eidenberg"),
        ("parent_payer", "", "größere Pfarre (nur für Auswertungen)"),
        ("fee", "", "Standardbetrag des Orts"),
        ("time", "", "üblicher Beginn"),
        ("settlement", "", "Vorgabe für die Dienste: formular (Standard) oder bar"),
        ("note", "", "Notiz"),
    ],
}


def _uploads_root() -> Path:
    return current_app.config["STATE_DIR"] / "uploads"


def _cleanup_old_uploads() -> None:
    root = _uploads_root()
    if not root.is_dir():
        return
    for d in root.iterdir():
        if d.is_dir() and time.time() - d.stat().st_mtime > _MAX_AGE_SECONDS:
            shutil.rmtree(d, ignore_errors=True)


def _upload_dir(token: str) -> Path:
    if not _TOKEN.fullmatch(token or ""):
        abort(400, "Ungültiger Import – bitte die Dateien erneut auswählen.")
    path = _uploads_root() / token
    if not path.is_dir():
        abort(400, "Die hochgeladenen Dateien sind nicht mehr vorhanden – bitte erneut auswählen.")
    return path


def _files(directory: Path) -> tuple[Path, Path | None]:
    services = next((directory / "services").iterdir())
    venues_dir = directory / "venues"
    venues = next(venues_dir.iterdir(), None) if venues_dir.is_dir() else None
    return services, venues


def _save(upload, directory: Path, kind: str) -> Path:
    original = Path(upload.filename or f"{kind}.csv").name
    safe = _SAFE_NAME.sub("_", original)[:80] or f"{kind}.csv"
    (directory / kind).mkdir(parents=True, exist_ok=True)
    path = directory / kind / safe  # own folder per kind, so messages show the original file name
    upload.save(path)
    return path


@bp.get("/import")
def index():
    _cleanup_old_uploads()
    return render_template("import.html", columns=COLUMN_HELP, specs={"services": SERVICE_SPEC, "venues": VENUE_SPEC})


@bp.post("/import/pruefen")
def check():
    services_file = request.files.get("services")
    venues_file = request.files.get("venues")
    if services_file is None or not services_file.filename:
        flash("Bitte eine Datei mit den Diensten (services.csv) auswählen.", "error")
        return redirect(url_for("imports.index"))
    token = secrets.token_hex(16)
    directory = _uploads_root() / token
    directory.mkdir(parents=True)
    services_path = _save(services_file, directory, "services")
    venues_path = _save(venues_file, directory, "venues") if venues_file and venues_file.filename else None
    auto_venues = bool(request.form.get("auto_venues"))
    with g.store.read() as conn:
        report = import_csv(conn, services_path, venues_path, auto_venues=auto_venues, dry_run=True)
    if not report.ok:
        shutil.rmtree(directory, ignore_errors=True)
    return render_template("import_check.html", report=report, token=token, auto_venues=auto_venues,
                           services_name=services_file.filename, venues_name=venues_file.filename if venues_path else None)


@bp.post("/import/ausfuehren")
def run():
    directory = _upload_dir(request.form.get("token", ""))
    services_path, venues_path = _files(directory)
    auto_venues = bool(request.form.get("auto_venues"))
    store = g.store
    store.snapshot("pre-import")

    class _Failed(StoreError):
        pass

    try:
        with store.transaction() as conn:
            report = import_csv(conn, services_path, venues_path, auto_venues=auto_venues)
            if not report.ok:
                raise _Failed()
    except _Failed:
        # The data changed between check and import (e.g. a number now exists) – show the new result.
        return render_template("import_check.html", report=report, token=None, auto_venues=auto_venues,
                               services_name=services_path.name,
                               venues_name=venues_path.name if venues_path else None), 409
    shutil.rmtree(directory, ignore_errors=True)
    flash(f"Importiert: {report.summary()}.", "success")
    for w in report.warnings:
        flash(f"Hinweis aus dem Import – {w}", "warning")
    return redirect(url_for("services.index", sort="alt"))


@bp.post("/import/abbrechen")
def cancel():
    token = request.form.get("token", "")
    if _TOKEN.fullmatch(token):
        shutil.rmtree(_uploads_root() / token, ignore_errors=True)
    return redirect(url_for("imports.index"))


@bp.get("/import/vorlage/<kind>.csv")
def template(kind: str):
    spec = {"services": SERVICE_SPEC, "venues": VENUE_SPEC}.get(kind)
    if spec is None:
        abort(404)
    content = "﻿" + ";".join(spec) + "\n"  # BOM so spreadsheet programs recognise UTF-8
    return Response(content, mimetype="text/csv; charset=utf-8",
                    headers={"Content-Disposition": f"attachment; filename={kind}.csv"})
