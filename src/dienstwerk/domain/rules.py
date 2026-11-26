"""Legal limits and consistency checks."""

from __future__ import annotations

import datetime as dt
import sqlite3
from dataclasses import dataclass, field

from ..util import fmt_cents, fmt_date
from . import settings

SETTLEMENT_LABELS = {"form": "über Formular", "cash": "bar, ohne Formular"}
# Payments that count towards the yearly limit: all except those covering only cash-settled services.
LIMITED_PAYMENT_SQL = (
    "(EXISTS (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL AND s.settlement = 'form')"
    " OR NOT EXISTS (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL))"
)

WEEKDAYS = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"]
_NIGHT_WORDS = ("nacht", "vigil", "mette")


def weekday_name(iso: str) -> str:
    return WEEKDAYS[dt.date.fromisoformat(iso).weekday()]


def previous_day(iso: str) -> str:
    return (dt.date.fromisoformat(iso) - dt.timedelta(days=1)).isoformat()


def day_label(iso: str) -> str:
    """'2025-04-20' → 'Sonntag, 20.04.2025'."""
    return f"{weekday_name(iso)}, {fmt_date(iso)}"


# ---------------------------------------------------------------- daily limit

@dataclass
class DayService:
    key: str                 # service id, or "pending" for a service not saved yet
    number: int | None
    start_time: str | None
    venue: str
    note: str | None
    fee_cents: int
    status: str = "open"
    settlement: str = "form"
    payer_id: str | None = None

    @property
    def label(self) -> str:
        text = self.note or self.venue
        if self.start_time:
            text += f", {self.start_time}"
        return text

    @property
    def movable(self) -> bool:
        """Only services not yet requested/paid may change their date."""
        return self.status == "open" and self.fee_cents > 0


def is_night_service(s: DayService) -> bool:
    """Osternacht, Christmette, vigils, very early services – the natural candidates for the previous day."""
    note = (s.note or "").lower()
    return any(word in note for word in _NIGHT_WORDS) or (s.start_time is not None and s.start_time < "07:00")


@dataclass
class DayLimitAdvice:
    date: str
    limit: int
    services: list[DayService]
    previous_total: int
    recommended: DayService | None
    options: list[DayService] = field(default_factory=list)  # services that can move to the previous day
    payer_id: str | None = None        # set when limits apply per payer
    payer: str | None = None           # short name, for texts

    @property
    def total(self) -> int:
        return sum(s.fee_cents for s in self.services)

    @property
    def shortfall(self) -> int:
        return self.total - self.limit

    @property
    def previous_date(self) -> str:
        return previous_day(self.date)

    def reduced_fee(self, key: str = "pending") -> int:
        """Fee that service `key` gets if it stays on this day (the day is capped at the limit)."""
        own = next(s.fee_cents for s in self.services if s.key == key)
        return max(0, self.limit - (self.total - own))


def day_limit_advice(
    conn: sqlite3.Connection,
    date: str,
    *,
    pending: DayService | None = None,
    exclude_id: str | None = None,
    payer_id: str | None = None,
) -> DayLimitAdvice | None:
    """None if the day is within the limit; otherwise what can be done about it.

    `pending` is a service about to be saved; `exclude_id` the stored version of a service being edited.
    Only services settled through the form count – cash paid without the form has no limit.
    With per-payer limits (setting `limit_scope`), only services of the same payer count; the payer comes
    from `pending` or `payer_id`.
    """
    if pending is not None and pending.settlement != "form":
        return None
    limit = int(settings.get(conn, "limit_day_cents"))
    per_payer = limit_per_payer(conn)
    payer_id = (pending.payer_id if pending is not None and pending.payer_id else payer_id) if per_payer else None
    payer_sql, payer_params = (" AND payer_id = ?", (payer_id,)) if payer_id else ("", ())
    services = [
        DayService(r["id"], r["number"], r["start_time"], r["venue_name"], r["note"], r["fee_cents"], r["status"],
                   r["settlement"], r["payer_id"])
        for r in conn.execute(
            "SELECT * FROM v_service WHERE date = ? AND settlement = 'form'" + payer_sql +
            " ORDER BY start_time IS NULL, start_time, number", (date, *payer_params)
        )
        if r["id"] != exclude_id
    ]
    if pending is not None:
        services.append(pending)
    if sum(s.fee_cents for s in services) <= limit:
        return None
    previous_total = conn.execute(
        "SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE deleted_at IS NULL AND settlement = 'form' "
        "AND date = ? AND id IS NOT ?" + payer_sql,
        (previous_day(date), exclude_id, *payer_params),
    ).fetchone()[0]
    options = [s for s in services if s.movable and previous_total + s.fee_cents <= limit]
    recommended = (
        next((s for s in options if is_night_service(s)), None)
        or next((s for s in options if s.key == "pending"), None)
        or (options[0] if options else None)
    )
    if recommended is not None:
        options.remove(recommended)
        options.insert(0, recommended)
    payer_short = None
    if payer_id:
        row = conn.execute("SELECT short_name FROM payer WHERE id = ?", (payer_id,)).fetchone()
        payer_short = row[0] if row else None
    return DayLimitAdvice(date, limit, services, previous_total, recommended, options, payer_id, payer_short)


def advice_text(a: DayLimitAdvice) -> str:
    who = f" ({a.payer})" if a.payer else ""
    per = "pro Tag und Zahler" if a.payer else "pro Tag"
    text = (f"{day_label(a.date)}{who}: zusammen {fmt_cents(a.total)} – {per} sind höchstens "
            f"{fmt_cents(a.limit)} erlaubt.")
    if a.recommended is not None:
        number = f" (Nr. {a.recommended.number})" if a.recommended.number else ""
        text += (f" Vorschlag: „{a.recommended.label}“{number} auf den Vortag ({day_label(a.previous_date)}) "
                 f"verschieben. Sonst gibt es für diesen Tag nur {fmt_cents(a.limit)} ({fmt_cents(a.shortfall)} weniger).")
    else:
        text += f" Für diesen Tag gibt es nur {fmt_cents(a.limit)} ({fmt_cents(a.shortfall)} weniger)."
    return text


def limit_per_payer(conn: sqlite3.Connection) -> bool:
    """Whether the daily/yearly limits apply per payer (default) or to all payers together."""
    return settings.get(conn, "limit_scope") != "total"


def day_totals_over_limit(conn: sqlite3.Connection) -> list[tuple[str, str | None, int]]:
    """(date, payer id or None, total) of days whose form-settled fees exceed the daily limit."""
    limit = int(settings.get(conn, "limit_day_cents"))
    if limit_per_payer(conn):
        rows = conn.execute(
            "SELECT date, payer_id, SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' "
            "GROUP BY date, payer_id HAVING SUM(fee_cents) > ? ORDER BY date", (limit,))
        return [(r[0], r[1], r[2]) for r in rows]
    rows = conn.execute(
        "SELECT date, SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' "
        "GROUP BY date HAVING SUM(fee_cents) > ? ORDER BY date", (limit,))
    return [(r[0], None, r[1]) for r in rows]


def year_limit_usage(conn: sqlite3.Connection) -> list[dict]:
    """Yearly-limit usage per year – and per payer when limits apply per payer.

    Each entry: year, payer_id, payer (short name or None), by_service_date, by_payment_date, used (the larger).
    Only form-settled services count (cash without the form has no limit).
    """
    if not limit_per_payer(conn):
        return [dict(year=y, payer_id=None, payer=None, used=max(t.values()), **t) for y, t in year_totals(conn).items()]
    usage: dict[tuple[str, str], dict] = {}
    for year, pid, short, total in conn.execute(
        "SELECT substr(s.date, 1, 4), s.payer_id, p.short_name, SUM(s.fee_cents) FROM service s "
        "JOIN payer p ON p.id = s.payer_id WHERE s.deleted_at IS NULL AND s.settlement = 'form' GROUP BY 1, 2"
    ):
        usage[(year, pid)] = {"year": year, "payer_id": pid, "payer": short, "by_service_date": total, "by_payment_date": 0}
    for year, pid, short, total in conn.execute(
        "SELECT substr(pm.received_on, 1, 4), s.payer_id, p.short_name, SUM(s.fee_cents) FROM service s "
        "JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL JOIN payer p ON p.id = s.payer_id "
        "WHERE s.deleted_at IS NULL AND s.settlement = 'form' AND pm.received_on IS NOT NULL GROUP BY 1, 2"
    ):
        usage.setdefault((year, pid), {"year": year, "payer_id": pid, "payer": short, "by_service_date": 0})["by_payment_date"] = total
    out = [dict(u, used=max(u["by_service_date"], u.get("by_payment_date", 0))) for u in usage.values()]
    return sorted(out, key=lambda u: (u["year"], u["payer"] or ""))


def year_used_for(conn: sqlite3.Connection, year: str, payer_id: str | None, exclude_id: str | None = None) -> int:
    """Form-settled fees of `year` (for the payer when limits apply per payer), excluding one service."""
    query = ("SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE deleted_at IS NULL AND settlement = 'form' "
             "AND substr(date, 1, 4) = ? AND id IS NOT ?")
    params: list = [year, exclude_id]
    if limit_per_payer(conn) and payer_id:
        query += " AND payer_id = ?"
        params.append(payer_id)
    return conn.execute(query, params).fetchone()[0]


def year_totals(conn: sqlite3.Connection) -> dict[str, dict[str, int]]:
    """Per calendar year, limit-relevant only (no cash without form): fees by service date, received by payment date."""
    out: dict[str, dict[str, int]] = {}
    for year, total in conn.execute(
        "SELECT substr(date, 1, 4), SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' GROUP BY 1"
    ):
        out.setdefault(year, {"by_service_date": 0, "by_payment_date": 0})["by_service_date"] = total
    for year, total in conn.execute(
        "SELECT substr(received_on, 1, 4), SUM(amount_cents) FROM payment pm "
        f"WHERE deleted_at IS NULL AND received_on IS NOT NULL AND {LIMITED_PAYMENT_SQL} GROUP BY 1"
    ):
        out.setdefault(year, {"by_service_date": 0, "by_payment_date": 0})["by_payment_date"] = total
    return dict(sorted(out.items()))


def payment_mismatches(conn: sqlite3.Connection) -> list[sqlite3.Row]:
    """Payments whose amount differs from the summed fees of their services."""
    return conn.execute(
        "SELECT pm.id, pm.received_on, pm.amount_cents, COALESCE(SUM(s.fee_cents), 0) AS expected_cents "
        "FROM payment pm LEFT JOIN service s ON s.payment_id = pm.id AND s.deleted_at IS NULL "
        "WHERE pm.deleted_at IS NULL GROUP BY pm.id HAVING pm.amount_cents <> expected_cents "
        "ORDER BY pm.received_on"
    ).fetchall()


def number_gaps(conn: sqlite3.Connection) -> list[tuple[int, int]]:
    """Missing ranges in the running service numbers, e.g. [(4, 4), (7, 9)]."""
    numbers = [r[0] for r in conn.execute("SELECT number FROM service ORDER BY number")]
    gaps, expected = [], 1
    for n in numbers:
        if n > expected:
            gaps.append((expected, n - 1))
        expected = n + 1
    return gaps
