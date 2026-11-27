"""Payments: one payment covers one or many services (bulk payments)."""

from __future__ import annotations

import sqlite3
from dataclasses import dataclass, field

from ..util import fmt_date
from . import repo

METHOD_LABELS = {"transfer": "Überweisung", "cash": "bar", "unknown": "unbekannt"}


class PaymentError(Exception):
    pass


def record(conn: sqlite3.Connection, service_ids: list[str], *, received_on: str | None, amount_cents: int | None,
           method: str = "transfer", reference: str | None = None, note: str | None = None) -> str:
    """Create a payment for the given services. `amount_cents=None` means "sum of their fees"."""
    if not service_ids:
        raise PaymentError("Bitte mindestens einen Dienst auswählen.")
    if method not in METHOD_LABELS:
        raise PaymentError(f"Unbekannte Zahlungsart {method}")
    placeholders = ", ".join("?" * len(service_ids))
    rows = conn.execute(
        f"SELECT s.id, s.number, s.payer_id, s.fee_cents, s.deleted_at, pm.id AS paid_by FROM service s "
        f"LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL WHERE s.id IN ({placeholders})",
        service_ids,
    ).fetchall()
    if len(rows) != len(set(service_ids)) or any(r["deleted_at"] for r in rows):
        raise PaymentError("Mindestens ein ausgewählter Dienst existiert nicht mehr (gelöscht?).")
    if paid := [str(r["number"]) for r in rows if r["paid_by"]]:
        raise PaymentError(f"Bereits bezahlt: Nr. {', '.join(paid)}.")
    payers = {r["payer_id"] for r in rows}
    payment_id = repo.insert(conn, "payment", {
        "received_on": received_on,
        "amount_cents": sum(r["fee_cents"] for r in rows) if amount_cents is None else amount_cents,
        "method": method,
        "payer_id": next(iter(payers)) if len(payers) == 1 else None,
        "reference": reference or None,
        "note": note or None,
        "origin": "manual",
    })
    for r in rows:
        repo.update(conn, "service", r["id"], {"payment_id": payment_id})
    return payment_id


def expected_cents(conn: sqlite3.Connection, payment_id: str) -> int:
    return conn.execute(
        "SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE payment_id = ? AND deleted_at IS NULL", (payment_id,)
    ).fetchone()[0]


def load(conn: sqlite3.Connection, payment_id: str) -> sqlite3.Row:
    row = conn.execute("SELECT * FROM payment WHERE id = ? AND deleted_at IS NULL", (payment_id,)).fetchone()
    if row is None:
        raise PaymentError("Diese Zahlung gibt es nicht.")
    return row


def update(conn: sqlite3.Connection, payment_id: str, values: dict) -> None:
    load(conn, payment_id)
    repo.update(conn, "payment", payment_id, values)


def unlink(conn: sqlite3.Connection, payment_id: str, service_id: str) -> None:
    row = conn.execute("SELECT 1 FROM service WHERE id = ? AND payment_id = ?", (service_id, payment_id)).fetchone()
    if row is None:
        raise PaymentError("Dieser Dienst gehört nicht zu dieser Zahlung.")
    repo.update(conn, "service", service_id, {"payment_id": None})
    refresh_payer(conn, payment_id)


def refresh_payer(conn: sqlite3.Connection, payment_id: str) -> None:
    """Keep payment.payer_id in line with its services: their single payer, or NULL for several."""
    payers = {r[0] for r in conn.execute(
        "SELECT DISTINCT payer_id FROM service WHERE payment_id = ? AND deleted_at IS NULL", (payment_id,))}
    if not payers:
        return  # keep the last known payer of an (now) empty payment
    new = next(iter(payers)) if len(payers) == 1 else None
    if conn.execute("SELECT payer_id FROM payment WHERE id = ?", (payment_id,)).fetchone()[0] != new:
        repo.update(conn, "payment", payment_id, {"payer_id": new})


@dataclass
class AddResult:
    added: list[int] = field(default_factory=list)                    # service numbers now in the payment
    moved_from: dict[str, list[int]] = field(default_factory=dict)    # source payment id → service numbers
    emptied: list[str] = field(default_factory=list)                  # source payments without services now


def add_services(conn: sqlite3.Connection, payment_id: str, service_ids: list[str], *,
                 allow_move: bool = False) -> AddResult:
    """Add services to an existing payment. With `allow_move`, services of other payments are moved here."""
    load(conn, payment_id)
    if not service_ids:
        raise PaymentError("Bitte mindestens einen Dienst auswählen.")
    placeholders = ", ".join("?" * len(service_ids))
    rows = conn.execute(
        f"SELECT s.id, s.number, s.deleted_at, s.fee_cents, pm.id AS current, pm.received_on "
        f"FROM service s LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL "
        f"WHERE s.id IN ({placeholders}) ORDER BY s.number", service_ids,
    ).fetchall()
    if len(rows) != len(set(service_ids)) or any(r["deleted_at"] for r in rows):
        raise PaymentError("Mindestens ein ausgewählter Dienst existiert nicht mehr (gelöscht?).")
    if not allow_move:
        taken = [r for r in rows if r["current"] and r["current"] != payment_id]
        if taken:
            raise PaymentError("Bereits in einer anderen Zahlung: " + ", ".join(
                f"Nr. {r['number']} (Zahlung vom {fmt_date(r['received_on']) or '?'})" for r in taken)
                + ". Zum Übernehmen „auch aus anderen Zahlungen“ aktivieren.")
    result = AddResult()
    for r in rows:
        if r["current"] == payment_id:
            continue
        if r["current"]:
            result.moved_from.setdefault(r["current"], []).append(r["number"])
        repo.update(conn, "service", r["id"], {"payment_id": payment_id})
        result.added.append(r["number"])
    refresh_payer(conn, payment_id)
    for source in result.moved_from:
        refresh_payer(conn, source)
        if expected_cents(conn, source) == 0 and not conn.execute(
                "SELECT 1 FROM service WHERE payment_id = ? AND deleted_at IS NULL", (source,)).fetchone():
            result.emptied.append(source)
    return result


def match_amount(conn: sqlite3.Connection, payment_id: str) -> int:
    """Set the received amount to the sum of the payment's services; returns the new amount."""
    load(conn, payment_id)
    amount = expected_cents(conn, payment_id)
    repo.update(conn, "payment", payment_id, {"amount_cents": amount})
    return amount


def delete(conn: sqlite3.Connection, payment_id: str) -> int:
    """Soft-delete a payment; its services become unpaid again. Returns how many services were affected."""
    load(conn, payment_id)
    ids = [r[0] for r in conn.execute("SELECT id FROM service WHERE payment_id = ?", (payment_id,))]
    for sid in ids:
        repo.update(conn, "service", sid, {"payment_id": None})
    repo.soft_delete(conn, "payment", payment_id)
    return len(ids)
