"""Aggregations for the overview page."""

from __future__ import annotations

import sqlite3

from .rules import LIMITED_PAYMENT_SQL

_SUMS = (
    "COUNT(*) AS count, COALESCE(SUM(fee_cents), 0) AS total, "
    "COALESCE(SUM(CASE WHEN status IN ('open', 'draft') THEN fee_cents END), 0) AS open, "
    "COALESCE(SUM(CASE WHEN status = 'requested' THEN fee_cents END), 0) AS requested, "
    "COALESCE(SUM(CASE WHEN status = 'paid' THEN fee_cents END), 0) AS paid, "
    "COALESCE(SUM(CASE WHEN status = 'settled' THEN 1 END), 0) AS unpaid_count, "
    "COALESCE(SUM(CASE WHEN settlement = 'cash' THEN fee_cents END), 0) AS cash, "
    "COALESCE(SUM(CASE WHEN settlement = 'form' THEN fee_cents END), 0) AS form_total"
)


def years(conn: sqlite3.Connection) -> list[str]:
    return [r[0] for r in conn.execute("SELECT DISTINCT substr(date, 1, 4) FROM v_service ORDER BY 1 DESC")]


def totals(conn: sqlite3.Connection, year: str | None = None) -> dict:
    where, params = ("WHERE substr(date, 1, 4) = ?", (year,)) if year else ("", ())
    return dict(conn.execute(f"SELECT {_SUMS} FROM v_service {where}", params).fetchone())


def per_year(conn: sqlite3.Connection) -> list[dict]:
    received = dict(conn.execute(
        "SELECT substr(received_on, 1, 4), SUM(amount_cents) FROM payment pm "
        f"WHERE deleted_at IS NULL AND received_on IS NOT NULL AND {LIMITED_PAYMENT_SQL} GROUP BY 1"
    ).fetchall())
    rows = conn.execute(f"SELECT substr(date, 1, 4) AS year, {_SUMS} FROM v_service GROUP BY 1 ORDER BY 1 DESC")
    return [dict(r, received=received.get(r["year"], 0)) for r in rows]


def per_venue(conn: sqlite3.Connection, year: str | None = None) -> list[dict]:
    where, params = ("WHERE substr(date, 1, 4) = ?", (year,)) if year else ("", ())
    return [dict(r) for r in conn.execute(
        f"SELECT venue_id, venue_name, {_SUMS}, MAX(date) AS last_date FROM v_service {where} "
        "GROUP BY venue_id ORDER BY count DESC, venue_name", params
    )]


def per_payer(conn: sqlite3.Connection, year: str | None = None) -> list[dict]:
    where, params = ("WHERE substr(date, 1, 4) = ?", (year,)) if year else ("", ())
    return [dict(r) for r in conn.execute(
        f"SELECT payer_id, payer_short, payer_name, {_SUMS} FROM v_service {where} "
        "GROUP BY payer_id ORDER BY total DESC, payer_short", params
    )]


def per_month(conn: sqlite3.Connection, year: str) -> list[dict]:
    found = {r["month"]: dict(r) for r in conn.execute(
        f"SELECT CAST(substr(date, 6, 2) AS INTEGER) AS month, {_SUMS} FROM v_service "
        "WHERE substr(date, 1, 4) = ? GROUP BY 1", (year,)
    )}
    empty = {"count": 0, "total": 0, "open": 0, "requested": 0, "paid": 0, "unpaid_count": 0, "cash": 0, "form_total": 0}
    return [found.get(m, dict(empty, month=m)) for m in range(1, 13)]
