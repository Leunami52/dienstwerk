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
