"""Flask application: local web UI on 127.0.0.1 (DESIGN.md §7)."""

from __future__ import annotations

import secrets
from contextlib import ExitStack
from pathlib import Path

from flask import Flask, abort, flash, g, render_template, request, session

from .. import __version__
from ..config import Device
from ..db.migrate import SCHEMA_VERSION
from ..db.migrate import SchemaTooNew
from ..domain.quarters import quarter_status
from ..domain.services import STATUS_LABELS
from ..sync.store import ReadOnly, Store, StoreError
from ..util import fmt_cents, fmt_date
from .lifecycle import HEARTBEAT_SECONDS
from .helpers import amount_input, date_input, datetime_de, request_period, weekday_short

NAV = [
    ("services.index", "Dienste"),
    ("requests.index", "Anforderungen"),
    ("payments.index", "Zahlungen"),
    ("overview.index", "Übersicht"),
    ("checkouts.index", "Check-outs"),
    ("catalog.index", "Orte & Zahler"),
    ("imports.index", "Import"),
    ("services.trash", "Papierkorb"),
    ("settings.index", "Einstellungen"),
]
STATUS_CLASSES = {"open": "st-open", "draft": "st-draft", "requested": "st-requested", "paid": "st-paid", "settled": "st-settled"}


def create_app(
    data_dir: Path, state_dir: Path, device: Device, *, allowed_hosts: set[str] | None = None, read_only: bool = False
) -> Flask:
    app = Flask(__name__)
    app.config.update(
        SECRET_KEY=secrets.token_hex(32),
        SESSION_COOKIE_SAMESITE="Strict",
        MAX_CONTENT_LENGTH=100 * 1024 * 1024,  # uploads (CSV, check-out PDFs, photos of printed pages)
        DATA_DIR=Path(data_dir),
        STATE_DIR=Path(state_dir),
        DEVICE=device,
        ALLOWED_HOSTS=allowed_hosts,
        READ_ONLY=read_only,
    )

    # ------------------------------------------------------------ security (local server, still guard it)

    @app.before_request
    def _guard() -> None:
        hosts = app.config["ALLOWED_HOSTS"]
        if hosts is not None and request.host not in hosts:  # DNS-rebinding protection
            abort(400)
        if request.method == "POST":
            token = request.form.get("csrf_token") or request.headers.get("X-CSRF-Token")
            if not token or token != session.get("csrf_token"):
                abort(400, "Ungültiges Formular-Token – bitte die Seite neu laden.")

    def csrf_token() -> str:
        if "csrf_token" not in session:
            session["csrf_token"] = secrets.token_urlsafe(32)
        return session["csrf_token"]

    # ------------------------------------------------------------ one locked store per request

    @app.before_request
    def _open_store() -> None:
        if request.endpoint in ("static", "ping", "tab_alive", "tab_bye"):
            return
        stack = ExitStack()
        g.store = stack.enter_context(Store(app.config["DATA_DIR"], app.config["STATE_DIR"], app.config["DEVICE"]))
        g.stack = stack

    @app.after_request
    def _store_messages(response):
        store = g.get("store")
        if store is not None:
            for message in store.messages:
                flash(message, "info")
            store.messages.clear()
        return response

    @app.teardown_request
    def _close_store(_exc: BaseException | None) -> None:
        stack = g.pop("stack", None)
        if stack is not None:
            stack.close()

    # ------------------------------------------------------------ errors

    @app.errorhandler(SchemaTooNew)
    @app.errorhandler(ReadOnly)
    def _read_only(e: Exception):
        app.config["READ_ONLY"] = True
        return render_template("error.html", title="Nur-Lese-Modus", message=str(e)), 409

    @app.errorhandler(StoreError)
    def _store_error(e: Exception):
        return render_template("error.html", title="Fehler", message=str(e)), 500

    @app.errorhandler(400)
    def _bad_request(e):
        return render_template("error.html", title="Ungültige Anfrage", message=e.description), 400

    @app.errorhandler(413)
    def _too_large(e):
        return render_template("error.html", title="Datei zu groß", message="Die Dateien sind zusammen größer als 100 MB – bitte weniger oder kleinere Bilder hochladen."), 413

    @app.errorhandler(404)
    def _not_found(e):
        return render_template("error.html", title="Nicht gefunden", message="Diese Seite gibt es nicht."), 404

    # ------------------------------------------------------------ template helpers

    app.jinja_env.filters.update(
        date_de=fmt_date, cents=fmt_cents, amount_input=amount_input, weekday=weekday_short,
        date_input=date_input, datetime_de=datetime_de, request_period=request_period,
    )

    @app.context_processor
    def _globals() -> dict:
        store = g.get("store")
        notices = 0
        quarter = None
        if store is not None and store.has_working():
            with store.read() as conn:
                notices = conn.execute("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0").fetchone()[0]
                quarter = quarter_status(conn)
        return {
            "csrf_token": csrf_token,
            "nav": NAV,
            "status_labels": STATUS_LABELS,
            "status_classes": STATUS_CLASSES,
            "read_only": app.config["READ_ONLY"],
            "dirty": store.dirty if store is not None else False,
            "data_dir_available": store.data_dir_available if store is not None else True,
            "merge_notices": notices,
            "quarter": quarter,
            "device_name": app.config["DEVICE"].name,
            "app_version": __version__,
            "schema_version": SCHEMA_VERSION,
            "can_quit": app.config.get("SHUTDOWN") is not None,
            "tab_watch": app.config.get("TAB_WATCH") is not None,
            "heartbeat_seconds": HEARTBEAT_SECONDS,
            "data_dir": app.config["DATA_DIR"],
        }

    @app.get("/ping")
    def ping() -> str:
        return "dienstwerk"

    # Open browser tabs report in; the server stops once none is left (web/lifecycle.py).
    @app.post("/tab/alive")
    def tab_alive():
        if (tabs := app.config.get("TAB_WATCH")) is not None and (tab := request.form.get("tab")):
            tabs.alive(tab)
        return "", 204

    @app.post("/tab/bye")
    def tab_bye():
        if (tabs := app.config.get("TAB_WATCH")) is not None and (tab := request.form.get("tab")):
            tabs.bye(tab)
        return "", 204

    @app.post("/beenden")
    def quit_app():
        """Stop the local server (needed when started from the desktop launcher, without a terminal)."""
        store = g.get("store")
        if store is not None:
            store.sync()
        shutdown = app.config.get("SHUTDOWN")
        if shutdown is not None:
            shutdown()
        return render_template("quit.html", stopped=True)

    from . import views_catalog, views_checkouts, views_import, views_misc, views_payments, views_requests, views_services

    app.register_blueprint(views_services.bp)
    app.register_blueprint(views_catalog.bp)
    app.register_blueprint(views_requests.bp)
    app.register_blueprint(views_payments.bp)
    app.register_blueprint(views_import.bp)
    app.register_blueprint(views_checkouts.bp)
    app.register_blueprint(views_misc.overview_bp)
    app.register_blueprint(views_misc.settings_bp)
    app.register_blueprint(views_misc.sync_bp)
    return app
