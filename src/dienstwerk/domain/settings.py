"""Synced settings with code defaults. Only values that differ from the default are stored."""

from __future__ import annotations

import json
import sqlite3

from ..util import utc_now

DEFAULTS: dict[str, object] = {
    "default_fee_cents": 2000,
    # Legal limits of the kleines Freiwilligenpauschale (as printed on the form)
    "limit_day_cents": 3000,
    "limit_year_cents": 100000,
    "limit_scope": "payer",  # "payer": limits apply per paying entity; "total": all payers together
    # Request form
    "form.activity": "",  # e.g. "Organist:in"; empty = leave the field empty
    "form.filename_pattern": "{surname}_{payer_short}_{year}_{mon}.xlsx",
    "form.filename_twoday": "{surname}_{payer_short}_{dates}_{seq}.xlsx",
    "form.month_abbr": ["Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
    "form.month_names": [
        "Jänner", "Februar", "März", "April", "Mai", "Juni",
        "Juli", "August", "September", "Oktober", "November", "Dezember",
    ],
}


def get(conn: sqlite3.Connection, key: str) -> object:
    row = conn.execute("SELECT value FROM setting WHERE key = ?", (key,)).fetchone()
    if row is not None:
        return json.loads(row[0])
    if key not in DEFAULTS:
        raise KeyError(key)
    return DEFAULTS[key]


def set(conn: sqlite3.Connection, key: str, value: object) -> None:  # noqa: A001 - module-scoped name
    if key not in DEFAULTS:
        raise KeyError(key)
    conn.execute(
        "INSERT INTO setting (key, value, updated_at) VALUES (?, ?, ?) "
        "ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        (key, json.dumps(value, ensure_ascii=False), utc_now()),
    )
