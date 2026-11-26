"""CSV import of paper records. File format: CSV_IMPORT_GUIDE.md.

Validation happens completely before anything is written; the import is all or nothing.
"""

from __future__ import annotations

import csv
import io
import sqlite3
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

from ..domain import repo, rules, settings
from ..util import (
    fmt_cents, parse_amount_cents, parse_date, parse_flag_or_date, parse_time, today_iso,
)

SERVICE_SPEC: dict[str, list[str]] = {
    "nr": ["nr", "nummer", "number"],
    "date": ["date", "datum"],
    "time": ["time", "beginn", "uhrzeit", "zeit"],
    "venue": ["venue", "ort"],
    "fee": ["fee", "betrag"],
    "payer": ["payer", "zahler"],
    "settlement": ["settlement", "abrechnung"],
    "requested": ["requested", "angefordert"],
    "request_group": ["request_group", "anforderung"],
    "paid_on": ["paid_on", "bezahlt_am", "bezahlt"],
    "payment_method": ["payment_method", "zahlungsart"],
    "payment_ref": ["payment_ref", "zahlungsreferenz", "referenz"],
    "payment_group": ["payment_group", "zahlung"],
    "note": ["note", "notiz", "anmerkung", "kommentar"],
}
VENUE_SPEC: dict[str, list[str]] = {
    "venue": ["venue", "ort"],
    "full_name": ["full_name", "bezeichnung"],
    "municipality": ["municipality", "gemeinde"],
    "payer": ["payer", "zahler"],
    "payer_name": ["payer_name", "zahler_name"],
    "parent_payer": ["parent_payer", "pfarre"],
    "fee": ["fee", "betrag"],
    "time": ["time", "beginn", "uhrzeit"],
    "settlement": ["settlement", "abrechnung"],
    "note": ["note", "notiz"],
}
_SETTLEMENTS = {
    "formular": "form", "form": "form", "f": "form", "freiwilligenpauschale": "form",
    "bar": "cash", "cash": "cash", "b": "cash", "bar ohne formular": "cash", "bar, ohne formular": "cash",
}


def parse_settlement(text: str) -> str:
    value = _SETTLEMENTS.get(text.strip().lower())
    if value is None:
        raise ValueError(f"„{text}“: erwartet „formular“ oder „bar“ (bar = ohne Formular, kein Limit)")
    return value


_METHODS = {
    "bank": "transfer", "überweisung": "transfer", "ueberweisung": "transfer", "transfer": "transfer",
    "bar": "cash", "cash": "cash",
}


@dataclass
class Issue:
    file: str
    line: int | None
    column: str | None
    message: str

    def __str__(self) -> str:
        where = self.file
        if self.line is not None:
            where += f", Zeile {self.line}"
        if self.column:
            where += f", Spalte „{self.column}“"
        return f"{where}: {self.message}"


@dataclass
class ImportReport:
    dry_run: bool = False
    errors: list[Issue] = field(default_factory=list)
    warnings: list[Issue] = field(default_factory=list)
    infos: list[str] = field(default_factory=list)
    services: int = 0
    venues_created: int = 0
    payers_created: int = 0
    requests: int = 0
    payments: int = 0

    @property
    def ok(self) -> bool:
        return not self.errors

    def summary(self) -> str:
        return (
            f"{self.services} Dienste, {self.venues_created} neue Orte, {self.payers_created} neue Zahler, "
            f"{self.requests} Anforderungen, {self.payments} Zahlungen"
        )


@dataclass
class _Payer:
    short: str
    name: str | None = None
    parent: str | None = None


@dataclass
class _Venue:
    name: str
    payer: str
    full_name: str | None = None
    municipality: str | None = None
    fee: int | None = None
    time: str | None = None
    note: str | None = None
    line: int | None = None
    settlement: str = "form"


@dataclass
class _Service:
    line: int
    number: int
    date: str
    time: str | None
    venue: str
    payer: str
    fee: int
    requested: bool
    requested_on: str | None
    request_group: str | None
    paid: bool
    paid_on: str | None
    method: str
    ref: str | None
    payment_group: str | None
    note: str | None
    settlement: str = "form"


@dataclass
class _Plan:
    payers: dict[str, _Payer] = field(default_factory=dict)
    venues: dict[str, _Venue] = field(default_factory=dict)
    services: list[_Service] = field(default_factory=list)
    requests: dict[tuple, list[_Service]] = field(default_factory=dict)
    payments: dict[tuple, list[_Service]] = field(default_factory=dict)


# ---------------------------------------------------------------- reading

def _norm_header(text: str) -> str:
    return text.strip().lower().replace(" ", "_").replace("-", "_")


def _read_table(
    path: Path, spec: dict[str, list[str]], required: set[str], report: ImportReport
) -> list[tuple[int, dict[str, str]]]:
    label = path.name
    try:
        text = path.read_text(encoding="utf-8-sig")
    except UnicodeDecodeError:
        report.errors.append(Issue(label, None, None, "Datei ist nicht UTF-8-kodiert. Bitte als „Unicode (UTF-8)“ speichern."))
        return []
    except OSError as e:
        report.errors.append(Issue(label, None, None, f"Datei kann nicht gelesen werden: {e}"))
        return []
    first = next((ln for ln in text.splitlines() if ln.strip()), None)
    if first is None:
        report.errors.append(Issue(label, None, None, "Datei ist leer."))
        return []
    delimiter = ";" if ";" in first else "," if "," in first else "\t" if "\t" in first else ";"
    aliases = {alias: canon for canon, names in spec.items() for alias in names}
    reader = csv.reader(io.StringIO(text, newline=""), delimiter=delimiter)
    header: list[str | None] | None = None
    rows: list[tuple[int, dict[str, str]]] = []
    for record in reader:
        line = reader.line_num
        if not any(cell.strip() for cell in record):
            continue
        if header is None:
            header, seen = [], set()
            for cell in record:
                key = _norm_header(cell)
                canon = aliases.get(key)
                if not key:
                    header.append(None)
                elif canon is None:
                    report.errors.append(Issue(
                        label, line, cell.strip(),
                        f"Unbekannte Spalte. Erlaubt sind: {', '.join(spec)} (oder die deutschen Namen laut Anleitung).",
                    ))
                    header.append(None)
                elif canon in seen:
                    report.errors.append(Issue(label, line, cell.strip(), "Spalte ist doppelt vorhanden."))
                    header.append(None)
                else:
                    seen.add(canon)
                    header.append(canon)
            for missing in sorted(required - seen):
                report.errors.append(Issue(label, line, missing, "Pflichtspalte fehlt."))
            continue
        if len(record) > len(header) and any(c.strip() for c in record[len(header):]):
            report.errors.append(Issue(label, line, None, "Mehr Werte als Spalten – fehlen Anführungszeichen um eine Notiz?"))
            continue
        rows.append((line, {canon: (record[i].strip() if i < len(record) else "")
                            for i, canon in enumerate(header) if canon}))
    if header is None:
        report.errors.append(Issue(label, None, None, "Datei enthält keine Kopfzeile."))
    return rows


def _parse(row: dict, col: str, fn: Callable[[str], object], file: str, line: int, report: ImportReport):
    value = row.get(col, "")
    if not value:
        return None
    try:
        return fn(value)
    except ValueError as e:
        report.errors.append(Issue(file, line, col, str(e)))
        return None


def _ranges(numbers: list[tuple[int, int]]) -> str:
    return ", ".join(str(a) if a == b else f"{a}–{b}" for a, b in numbers)


# ---------------------------------------------------------------- planning

def _build_plan(
    conn: sqlite3.Connection,
    venue_rows: list[tuple[int, dict]],
    service_rows: list[tuple[int, dict]],
    vfile: str,
    sfile: str,
    auto_venues: bool,
    report: ImportReport,
) -> _Plan:
    plan = _Plan()
    existing_payers = {r["short_name"]: r for r in conn.execute("SELECT * FROM payer WHERE deleted_at IS NULL")}
    existing_venues = {r["name"]: r for r in conn.execute(
        "SELECT v.*, p.short_name AS payer_short FROM venue v JOIN payer p ON p.id = v.default_payer_id "
        "WHERE v.deleted_at IS NULL"
    )}

    def error(file: str, line: int | None, col: str | None, msg: str) -> None:
        report.errors.append(Issue(file, line, col, msg))

    def warn(file: str, line: int | None, col: str | None, msg: str) -> None:
        report.warnings.append(Issue(file, line, col, msg))

    def plan_payer(short: str, file: str, line: int, name: str | None = None, parent: str | None = None) -> None:
        if short in existing_payers:
            if name and name != existing_payers[short]["name"]:
                warn(file, line, "payer_name",
                     f"Zahler „{short}“ existiert bereits als „{existing_payers[short]['name']}“ – Name bleibt unverändert.")
            return
        p = plan.payers.setdefault(short, _Payer(short))
        if name:
            if p.name and p.name != name:
                error(file, line, "payer_name", f"Widersprüchliche Namen für Zahler „{short}“: „{p.name}“ / „{name}“.")
            p.name = name
        if parent:
            if p.parent and p.parent != parent:
                error(file, line, "parent_payer", f"Widersprüchliche Pfarre für Zahler „{short}“: „{p.parent}“ / „{parent}“.")
            p.parent = parent

    # -- venues.csv
    for line, row in venue_rows:
        name = row.get("venue", "")
        if not name:
            error(vfile, line, "venue", "Name des Orts fehlt.")
            continue
        if name in plan.venues:
            error(vfile, line, "venue", f"Ort „{name}“ ist doppelt angegeben (zuerst in Zeile {plan.venues[name].line}).")
            continue
        if name in existing_venues:
            report.infos.append(f"Ort „{name}“ ist bereits vorhanden – Angaben aus {vfile} werden für ihn nicht übernommen.")
            continue
        fee = _parse(row, "fee", parse_amount_cents, vfile, line, report)
        time = _parse(row, "time", parse_time, vfile, line, report)
        payer = row.get("payer") or name
        parent = row.get("parent_payer") or None
        if parent == payer:
            error(vfile, line, "parent_payer", "Ein Zahler kann nicht seine eigene Pfarre sein.")
            parent = None
        plan_payer(payer, vfile, line, name=row.get("payer_name") or None, parent=parent)
        if parent:
            plan_payer(parent, vfile, line)
        settlement = _parse(row, "settlement", parse_settlement, vfile, line, report) or "form"
        plan.venues[name] = _Venue(
            name, payer, row.get("full_name") or None, row.get("municipality") or None,
            fee, time, row.get("note") or None, line, settlement,
        )

    # -- services.csv
    existing_numbers = {r[0] for r in conn.execute("SELECT number FROM service")}
    existing_keys = {tuple(r) for r in conn.execute(
        "SELECT s.date, v.name, s.start_time FROM service s JOIN venue v ON v.id = s.venue_id WHERE s.deleted_at IS NULL"
    )}
    seen_numbers: dict[int, int] = {}
    seen_keys: dict[tuple, int] = {}
    unknown_venues: dict[str, list[int]] = {}
    unknown_payers: dict[str, list[int]] = {}
    global_fee = int(settings.get(conn, "default_fee_cents"))
    today = today_iso()

    for line, row in service_rows:
        errors_before = len(report.errors)

        number = None
        nr_text = row.get("nr", "")
        if not nr_text:
            error(sfile, line, "nr", "Nummer fehlt.")
        else:
            try:
                number = int(nr_text)
                if number <= 0:
                    raise ValueError
            except ValueError:
                error(sfile, line, "nr", f"„{nr_text}“ ist keine gültige Nummer (ganze Zahl größer 0).")
                number = None
        if number is not None:
            if number in seen_numbers:
                error(sfile, line, "nr", f"Nr. {number} kommt doppelt vor (auch in Zeile {seen_numbers[number]}).")
            elif number in existing_numbers:
                error(sfile, line, "nr", f"Nr. {number} existiert bereits im Datenbestand.")
            else:
                seen_numbers[number] = line

        if not row.get("date"):
            error(sfile, line, "date", "Datum fehlt.")
        date = _parse(row, "date", parse_date, sfile, line, report)
        time = _parse(row, "time", parse_time, sfile, line, report)

        venue = row.get("venue", "")
        if not venue:
            error(sfile, line, "venue", "Ort fehlt.")
        elif venue not in existing_venues and venue not in plan.venues:
            if auto_venues:
                plan.venues[venue] = _Venue(venue, venue, line=line)
                plan_payer(venue, sfile, line)
                report.infos.append(f"Ort „{venue}“ wird neu angelegt (Zahler „{venue}“).")
            else:
                unknown_venues.setdefault(venue, []).append(line)

        payer_override = row.get("payer") or None
        if payer_override and payer_override not in existing_payers and payer_override not in plan.payers:
            if auto_venues:
                plan_payer(payer_override, sfile, line)
                warn(sfile, line, "payer", f"Zahler „{payer_override}“ wird neu angelegt.")
            else:
                unknown_payers.setdefault(payer_override, []).append(line)

        fee = _parse(row, "fee", parse_amount_cents, sfile, line, report)
        settlement = _parse(row, "settlement", parse_settlement, sfile, line, report)
        requested, requested_on = _parse(row, "requested", parse_flag_or_date, sfile, line, report) or (False, None)
        paid, paid_on = _parse(row, "paid_on", parse_flag_or_date, sfile, line, report) or (False, None)
        method_text = row.get("payment_method", "")
        method = "unknown"
        if method_text:
            method = _METHODS.get(method_text.lower(), "")
            if not method:
                error(sfile, line, "payment_method", f"Unbekannte Zahlungsart „{method_text}“ (erlaubt: bank, überweisung, bar).")

        if len(report.errors) > errors_before or venue in unknown_venues or payer_override in unknown_payers:
            continue

        venue_payer = existing_venues[venue]["payer_short"] if venue in existing_venues else plan.venues[venue].payer
        payer = payer_override or venue_payer
        if fee is None:
            venue_fee = existing_venues[venue]["default_fee_cents"] if venue in existing_venues else plan.venues[venue].fee
            payer_fee = existing_payers[payer]["default_fee_cents"] if payer in existing_payers else None
            fee = next(f for f in (venue_fee, payer_fee, global_fee) if f is not None)

        ref = row.get("payment_ref") or None
        payment_group = row.get("payment_group") or None
        request_group = row.get("request_group") or None
        if settlement is None:
            settlement = existing_venues[venue]["default_settlement"] if venue in existing_venues else plan.venues[venue].settlement
        if settlement == "cash" and (requested or request_group):
            warn(sfile, line, "requested", "Bar ohne Formular – Angabe „angefordert“ wird ignoriert.")
            requested, requested_on, request_group = False, None, None
        if fee == 0:
            if requested or paid or method_text or ref or payment_group or request_group:
                warn(sfile, line, "fee", "Betrag 0 € – Angaben zu Anforderung/Zahlung werden ignoriert (gilt als erledigt).")
            requested, requested_on, paid, paid_on = False, None, False, None
            method, ref, payment_group, request_group = "unknown", None, None, None
        if not paid and (method_text or ref or payment_group):
            warn(sfile, line, "paid_on", "Nicht als bezahlt markiert – Zahlungsangaben werden ignoriert.")
            method, ref, payment_group = "unknown", None, None
        if not requested and request_group:
            warn(sfile, line, "request_group", "Nicht als angefordert markiert – Anforderungsgruppe wird ignoriert.")
            request_group = None
        if requested_on and requested_on < date:
            warn(sfile, line, "requested", "Anforderungsdatum liegt vor dem Dienstdatum.")
        if paid_on and paid_on < date:
            warn(sfile, line, "paid_on", "Zahlungsdatum liegt vor dem Dienstdatum.")
        if paid_on and requested_on and paid_on < requested_on:
            warn(sfile, line, "paid_on", "Zahlungsdatum liegt vor dem Anforderungsdatum.")
        if date > today:
            warn(sfile, line, "date", "Datum liegt in der Zukunft.")
        key = (date, venue, time)
        if key in seen_keys:
            warn(sfile, line, None, f"Möglicherweise doppelt: gleicher Tag, Ort und Beginn wie Zeile {seen_keys[key]}.")
        elif key in existing_keys:
            warn(sfile, line, None, "Möglicherweise doppelt: gleicher Tag, Ort und Beginn existiert bereits im Datenbestand.")
        seen_keys.setdefault(key, line)

        plan.services.append(_Service(
            line, number, date, time, venue, payer, fee, requested, requested_on, request_group,
            paid, paid_on, method, ref, payment_group, row.get("note") or None, settlement,
        ))

    for name, lines in unknown_venues.items():
        error(sfile, None, "venue",
              f"Unbekannter Ort „{name}“ (Zeilen {', '.join(map(str, lines))}). "
              "Bitte in venues.csv ergänzen oder mit --auto-venues automatisch anlegen.")
    for name, lines in unknown_payers.items():
        error(sfile, None, "payer",
              f"Unbekannter Zahler „{name}“ (Zeilen {', '.join(map(str, lines))}). "
              "Bitte in venues.csv ergänzen oder mit --auto-venues automatisch anlegen.")

    if plan.services:
        numbers = sorted(existing_numbers | set(seen_numbers))
        gaps, expected = [], 1
        for n in numbers:
            if n > expected:
                gaps.append((expected, n - 1))
            expected = n + 1
        if gaps:
            report.infos.append(f"Lücken in der Nummerierung (nur zur Info): {_ranges(gaps)}")

    # -- requests: one per payer × month × requested value × request_group
    for s in plan.services:
        if s.requested:
            plan.requests.setdefault((s.payer, s.date[:7], s.requested_on, s.request_group or ""), []).append(s)

    # -- payments: explicit group, or payer × date × method × reference
    for s in plan.services:
        if s.paid:
            # Cash without the form is never merged with form services – otherwise it would count towards the limit.
            key = ("group", s.payment_group) if s.payment_group else ("auto", s.payer, s.paid_on, s.method, s.ref or "", s.settlement)
            plan.payments.setdefault(key, []).append(s)
    for key, group in plan.payments.items():
        if key[0] != "group":
            continue
        lines = ", ".join(str(s.line) for s in group)
        if len({s.paid_on for s in group}) > 1:
            error(sfile, None, "paid_on", f"Zahlung „{key[1]}“: unterschiedliche Zahlungsdaten (Zeilen {lines}).")
        if len({s.method for s in group if s.method != "unknown"}) > 1:
            error(sfile, None, "payment_method", f"Zahlung „{key[1]}“: unterschiedliche Zahlungsarten (Zeilen {lines}).")
        if len({s.ref for s in group if s.ref}) > 1:
            error(sfile, None, "payment_ref", f"Zahlung „{key[1]}“: unterschiedliche Referenzen (Zeilen {lines}).")
    return plan


# ---------------------------------------------------------------- applying

def _apply(conn: sqlite3.Connection, plan: _Plan, report: ImportReport) -> None:
    payer_ids = {r["short_name"]: r["id"] for r in conn.execute("SELECT id, short_name FROM payer WHERE deleted_at IS NULL")}
    for p in plan.payers.values():
        payer_ids[p.short] = repo.insert(conn, "payer", {"short_name": p.short, "name": p.name or p.short})
    for p in plan.payers.values():
        if p.parent:
            repo.update(conn, "payer", payer_ids[p.short], {"parent_id": payer_ids[p.parent]})

    venue_ids = {r["name"]: r["id"] for r in conn.execute("SELECT id, name FROM venue WHERE deleted_at IS NULL")}
    for v in plan.venues.values():
        venue_ids[v.name] = repo.insert(conn, "venue", {
            "name": v.name, "full_name": v.full_name, "municipality": v.municipality,
            "default_payer_id": payer_ids[v.payer], "default_fee_cents": v.fee,
            "default_time": v.time, "note": v.note, "default_settlement": v.settlement,
        })

    service_ids: dict[int, str] = {}
    for s in sorted(plan.services, key=lambda s: s.number):
        service_ids[s.number] = repo.insert(conn, "service", {
            "number": s.number, "date": s.date, "start_time": s.time, "venue_id": venue_ids[s.venue],
            "payer_id": payer_ids[s.payer], "fee_cents": s.fee, "note": s.note, "settlement": s.settlement,
        })

    for (payer, period, submitted_on, _group), group in sorted(
        plan.requests.items(), key=lambda kv: min(s.number for s in kv[1])
    ):
        request_id = repo.insert(conn, "pay_request", {
            "number": repo.next_number(conn, "pay_request"), "payer_id": payer_ids[payer], "period": period,
            "status": "submitted", "submitted_on": submitted_on, "origin": "imported",
        })
        for s in group:
            repo.insert(conn, "request_item", {
                "request_id": request_id, "service_id": service_ids[s.number], "amount_cents": s.fee,
            })

    for _key, group in sorted(plan.payments.items(), key=lambda kv: min(s.number for s in kv[1])):
        payers = {s.payer for s in group}
        payment_id = repo.insert(conn, "payment", {
            "received_on": group[0].paid_on,
            "amount_cents": sum(s.fee for s in group),
            "method": next((s.method for s in group if s.method != "unknown"), "unknown"),
            "payer_id": payer_ids[next(iter(payers))] if len(payers) == 1 else None,
            "reference": next((s.ref for s in group if s.ref), None),
            "origin": "imported",
        })
        for s in group:
            repo.update(conn, "service", service_ids[s.number], {"payment_id": payment_id})

    report.payers_created = len(plan.payers)
    report.venues_created = len(plan.venues)
    report.services = len(plan.services)
    report.requests = len(plan.requests)
    report.payments = len(plan.payments)


def _post_checks(conn: sqlite3.Connection, plan: _Plan, sfile: str, report: ImportReport) -> None:
    dates = {s.date for s in plan.services}
    for date, payer_id, _total in rules.day_totals_over_limit(conn):
        if date in dates and (advice := rules.day_limit_advice(conn, date, payer_id=payer_id)):
            report.warnings.append(Issue(sfile, None, None, "Tageslimit – " + rules.advice_text(advice)))
    year_limit = int(settings.get(conn, "limit_year_cents"))
    years = {d[:4] for d in dates}
    for u in rules.year_limit_usage(conn):
        if u["year"] in years and u["by_service_date"] > year_limit:
            who = f" ({u['payer']})" if u["payer"] else ""
            report.warnings.append(Issue(sfile, None, None,
                f"{u['year']}{who}: Summe {fmt_cents(u['by_service_date'])} überschreitet die Jahresgrenze von {fmt_cents(year_limit)}."))


def import_csv(
    conn: sqlite3.Connection,
    services_path: Path,
    venues_path: Path | None = None,
    *,
    auto_venues: bool = False,
    dry_run: bool = False,
) -> ImportReport:
    """Validate and import. With `dry_run` (or on any error) the database is left unchanged."""
    report = ImportReport(dry_run=dry_run)
    venue_rows = _read_table(venues_path, VENUE_SPEC, {"venue"}, report) if venues_path else []
    service_rows = _read_table(services_path, SERVICE_SPEC, {"nr", "date", "venue"}, report)
    if not report.ok:
        return report
    sfile, vfile = services_path.name, (venues_path.name if venues_path else "venues.csv")
    plan = _build_plan(conn, venue_rows, service_rows, vfile, sfile, auto_venues, report)
    if not report.ok:
        return report

    conn.execute("SAVEPOINT csv_import")
    try:
        _apply(conn, plan, report)
        _post_checks(conn, plan, sfile, report)
    except sqlite3.Error as e:
        conn.execute("ROLLBACK TO csv_import")
        conn.execute("RELEASE csv_import")
        report.errors.append(Issue(sfile, None, None, f"Datenbankfehler: {e}"))
        return report
    if dry_run:
        conn.execute("ROLLBACK TO csv_import")
    conn.execute("RELEASE csv_import")
    return report
