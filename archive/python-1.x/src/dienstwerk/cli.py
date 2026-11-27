"""Command line interface (German user messages)."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

from . import __version__
from .config import Config, load_config, load_or_create_device, save_config, state_dir
from .db.connection import connect
from .db.migrate import SCHEMA_VERSION, SchemaTooNew, schema_version
from .db.schema import get_meta
from .domain import form_rules, rules, settings
from .domain.services import STATUS_LABELS
from .io import exports, json_export
from .io.csv_import import ImportReport, import_csv
from .io.json_export import ExportFormatError
from .sync.merge import MergeError
from .sync.store import Store, StoreError
from .util import fmt_cents, fmt_date, parse_utc

_STATUS_ARGS = {"offen": "open", "entwurf": "draft", "angefordert": "requested", "bezahlt": "paid", "erledigt": "settled"}


def _err(text: str) -> None:
    print(text, file=sys.stderr)


def _print_messages(store: Store) -> None:
    for message in store.messages:
        _err(f"Hinweis: {message}")
    store.messages.clear()


def _local_time(iso: str | None) -> str:
    if not iso:
        return "–"
    return parse_utc(iso).astimezone().strftime("%d.%m.%Y %H:%M")


@contextmanager
def _opened_store() -> Iterator[Store]:
    cfg = load_config()
    if cfg.data_dir is None:
        raise StoreError("Noch nicht eingerichtet. Zuerst: dienstwerk init <Datenordner> [--new]")
    sdir = state_dir()
    store = Store(cfg.data_dir, sdir, load_or_create_device(sdir))
    with store:
        try:
            store.open()
            yield store
        finally:
            _print_messages(store)


def _table(headers: list[str], rows: list[list[str]], right: set[int] = frozenset()) -> str:
    widths = [max(len(h), *(len(r[i]) for r in rows)) if rows else len(h) for i, h in enumerate(headers)]

    def fmt(cells: list[str]) -> str:
        return "  ".join(c.rjust(w) if i in right else c.ljust(w) for i, (c, w) in enumerate(zip(cells, widths))).rstrip()

    lines = [fmt(headers), "  ".join("─" * w for w in widths)]
    lines += [fmt(r) for r in rows]
    return "\n".join(lines)


# ---------------------------------------------------------------- commands

def cmd_init(args: argparse.Namespace) -> int:
    data_dir = args.data_dir.expanduser().resolve()
    sdir = state_dir()
    store = Store(data_dir, sdir, load_or_create_device(sdir, args.device_name))
    with store:
        try:
            if store.has_working() and not args.force:
                same = False
                if store.canonical_path.exists():
                    conn = connect(store.canonical_path)
                    try:
                        same = get_meta(conn, "dataset_id") == store.dataset_id()
                    finally:
                        conn.close()
                if not same:
                    _err("Auf diesem Gerät existiert bereits ein lokaler Datenbestand, der nicht zu diesem Ordner passt.\n"
                         "Mit --force wird er gesichert und ersetzt.")
                    return 1
                save_config(Config(data_dir=data_dir))
                store.open()
                print(f"Bereits eingerichtet – Datenordner: {data_dir}")
                return 0
            if store.canonical_path.exists():
                if args.new:
                    _err(f"Im Ordner {data_dir} existiert bereits ein Datenbestand – --new ist nicht möglich.")
                    return 1
                store.join()
                print(f"Gerät „{store.device.name}“ ist dem Datenbestand in {data_dir} beigetreten.")
            else:
                if not args.new:
                    _err(f"Im Ordner {data_dir} wurde kein Datenbestand gefunden.\n"
                         f"Neuen anlegen mit: dienstwerk init {args.data_dir} --new")
                    return 1
                store.create_new()
                print(f"Neuer Datenbestand angelegt in {data_dir}.")
            save_config(Config(data_dir=data_dir))
        finally:
            _print_messages(store)
    return 0


def cmd_status(args: argparse.Namespace) -> int:
    with _opened_store() as store, store.read() as conn:
        counts = dict(conn.execute("SELECT status, COUNT(*) FROM v_service GROUP BY status").fetchall())
        total = sum(counts.values())
        detail = ", ".join(f"{STATUS_LABELS[s]}: {counts[s]}" for s in STATUS_LABELS if counts.get(s))
        print(f"Datenordner:      {store.data_dir} ({'erreichbar' if store.data_dir_available else 'NICHT erreichbar'})")
        print(f"Gerät:            {store.device.name}")
        print(f"Datenbestand:     {get_meta(conn, 'dataset_id')}")
        print(f"Schema-Version:   {schema_version(conn)}")
        print(f"Letzter Stand:    {_local_time(get_meta(conn, 'written_at'))} von {get_meta(conn, 'written_by_device') or '–'}")
        print(f"Unveröffentlicht: {'ja – wird beim nächsten Sync übertragen' if store.dirty else 'nein'}")
        print(f"Dienste:          {total}" + (f" ({detail})" if detail else ""))
        if store.read_only:
            print("Modus:            NUR LESEN (Programm-Update nötig)")
        logs = conn.execute("SELECT * FROM merge_log WHERE acknowledged = 0 ORDER BY happened_at").fetchall()
        if logs:
            print(f"\nZusammenführungen mit Hinweisen ({len(logs)}) – bestätigen mit „dienstwerk ack“:")
            for log in logs:
                details = json.loads(log["details_json"])
                print(f"  {_local_time(log['happened_at'])} auf {log['device']}:")
                for line in details.get("summary", []):
                    print(f"    – {line}")
    return 0


def cmd_sync(args: argparse.Namespace) -> int:
    with _opened_store() as store:
        print("Synchronisiert." if not store.dirty else "Änderungen konnten noch nicht übertragen werden.")
    return 0


def _print_report(report: ImportReport) -> None:
    for issue in report.errors:
        _err(f"FEHLER   {issue}")
    for issue in report.warnings:
        _err(f"Warnung  {issue}")
    for info in report.infos:
        _err(f"Info     {info}")


def cmd_import(args: argparse.Namespace) -> int:
    with _opened_store() as store:
        with store.read() as conn:
            report = import_csv(conn, args.services, args.venues, auto_venues=args.auto_venues, dry_run=True)
        _print_report(report)
        if not report.ok:
            _err(f"\n{len(report.errors)} Fehler – es wurde nichts importiert.")
            return 2
        if args.dry_run:
            print(f"\nProbelauf ohne Fehler: {report.summary()}. Es wurde nichts gespeichert.")
            return 0
        store.snapshot("pre-import")
        with store.transaction() as conn:
            final = import_csv(conn, args.services, args.venues, auto_venues=args.auto_venues)
            if not final.ok:
                _print_report(final)
                raise StoreError("Import abgebrochen – es wurde nichts gespeichert.")
        print(f"\nImportiert: {final.summary()}.")
    return 0


def cmd_export(args: argparse.Namespace) -> int:
    with _opened_store() as store, store.read() as conn:
        out = args.out.expanduser() if args.out else store.export_dir
        for path in exports.write_all(conn, out):
            print(path)
    return 0


def cmd_restore(args: argparse.Namespace) -> int:
    data = json_export.load(args.export_file)
    data_dir = args.data_dir.expanduser().resolve()
    if data_dir.exists() and any(data_dir.iterdir()):
        _err(f"Der Ordner {data_dir} ist nicht leer. Wiederherstellung nur in einen leeren Ordner.")
        return 1
    sdir = state_dir()
    store = Store(data_dir, sdir, load_or_create_device(sdir))
    with store:
        try:
            if store.has_working() and not args.force:
                _err("Auf diesem Gerät existiert bereits ein lokaler Datenbestand. Mit --force wird er gesichert und ersetzt.")
                return 1
            store.restore(data)
            save_config(Config(data_dir=data_dir))
            print(f"Datenbestand aus {args.export_file} wiederhergestellt in {data_dir}.")
        finally:
            _print_messages(store)
    return 0


def cmd_list(args: argparse.Namespace) -> int:
    query, params = "SELECT * FROM v_service WHERE 1 = 1", []
    if args.year:
        query += " AND substr(date, 1, 4) = ?"
        params.append(str(args.year))
    if args.venue:
        query += " AND venue_name = ?"
        params.append(args.venue)
    if args.status:
        query += " AND status = ?"
        params.append(_STATUS_ARGS[args.status])
    query += " ORDER BY number"
    with _opened_store() as store, store.read() as conn:
        rows = conn.execute(query, params).fetchall()
    table = [[
        str(r["number"]), fmt_date(r["date"]), r["start_time"] or "", r["venue_name"], fmt_cents(r["fee_cents"]),
        STATUS_LABELS[r["status"]] + (" (bar)" if r["settlement"] == "cash" else ""),
        (fmt_date(r["requested_on"]) or "ja") if r["status"] in ("requested", "paid") and r["request_id"] else "",
        (fmt_date(r["paid_on"]) or "ja") if r["status"] == "paid" else "",
        (r["note"] or "")[:40],
    ] for r in rows]
    print(_table(["Nr.", "Datum", "Beginn", "Ort", "Betrag", "Status", "angefordert", "bezahlt", "Notiz"], table, right={0, 4}))

    def total(statuses: set[str]) -> int:
        return sum(r["fee_cents"] for r in rows if r["status"] in statuses)

    print(f"\n{len(rows)} Dienste · Summe {fmt_cents(total(set(STATUS_LABELS)))} · offen {fmt_cents(total({'open', 'draft'}))}"
          f" · angefordert {fmt_cents(total({'requested'}))} · bezahlt {fmt_cents(total({'paid'}))}")
    return 0


def cmd_doctor(args: argparse.Namespace) -> int:
    problems = 0
    with _opened_store() as store, store.read() as conn:
        integrity = conn.execute("PRAGMA integrity_check").fetchone()[0]
        fk = conn.execute("PRAGMA foreign_key_check").fetchall()
        print(f"Integrität der lokalen Kopie: {integrity}")
        print(f"Verweise:                     {'ok' if not fk else f'{len(fk)} Fehler'}")
        problems += (integrity != "ok") + bool(fk)
        gaps = rules.number_gaps(conn)
        if gaps:
            print(f"Lücken in der Nummerierung:   {', '.join(str(a) if a == b else f'{a}–{b}' for a, b in gaps)}")
        for date, payer_id, _total in rules.day_totals_over_limit(conn):
            if advice := rules.day_limit_advice(conn, date, payer_id=payer_id):
                print(f"Warnung: Tageslimit – {rules.advice_text(advice)}")
        year_limit = int(settings.get(conn, "limit_year_cents"))
        scope = "pro Zahler" if rules.limit_per_payer(conn) else "für alle Zahler zusammen"
        print(f"Grenzen gelten {scope}.")
        for u in rules.year_limit_usage(conn):
            marker = "  ← über der Jahresgrenze!" if u["used"] > year_limit else ""
            who = f" {u['payer']}" if u["payer"] else ""
            print(f"{u['year']}{who}: Dienste {fmt_cents(u['by_service_date'])}, erhalten {fmt_cents(u['by_payment_date'])}"
                  f" (Grenze {fmt_cents(year_limit)}){marker}")
        for o in form_rules.overlaps(conn):
            print(f"Warnung: Überschneidung – {o.text}")
        for p in rules.payment_mismatches(conn):
            print(f"Warnung: Zahlung vom {fmt_date(p['received_on']) or '?'} über {fmt_cents(p['amount_cents'])} "
                  f"– zugeordnete Dienste ergeben {fmt_cents(p['expected_cents'])}")
    print("\nKeine Fehler gefunden." if not problems else f"\n{problems} Fehler gefunden.")
    return 1 if problems else 0


PORT_TRIES = 10   # the configured port and the next nine, in case another program holds it


def _running_instance(port: int) -> bool:
    """Is Dienstwerk already answering on this port?"""
    import urllib.request

    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/ping", timeout=2) as resp:
            return resp.read() == b"dienstwerk"
    except OSError:
        return False


def _port_free(port: int) -> bool:
    """Can we listen on this port? (Werkzeug's own error handling would end the program instead of raising.)"""
    import socket

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)   # same as Werkzeug: TIME_WAIT is no obstacle
        try:
            s.bind(("127.0.0.1", port))
            return True
        except OSError:
            return False


def cmd_serve(args: argparse.Namespace) -> int:
    import threading
    import webbrowser

    from werkzeug.serving import make_server

    from .web.app import create_app
    from .web.lifecycle import TabWatch, watch

    cfg = load_config()
    if cfg.data_dir is None:
        raise StoreError("Noch nicht eingerichtet. Zuerst: dienstwerk init <Datenordner> [--new]")
    first = args.port or cfg.port
    candidates = [first] if args.port else list(range(first, first + PORT_TRIES))
    for port in candidates:                     # a second start just opens the running instance
        if _running_instance(port):
            url = f"http://127.0.0.1:{port}/"
            print(f"Dienstwerk läuft bereits auf {url}")
            if not args.no_browser:
                webbrowser.open(url)
            return 0

    sdir = state_dir()
    device = load_or_create_device(sdir)
    store = Store(cfg.data_dir, sdir, device)
    with store:
        try:
            store.open()
            read_only = store.read_only
        finally:
            _print_messages(store)

    server = app = None
    for port in candidates:
        if not _port_free(port):
            continue                            # held by another program: try the next port
        app = create_app(cfg.data_dir, sdir, device, read_only=read_only,
                         allowed_hosts={f"127.0.0.1:{port}", f"localhost:{port}"})
        try:
            server = make_server("127.0.0.1", port, app, threaded=False)
            break
        except (OSError, SystemExit):           # taken in the meantime (Werkzeug exits instead of raising)
            continue
    if server is None:
        _err(f"Port {candidates[0]}{f'–{candidates[-1]}' if len(candidates) > 1 else ''} belegt. "
             f"Anderen Port wählen: dienstwerk serve --port 8800")
        return 1
    url = f"http://127.0.0.1:{port}/"

    def stop() -> None:
        threading.Thread(target=server.shutdown, daemon=True).start()

    app.config["SHUTDOWN"] = stop
    if not args.keep_running:
        tabs = TabWatch()
        app.config["TAB_WATCH"] = tabs
        watch(tabs, stop)
    if port != candidates[0]:
        print(f"Port {candidates[0]} ist belegt – weiche auf {port} aus.")
    print(f"Dienstwerk läuft auf {url} – beenden mit Strg+C, „Beenden“ in der Oberfläche"
          + ("" if args.keep_running else " oder durch Schließen aller Dienstwerk-Fenster im Browser"))
    if not args.no_browser:
        threading.Timer(0.5, webbrowser.open, (url,)).start()
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nBeendet.")
    finally:
        server.server_close()
    return 0


def cmd_checkout(args: argparse.Namespace) -> int:
    from .domain import checkouts

    with _opened_store() as store:
        with store.transaction() as conn:
            created = checkouts.create(conn, kind="full" if args.full else "delta", data_dir=store.data_dir,
                                       device=store.device.name)
        print(f"Check-out Nr. {created.number} ({created.count} Dienste): {store.data_dir / created.pdf_file}")
    return 0


def cmd_launcher(args: argparse.Namespace) -> int:
    from . import launcher

    if args.action == "install":
        for path in launcher.install():
            print(f"angelegt: {path}")
        print("„Dienstwerk“ ist jetzt im Anwendungsmenü zu finden.")
    else:
        removed = launcher.remove()
        print("\n".join(f"entfernt: {p}" for p in removed) or "Es war kein Starter installiert.")
    return 0


def cmd_ack(args: argparse.Namespace) -> int:
    with _opened_store() as store:
        with store.read() as conn:
            pending = conn.execute("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0").fetchone()[0]
        if pending:
            with store.transaction() as conn:
                conn.execute("UPDATE merge_log SET acknowledged = 1 WHERE acknowledged = 0")
        print(f"{pending} Hinweis(e) bestätigt.")
    return 0


# ---------------------------------------------------------------- parser

def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="dienstwerk", description="Dienstwerk – Kirchendienste, Anforderungen und Zahlungen.")
    parser.add_argument("--version", action="version", version=f"%(prog)s {__version__} (Schema {SCHEMA_VERSION})")
    sub = parser.add_subparsers(dest="command", required=True, metavar="BEFEHL")

    p = sub.add_parser("init", help="Gerät einrichten: neuen Datenbestand anlegen oder bestehendem beitreten")
    p.add_argument("data_dir", type=Path, help="synchronisierter Datenordner, z. B. ~/Sync/Dienstwerk")
    p.add_argument("--new", action="store_true", help="neuen, leeren Datenbestand anlegen")
    p.add_argument("--device-name", help="Name dieses Geräts (Standard: Rechnername)")
    p.add_argument("--force", action="store_true", help="vorhandenen lokalen Datenbestand sichern und ersetzen")
    p.set_defaults(func=cmd_init)

    p = sub.add_parser("serve", help="Weboberfläche starten (öffnet den Browser)")
    p.add_argument("--port", type=int, help="Port (Standard: 8765)")
    p.add_argument("--no-browser", action="store_true", help="Browser nicht automatisch öffnen")
    p.add_argument("--keep-running", action="store_true",
                   help="weiterlaufen, auch wenn alle Browserfenster geschlossen sind")
    p.set_defaults(func=cmd_serve)

    p = sub.add_parser("status", help="Zustand von Datenbestand und Synchronisation anzeigen")
    p.set_defaults(func=cmd_status)

    p = sub.add_parser("sync", help="mit dem Datenordner synchronisieren")
    p.set_defaults(func=cmd_sync)

    p = sub.add_parser("import", help="Papieraufzeichnungen aus CSV importieren (siehe CSV_IMPORT_GUIDE.md)")
    p.add_argument("services", type=Path, help="services.csv")
    p.add_argument("--venues", type=Path, help="venues.csv (Orte und Zahler)")
    p.add_argument("--auto-venues", action="store_true", help="unbekannte Orte/Zahler automatisch anlegen")
    p.add_argument("--dry-run", action="store_true", help="nur prüfen, nichts speichern")
    p.set_defaults(func=cmd_import)

    p = sub.add_parser("export", help="JSON- und CSV-Export schreiben (geschieht auch automatisch)")
    p.add_argument("--out", type=Path, help="Zielordner (Standard: <Datenordner>/export)")
    p.set_defaults(func=cmd_export)

    p = sub.add_parser("restore", help="Datenbestand aus einem JSON-Export in einem leeren Ordner wiederherstellen")
    p.add_argument("export_file", type=Path)
    p.add_argument("data_dir", type=Path)
    p.add_argument("--force", action="store_true", help="vorhandenen lokalen Datenbestand sichern und ersetzen")
    p.set_defaults(func=cmd_restore)

    p = sub.add_parser("list", help="Dienste auflisten")
    p.add_argument("--year", type=int, help="nur dieses Jahr")
    p.add_argument("--venue", help="nur dieser Ort")
    p.add_argument("--status", choices=list(_STATUS_ARGS), help="nur dieser Status")
    p.set_defaults(func=cmd_list)

    p = sub.add_parser("doctor", help="Datenbestand prüfen (Integrität, Limits, Zahlungsbeträge)")
    p.set_defaults(func=cmd_doctor)

    p = sub.add_parser("checkout", help="Check-out (PDF zum Archivieren) erstellen")
    p.add_argument("--full", action="store_true", help="vollständig statt nur Neues/Geändertes")
    p.set_defaults(func=cmd_checkout)

    p = sub.add_parser("launcher", help="Starter im Anwendungsmenü anlegen oder entfernen")
    p.add_argument("action", choices=["install", "remove"])
    p.set_defaults(func=cmd_launcher)

    p = sub.add_parser("ack", help="Hinweise aus Zusammenführungen als gelesen markieren")
    p.set_defaults(func=cmd_ack)
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    from .domain.checkouts import CheckoutError

    try:
        return args.func(args)
    except (StoreError, SchemaTooNew, ExportFormatError, MergeError, CheckoutError, RuntimeError) as e:
        _err(f"Fehler: {e}")
        if args.command == "serve" and not sys.stderr.isatty():  # started from the desktop launcher
            from .launcher import notify

            notify("Dienstwerk konnte nicht starten", str(e))
        return 1
    except KeyboardInterrupt:
        return 130
