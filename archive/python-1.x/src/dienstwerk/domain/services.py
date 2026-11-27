"""Services (jobs)."""

from __future__ import annotations

import sqlite3

from . import repo, settings

STATUS_LABELS = {
    "open": "offen",
    "draft": "Entwurf",
    "requested": "angefordert",
    "paid": "bezahlt",
    "settled": "erledigt (0 €)",
}


def default_fee(conn: sqlite3.Connection, venue_id: str, payer_id: str | None = None) -> int:
    """Venue default → payer default → global default."""
    venue = conn.execute("SELECT * FROM venue WHERE id = ?", (venue_id,)).fetchone()
    if venue["default_fee_cents"] is not None:
        return venue["default_fee_cents"]
    payer = conn.execute(
        "SELECT default_fee_cents FROM payer WHERE id = ?", (payer_id or venue["default_payer_id"],)
    ).fetchone()
    if payer and payer["default_fee_cents"] is not None:
        return payer["default_fee_cents"]
    return int(settings.get(conn, "default_fee_cents"))


def venue_entry_data(conn: sqlite3.Connection, include_id: str | None = None) -> list[dict]:
    """Active venues for the entry form, most used first, with the defaults to pre-fill.

    `include_id` adds that venue even if it is inactive (when editing an old service).
    """
    rows = conn.execute(
        "SELECT v.*, p.short_name AS payer_short, "
        "  (SELECT COUNT(*) FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL) AS uses, "
        "  (SELECT s.start_time FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL "
        "     AND s.start_time IS NOT NULL ORDER BY s.date DESC, s.created_at DESC LIMIT 1) AS last_time "
        "FROM venue v JOIN payer p ON p.id = v.default_payer_id "
        "WHERE v.deleted_at IS NULL AND (v.active = 1 OR v.id = ?) ORDER BY uses DESC, v.name",
        (include_id,),
    ).fetchall()
    return [{
        "id": r["id"], "name": r["name"], "payer_id": r["default_payer_id"], "payer_short": r["payer_short"],
        "fee_cents": default_fee(conn, r["id"]), "time": r["default_time"] or r["last_time"] or "",
        "settlement": r["default_settlement"],
        "uses": r["uses"], "active": bool(r["active"]),
    } for r in rows]


def last_used_venue_id(conn: sqlite3.Connection) -> str | None:
    row = conn.execute(
        "SELECT s.venue_id FROM service s JOIN venue v ON v.id = s.venue_id "
        "WHERE s.deleted_at IS NULL AND v.deleted_at IS NULL AND v.active = 1 ORDER BY s.created_at DESC LIMIT 1"
    ).fetchone()
    return row[0] if row else None


def number_taken(conn: sqlite3.Connection, number: int, exclude_id: str | None = None) -> bool:
    """Numbers of deleted services count as taken: they are never reused."""
    return conn.execute(
        "SELECT 1 FROM service WHERE number = ? AND id IS NOT ?", (number, exclude_id)
    ).fetchone() is not None


def find_duplicates(
    conn: sqlite3.Connection, date: str, venue_id: str, start_time: str | None, exclude_id: str | None = None
) -> list[sqlite3.Row]:
    return conn.execute(
        "SELECT number FROM service WHERE deleted_at IS NULL AND date = ? AND venue_id = ? "
        "AND start_time IS ? AND id IS NOT ? ORDER BY number",
        (date, venue_id, start_time, exclude_id),
    ).fetchall()


def create_service(
    conn: sqlite3.Connection,
    *,
    date: str,
    venue_id: str,
    start_time: str | None = None,
    fee_cents: int | None = None,
    payer_id: str | None = None,
    note: str | None = None,
    number: int | None = None,
    settlement: str | None = None,
) -> str:
    venue = conn.execute("SELECT default_payer_id, default_settlement FROM venue WHERE id = ?", (venue_id,)).fetchone()
    if venue is None:
        raise ValueError(f"Unbekannter Ort {venue_id}")
    payer_id = payer_id or venue["default_payer_id"]
    return repo.insert(conn, "service", {
        "number": number if number is not None else repo.next_number(conn, "service"),
        "date": date,
        "start_time": start_time,
        "venue_id": venue_id,
        "payer_id": payer_id,
        "fee_cents": fee_cents if fee_cents is not None else default_fee(conn, venue_id, payer_id),
        "note": note,
        "settlement": settlement or venue["default_settlement"],
    })
