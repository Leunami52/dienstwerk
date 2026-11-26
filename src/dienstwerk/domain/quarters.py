"""Calendar quarters: which request form applies, the countdown to the end of the quarter, and reminders.

Services of a quarter that has already ended go on the quarterly form (preferred); services of the
current quarter go on the monthly form. After a quarter ends, its officially paid services (settled
through the form) should be submitted within REMIND_DAYS; afterwards they are overdue.
"""

from __future__ import annotations

import datetime as dt
import sqlite3
from dataclasses import dataclass, field

REMIND_DAYS = 14


def quarter_of(iso: str) -> tuple[int, int]:
    d = dt.date.fromisoformat(iso)
    return d.year, (d.month - 1) // 3 + 1


def quarter_bounds(year: int, quarter: int) -> tuple[dt.date, dt.date]:
    start = dt.date(year, 3 * quarter - 2, 1)
    end = (dt.date(year + 1, 1, 1) if quarter == 4 else dt.date(year, 3 * quarter + 1, 1)) - dt.timedelta(days=1)
    return start, end


def quarter_label(year: int, quarter: int) -> str:
    return f"Q{quarter}/{year}"


def quarter_key(year: int, quarter: int) -> str:
    """'2026-Q1' – used in URLs."""
    return f"{year}-Q{quarter}"


def parse_quarter_key(text: str | None) -> tuple[int, int] | None:
    try:
        year, q = (text or "").split("-Q")
        year_i, q_i = int(year), int(q)
        return (year_i, q_i) if 1 <= q_i <= 4 else None
    except ValueError:
        return None


def first_month(quarter: int) -> int:
    return 3 * quarter - 2


def is_finished(year: int, quarter: int, today: dt.date | None = None) -> bool:
    return quarter_bounds(year, quarter)[1] < (today or dt.date.today())


def form_type_for(iso: str, *, mode: str = "auto", today: dt.date | None = None) -> str:
    """'quarter' or 'month' for a service date. mode: 'auto' (quarter once the quarter has ended), 'month', 'quarter'."""
    if mode in ("month", "quarter"):
        return mode
    return "quarter" if is_finished(*quarter_of(iso), today=today) else "month"


@dataclass
class Reminder:
    year: int
    quarter: int
    end: dt.date
    deadline: dt.date
    count: int = 0
    total: int = 0
    drafts: int = 0              # of those, services already on a (not yet submitted) draft
    overdue: bool = False

    @property
    def label(self) -> str:
        return quarter_label(self.year, self.quarter)

    @property
    def key(self) -> str:
        return quarter_key(self.year, self.quarter)


@dataclass
class QuarterStatus:
    year: int
    quarter: int
    end: dt.date
    days_left: int
    reminders: list[Reminder] = field(default_factory=list)
    current_count: int = 0       # officially paid services of the running quarter, not yet requested
    current_total: int = 0

    @property
    def label(self) -> str:
        return quarter_label(self.year, self.quarter)

    @property
    def deadline(self) -> dt.date:
        """Submission target for the current quarter."""
        return self.end + dt.timedelta(days=REMIND_DAYS)

    @property
    def due(self) -> list[Reminder]:
        return [r for r in self.reminders if not r.overdue]

    @property
    def overdue(self) -> list[Reminder]:
        return [r for r in self.reminders if r.overdue]


def quarter_status(conn: sqlite3.Connection, today: dt.date | None = None) -> QuarterStatus:
    today = today or dt.date.today()
    year, quarter = quarter_of(today.isoformat())
    start, end = quarter_bounds(year, quarter)
    reminders: dict[tuple[int, int], Reminder] = {}
    for r in conn.execute(
        "SELECT date, fee_cents, status FROM v_service WHERE settlement = 'form' AND fee_cents > 0 "
        "AND status IN ('open', 'draft') AND date < ? ORDER BY date", (start.isoformat(),)
    ):
        y, q = quarter_of(r["date"])
        if (y, q) not in reminders:
            q_end = quarter_bounds(y, q)[1]
            deadline = q_end + dt.timedelta(days=REMIND_DAYS)
            reminders[(y, q)] = Reminder(y, q, q_end, deadline, overdue=today > deadline)
        rem = reminders[(y, q)]
        rem.count += 1
        rem.total += r["fee_cents"]
        rem.drafts += r["status"] == "draft"
    current = conn.execute(
        "SELECT COUNT(*), COALESCE(SUM(fee_cents), 0) FROM v_service WHERE settlement = 'form' AND fee_cents > 0 "
        "AND status IN ('open', 'draft') AND date BETWEEN ? AND ?", (start.isoformat(), end.isoformat())).fetchone()
    return QuarterStatus(year, quarter, end, (end - today).days,
                         sorted(reminders.values(), key=lambda r: (r.year, r.quarter)), current[0], current[1])
