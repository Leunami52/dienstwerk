from __future__ import annotations

import datetime as dt

from ..domain.rules import WEEKDAYS


def amount_input(cents: int | None) -> str:
    """2000 → '20,00' for form fields."""
    return "" if cents is None else f"{cents // 100},{cents % 100:02d}"


def weekday_short(iso: str | None) -> str:
    return WEEKDAYS[dt.date.fromisoformat(iso).weekday()][:2] if iso else ""


def valid_iso_date(text: str | None) -> bool:
    try:
        dt.date.fromisoformat(text or "")
        return True
    except ValueError:
        return False


def safe_next(url: str | None, fallback: str) -> str:
    """Only allow redirects to local paths."""
    return url if url and url.startswith("/") and not url.startswith("//") else fallback


def date_input(value: str | None) -> str:
    """Value for a date text field: ISO dates become TT.MM.JJJJ, anything else (typed input) stays as is."""
    if valid_iso_date(value):
        y, m, d = value.split("-")
        return f"{d}.{m}.{y}"
    return value or ""


def datetime_de(iso: str | None) -> str:
    """UTC timestamp → local 'TT.MM.JJJJ HH:MM'."""
    if not iso:
        return "–"
    from ..util import parse_utc

    return parse_utc(iso).astimezone().strftime("%d.%m.%Y %H:%M")


def request_period(row) -> str:
    """Period of a request row: '07/2026' or 'Q1/2026 – Teil 1/2'."""
    from ..domain.requests import period_label

    keys = row.keys() if hasattr(row, "keys") else row
    form_type = row["form_type"] if "form_type" in keys else "month"
    part = row["part"] if "part" in keys else None
    parts = row["parts"] if "parts" in keys else None
    seq = row["seq"] if "seq" in keys else None
    return period_label(form_type or "month", row["period"], part, parts, seq)
