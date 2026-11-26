"""Table metadata shared by merge, export and restore."""

from __future__ import annotations

import sqlite3
from dataclasses import dataclass


@dataclass(frozen=True)
class Table:
    name: str
    pk: tuple[str, ...]


# Parents before children. `meta` is deliberately absent: it is per-copy sync bookkeeping.
TABLES: tuple[Table, ...] = (
    Table("setting", ("key",)),
    Table("payer", ("id",)),
    Table("venue", ("id",)),
    Table("payment", ("id",)),
    Table("service", ("id",)),
    Table("pay_request", ("id",)),
    Table("request_item", ("request_id", "service_id")),
    Table("checkout", ("id",)),
    Table("checkout_item", ("checkout_id", "service_id")),
    Table("merge_log", ("id",)),
    Table("generation_log", ("id",)),
)
TABLE_BY_NAME = {t.name: t for t in TABLES}


def columns(conn: sqlite3.Connection, table: str) -> list[str]:
    return [row[1] for row in conn.execute(f"PRAGMA table_info({table})")]


def table_names(conn: sqlite3.Connection) -> set[str]:
    return {row[0] for row in conn.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}


def get_meta(conn: sqlite3.Connection, key: str, default: str | None = None) -> str | None:
    row = conn.execute("SELECT value FROM meta WHERE key = ?", (key,)).fetchone()
    return row[0] if row else default


def set_meta(conn: sqlite3.Connection, key: str, value: object) -> None:
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        (key, "" if value is None else str(value)),
    )
