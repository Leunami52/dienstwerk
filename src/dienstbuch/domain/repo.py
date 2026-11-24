"""Generic row helpers that maintain ids and timestamps."""

from __future__ import annotations

import sqlite3

from ..db.schema import columns
from ..util import new_id, utc_now


def insert(conn: sqlite3.Connection, table: str, values: dict) -> str | None:
    cols = set(columns(conn, table))
    row = dict(values)
    now = utc_now()
    if "id" in cols:
        row.setdefault("id", new_id())
    if "created_at" in cols:
        row.setdefault("created_at", now)
    if "updated_at" in cols:
        row.setdefault("updated_at", now)
    keys = list(row)
    conn.execute(
        f"INSERT INTO {table} ({', '.join(keys)}) VALUES ({', '.join('?' * len(keys))})",
        [row[k] for k in keys],
    )
    return row.get("id")


def update(conn: sqlite3.Connection, table: str, id_: str, values: dict) -> None:
    row = dict(values)
    row["updated_at"] = utc_now()
    assignments = ", ".join(f"{k} = ?" for k in row)
    conn.execute(f"UPDATE {table} SET {assignments} WHERE id = ?", [*row.values(), id_])


def soft_delete(conn: sqlite3.Connection, table: str, id_: str) -> None:
    update(conn, table, id_, {"deleted_at": utc_now()})


def next_number(conn: sqlite3.Connection, table: str) -> int:
    """Next running number; soft-deleted rows count too, so numbers are never reused."""
    return conn.execute(f"SELECT COALESCE(MAX(number), 0) + 1 FROM {table}").fetchone()[0]
