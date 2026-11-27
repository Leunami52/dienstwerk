"""Payers (paying entities) and venues (churches)."""

from __future__ import annotations

import sqlite3

from . import repo


def payer_by_short(conn: sqlite3.Connection, short_name: str) -> sqlite3.Row | None:
    return conn.execute(
        "SELECT * FROM payer WHERE short_name = ? AND deleted_at IS NULL", (short_name,)
    ).fetchone()


def venue_by_name(conn: sqlite3.Connection, name: str) -> sqlite3.Row | None:
    return conn.execute("SELECT * FROM venue WHERE name = ? AND deleted_at IS NULL", (name,)).fetchone()


def create_payer(
    conn: sqlite3.Connection,
    short_name: str,
    name: str | None = None,
    *,
    parent_id: str | None = None,
    default_fee_cents: int | None = None,
    note: str | None = None,
) -> str:
    return repo.insert(conn, "payer", {
        "short_name": short_name,
        "name": name or short_name,
        "parent_id": parent_id,
        "default_fee_cents": default_fee_cents,
        "note": note,
    })


def create_venue(
    conn: sqlite3.Connection,
    name: str,
    default_payer_id: str,
    *,
    full_name: str | None = None,
    municipality: str | None = None,
    default_fee_cents: int | None = None,
    default_time: str | None = None,
    note: str | None = None,
    default_settlement: str = "form",
) -> str:
    return repo.insert(conn, "venue", {
        "default_settlement": default_settlement,
        "name": name,
        "default_payer_id": default_payer_id,
        "full_name": full_name,
        "municipality": municipality,
        "default_fee_cents": default_fee_cents,
        "default_time": default_time,
        "note": note,
    })


def ensure_venue(conn: sqlite3.Connection, name: str) -> str:
    """Existing venue by name, or a new one paid by a payer of the same name."""
    if venue := venue_by_name(conn, name):
        return venue["id"]
    payer = payer_by_short(conn, name)
    payer_id = payer["id"] if payer else create_payer(conn, name)
    return create_venue(conn, name, payer_id)
