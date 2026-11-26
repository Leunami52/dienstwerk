"""Restore data from check-out payloads (from the PDF, its JSON, or its printed QR codes).

Matching is by stable, printed identifiers: services and requests by their number, payments by their
key, venues by name, payers by short name. Two modes:
  * default ("only missing"): add what is missing, plus purely additive links (an unpaid service gets
    its restored payment, missing request entries are added). Nothing existing is changed.
  * overwrite: additionally take over every difference and deletion – the state of the check-out wins.
With several check-outs, the most recent one (highest number) wins per record.
"""

from __future__ import annotations

import sqlite3
from dataclasses import dataclass, field

from ..util import fmt_cents, fmt_date, new_id, utc_now
from . import repo
from .checkouts import payment_key
from .payments import refresh_payer

_FIELD_LABELS = {"date": "Datum", "time": "Beginn", "venue": "Ort", "payer": "Zahler", "fee": "Betrag",
                 "settlement": "Abrechnung", "note": "Notiz", "payment": "Zahlung", "deleted": "gelöscht",
                 "period": "Monat", "status": "Status", "submitted_on": "eingereicht", "received_on": "erhalten",
                 "amount": "Betrag", "method": "Art", "reference": "Referenz", "form_type": "Formular", "part": "Teil", "seq": "2-Tage-Nr."}


def _show(field_name: str, value) -> str:
    if value is None or value == "":
        return "–"
    if field_name in ("fee", "amount"):
        return fmt_cents(value)
    if field_name in ("date", "submitted_on", "received_on"):
        return fmt_date(value)
    if field_name == "deleted":
        return "ja" if value else "nein"
    if field_name == "settlement":
        return "bar" if value == "cash" else "Formular"
    return str(value)


@dataclass
class Difference:
    kind: str            # service | request | payment
    ident: str           # number or key
    changes: dict        # field -> (current, from check-out)

    @property
    def text(self) -> str:
        label = {"service": "Dienst Nr.", "request": "Anforderung Nr.", "payment": "Zahlung"}[self.kind]
        parts = [f"{_FIELD_LABELS.get(f, f)}: {_show(f, cur)} → {_show(f, new)}" for f, (cur, new) in self.changes.items()]
        return f"{label} {self.ident}: " + "; ".join(parts)


@dataclass
class RestorePlan:
    checkouts: list[int] = field(default_factory=list)
    merged: dict = field(default_factory=dict)
    add_payers: list[str] = field(default_factory=list)
    add_venues: list[str] = field(default_factory=list)
    add_requests: list[int] = field(default_factory=list)
    add_payments: list[str] = field(default_factory=list)
    add_services: list[int] = field(default_factory=list)
    links: list[str] = field(default_factory=list)          # additive links on existing services (texts)
    differences: list[Difference] = field(default_factory=list)

    @property
    def additions(self) -> int:
        return (len(self.add_payers) + len(self.add_venues) + len(self.add_requests) + len(self.add_payments)
                + len(self.add_services) + len(self.links))

    def summary(self) -> str:
        return (f"{len(self.add_services)} Dienste, {len(self.add_requests)} Anforderungen, {len(self.add_payments)} Zahlungen, "
                f"{len(self.add_venues)} Orte, {len(self.add_payers)} Zahler neu; {len(self.links)} Verknüpfungen; "
                f"{len(self.differences)} Abweichungen")


def request_fields(row: list) -> tuple:
    """(nr, payer, period, status, submitted_on, origin, form_type, part, parts, seq) – older rows are padded
    (v1: no form fields, v2: no two-day number)."""
    padded = list(row) + [None] * (10 - len(row))
    padded[6] = padded[6] or "month"
    return tuple(padded[:10])


def merge_payloads(payloads: list[dict]) -> tuple[dict, list[int]]:
    merged = {"P": {}, "V": {}, "R": {}, "Z": {}, "S": {}}
    numbers = []
    for p in sorted(payloads, key=lambda p: p["co"][0]):
        numbers.append(p["co"][0])
        for row in p["P"]:
            merged["P"][row[0]] = row
        for row in p["V"]:
            merged["V"][row[0]] = row
        for row in p["R"]:
            merged["R"][row[0]] = request_fields(row)
        for row in p["Z"]:
            merged["Z"][row[0]] = row
        for row in p["S"]:
            merged["S"][row[0]] = row
    return merged, sorted(set(numbers))


def _db_state(conn: sqlite3.Connection) -> dict:
    payers = {r["short_name"]: r for r in conn.execute("SELECT * FROM payer WHERE deleted_at IS NULL")}
    venues = {r["name"]: r for r in conn.execute("SELECT * FROM venue WHERE deleted_at IS NULL")}
    requests = {r["number"]: r for r in conn.execute(
        "SELECT r.*, p.short_name AS payer_short FROM pay_request r JOIN payer p ON p.id = r.payer_id")}
    payments = {payment_key(r["id"]): r for r in conn.execute("SELECT * FROM payment WHERE deleted_at IS NULL")}
    services = {r["number"]: r for r in conn.execute(
        "SELECT s.*, v.name AS venue_name, p.short_name AS payer_short, pm.id AS live_payment_id "
        "FROM service s JOIN venue v ON v.id = s.venue_id JOIN payer p ON p.id = s.payer_id "
        "LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL")}
    items: dict[str, set[int]] = {}
    for r in conn.execute("SELECT i.service_id, r.number FROM request_item i JOIN pay_request r ON r.id = i.request_id "
                          "WHERE r.deleted_at IS NULL"):
        items.setdefault(r["service_id"], set()).add(r["number"])
    return {"payers": payers, "venues": venues, "requests": requests, "payments": payments, "services": services,
            "items": items}


def plan(conn: sqlite3.Connection, payloads: list[dict]) -> RestorePlan:
    merged, numbers = merge_payloads(payloads)
    db = _db_state(conn)
    result = RestorePlan(checkouts=numbers, merged=merged)

    referenced = set(merged["P"]) | {v[3] for v in merged["V"].values()} | {r[1] for r in merged["R"].values()} \
        | {z[4] for z in merged["Z"].values() if z[4]} | {s[4] for s in merged["S"].values()} \
        | {p[2] for p in merged["P"].values() if p[2]}
    result.add_payers = sorted(s for s in referenced if s and s not in db["payers"])
    result.add_venues = sorted(n for n in merged["V"] if n not in db["venues"])

    for nr, (_, payer, period, status, submitted_on, _origin, form_type, part, parts, seq) in sorted(merged["R"].items()):
        cur = db["requests"].get(nr)
        if cur is None:
            result.add_requests.append(nr)
            continue
        changes = {}
        for f, new, old in (("payer", payer, cur["payer_short"]), ("period", period, cur["period"]),
                            ("status", status, cur["status"]), ("submitted_on", submitted_on, cur["submitted_on"]),
                            ("form_type", form_type, cur["form_type"]), ("part", part, cur["part"]),
                            ("seq", seq, cur["seq"]),
                            ("deleted", False, cur["deleted_at"] is not None)):
            if new != old:
                changes[f] = (old, new)
        if changes:
            result.differences.append(Difference("request", str(nr), changes))

    for key, (_, received_on, amount, method, _payer, reference, _note) in sorted(merged["Z"].items()):
        cur = db["payments"].get(key)
        if cur is None:
            result.add_payments.append(key)
            continue
        changes = {f: (old, new) for f, new, old in (
            ("received_on", received_on, cur["received_on"]), ("amount", amount, cur["amount_cents"]),
            ("method", method, cur["method"]), ("reference", reference, cur["reference"])) if new != old}
        if changes:
            result.differences.append(Difference("payment", key, changes))

    restored_keys = set(result.add_payments)
    restored_requests = set(result.add_requests)
    for nr, s in sorted(merged["S"].items()):
        _, date, time, venue, payer, fee, settlement, note, zkey, reqs, _change, deleted = s
        cur = db["services"].get(nr)
        if cur is None:
            if not deleted:
                result.add_services.append(nr)
            continue
        cur_key = payment_key(cur["live_payment_id"]) if cur["live_payment_id"] else None
        if zkey and cur_key is None and not cur["deleted_at"] and zkey in (restored_keys | set(db["payments"])):
            result.links.append(f"Dienst Nr. {nr} → Zahlung {zkey}")
        missing_items = {r[0] for r in reqs} - db["items"].get(cur["id"], set())
        if missing_items and not cur["deleted_at"] and missing_items <= (restored_requests | set(db["requests"])):
            result.links.append(f"Dienst Nr. {nr} → Anforderung Nr. {', '.join(map(str, sorted(missing_items)))}")
        changes = {}
        for f, new, old in (("deleted", bool(deleted), cur["deleted_at"] is not None), ("date", date, cur["date"]),
                            ("time", time, cur["start_time"]), ("venue", venue, cur["venue_name"]),
                            ("payer", payer, cur["payer_short"]), ("fee", fee, cur["fee_cents"]),
                            ("settlement", settlement, cur["settlement"]), ("note", note, cur["note"])):
            if new != old:
                changes[f] = (old, new)
        if zkey != cur_key and cur_key is not None:
            changes["payment"] = (cur_key, zkey)
        if changes:
            result.differences.append(Difference("service", str(nr), changes))
    return result


def apply(conn: sqlite3.Connection, payloads: list[dict], *, overwrite: bool = False) -> RestorePlan:
    """Apply a freshly computed plan (inside the caller's transaction). Returns the plan that was applied."""
    p = plan(conn, payloads)
    m = p.merged
    db = _db_state(conn)

    payer_ids = {short: row["id"] for short, row in db["payers"].items()}
    for short in p.add_payers:
        name = m["P"].get(short, [short, short, None])[1] or short
        payer_ids[short] = repo.insert(conn, "payer", {"short_name": short, "name": name})
    for short in p.add_payers:
        parent = m["P"].get(short, [None, None, None])[2]
        if parent and parent in payer_ids:
            repo.update(conn, "payer", payer_ids[short], {"parent_id": payer_ids[parent]})

    venue_ids = {name: row["id"] for name, row in db["venues"].items()}
    for name in p.add_venues:
        _, full_name, municipality, payer, settlement = m["V"][name]
        venue_ids[name] = repo.insert(conn, "venue", {
            "name": name, "full_name": full_name, "municipality": municipality,
            "default_payer_id": payer_ids[payer], "default_settlement": settlement or "form"})

    request_ids = {nr: row["id"] for nr, row in db["requests"].items()}
    for nr in p.add_requests:
        _, payer, period, status, submitted_on, origin, form_type, part, parts, seq = m["R"][nr]
        request_ids[nr] = repo.insert(conn, "pay_request", {
            "number": nr, "payer_id": payer_ids[payer], "period": period, "status": status,
            "submitted_on": submitted_on, "origin": origin or "imported", "form_type": form_type,
            "part": part, "parts": parts, "seq": seq})

    payment_ids = {key: row["id"] for key, row in db["payments"].items()}
    for key in p.add_payments:
        _, received_on, amount, method, payer, reference, note = m["Z"][key]
        payment_ids[key] = repo.insert(conn, "payment", {
            "id": new_id()[:-10] + key.lower(),  # keeps the printed key, so re-importing finds it again
            "received_on": received_on, "amount_cents": amount, "method": method,
            "payer_id": payer_ids.get(payer) if payer else None, "reference": reference, "note": note,
            "origin": "imported"})

    def add_items(service_id: str, reqs: list) -> None:
        existing = {r[0] for r in conn.execute("SELECT request_id FROM request_item WHERE service_id = ?", (service_id,))}
        for nr, amount in reqs:
            rid = request_ids.get(nr)
            if rid and rid not in existing:
                repo.insert(conn, "request_item", {"request_id": rid, "service_id": service_id, "amount_cents": amount})

    for nr in p.add_services:
        _, date, time, venue, payer, fee, settlement, note, zkey, reqs, _c, _d = m["S"][nr]
        sid = repo.insert(conn, "service", {
            "number": nr, "date": date, "start_time": time, "venue_id": venue_ids[venue], "payer_id": payer_ids[payer],
            "fee_cents": fee, "settlement": settlement, "note": note, "payment_id": payment_ids.get(zkey) if zkey else None})
        add_items(sid, reqs)

    # additive links on existing services (both modes)
    for nr, row in db["services"].items():
        s = m["S"].get(nr)
        if s is None or row["deleted_at"]:
            continue
        zkey, reqs = s[8], s[9]
        if zkey and row["live_payment_id"] is None and zkey in payment_ids:
            repo.update(conn, "service", row["id"], {"payment_id": payment_ids[zkey]})
        add_items(row["id"], reqs)

    if overwrite:
        for d in p.differences:
            if d.kind == "service":
                row = db["services"][int(d.ident)]
                _, date, time, venue, payer, fee, settlement, note, zkey, reqs, _c, deleted = m["S"][int(d.ident)]
                if venue not in venue_ids:
                    continue
                deleted_at = (row["deleted_at"] or utc_now()) if deleted else None
                repo.update(conn, "service", row["id"], {
                    "date": date, "start_time": time, "venue_id": venue_ids[venue], "payer_id": payer_ids[payer],
                    "fee_cents": fee, "settlement": settlement, "note": note,
                    "payment_id": payment_ids.get(zkey) if zkey else None, "deleted_at": deleted_at,
                })
                add_items(row["id"], reqs)
            elif d.kind == "request":
                _, payer, period, status, submitted_on, _o, form_type, part, parts, seq = m["R"][int(d.ident)]
                repo.update(conn, "pay_request", request_ids[int(d.ident)], {
                    "payer_id": payer_ids[payer], "period": period, "status": status, "submitted_on": submitted_on,
                    "form_type": form_type, "part": part, "parts": parts, "seq": seq, "deleted_at": None})
            elif d.kind == "payment":
                _, received_on, amount, method, _payer, reference, _n = m["Z"][d.ident]
                repo.update(conn, "payment", payment_ids[d.ident], {
                    "received_on": received_on, "amount_cents": amount, "method": method, "reference": reference})
    for key in m["Z"]:
        if key in payment_ids:
            refresh_payer(conn, payment_ids[key])
    return p
