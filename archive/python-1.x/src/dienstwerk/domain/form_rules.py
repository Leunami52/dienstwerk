"""Which form a service may go on (DESIGN.md §8.5, ROADMAP §3.2/§3.3).

Two rules protect the forms handed in:

* **Not before the time frame has passed** – a monthly form only after its month, a quarterly form only after its
  quarter, a two-day form only once all of its services lie in the past.
* **No overlapping time frames per venue** – every request (not voided) occupies the months it covers, for every
  venue whose services are on it. Two requests of the same venue overlap when they share a month, except that
  two-day forms never collide with each other. Consequences:
    - one monthly form in a quarter → the whole quarter stays on monthly forms for that venue;
    - one two-day form in a month → the rest of that month stays on two-day forms (and no quarterly form).
  The emergency option ("Notfall", e.g. to replace a lost form) turns a collision into a warning.

Parts of one quarterly form ("Teil 1/2", "Teil 2/2") belong together and don't collide with each other.
"""

from __future__ import annotations

import datetime as dt
import sqlite3
from collections import defaultdict
from dataclasses import dataclass

from ..util import fmt_date
from . import quarters

FORM_LABELS = {"month": "Monatsformular", "quarter": "Quartalsformular", "twoday": "2-Tage-Formular"}


# ---------------------------------------------------------------- time frames

def months_in_quarter(year: int, quarter: int) -> frozenset[str]:
    first = quarters.first_month(quarter)
    return frozenset(f"{year}-{m:02d}" for m in range(first, first + 3))


def frame_months(form_type: str, period: str, dates: list[str] = ()) -> frozenset[str]:
    """Months ('YYYY-MM') a request occupies."""
    if form_type == "quarter":
        return months_in_quarter(int(period[:4]), (int(period[5:7]) - 1) // 3 + 1)
    if form_type == "twoday":
        return frozenset(d[:7] for d in dates) or frozenset({period})
    return frozenset({period})


def frame_end(form_type: str, period: str, dates: list[str] = ()) -> dt.date:
    """Last day of the time frame; the form may be filled out from the day after."""
    if form_type == "twoday":
        return dt.date.fromisoformat(max(dates))
    if form_type == "quarter":
        return quarters.quarter_bounds(int(period[:4]), (int(period[5:7]) - 1) // 3 + 1)[1]
    year, month = int(period[:4]), int(period[5:7])
    return (dt.date(year + (month == 12), month % 12 + 1, 1)) - dt.timedelta(days=1)


def available_from(form_type: str, period: str, dates: list[str] = ()) -> dt.date:
    return frame_end(form_type, period, dates) + dt.timedelta(days=1)


def frame_label(form_type: str, period: str, dates: list[str] = ()) -> str:
    if form_type == "quarter":
        return quarters.quarter_label(int(period[:4]), (int(period[5:7]) - 1) // 3 + 1)
    if form_type == "twoday":
        return " + ".join(fmt_date(d) for d in sorted(set(dates)))
    return f"{period[5:7]}/{period[:4]}"


def collide(type_a: str, months_a: frozenset[str], type_b: str, months_b: frozenset[str]) -> bool:
    return bool(months_a & months_b) and not (type_a == type_b == "twoday")


# ---------------------------------------------------------------- existing requests

@dataclass(frozen=True)
class Occupied:
    """One existing request, seen from one of its venues."""
    request_id: str
    number: int
    payer_id: str
    form_type: str
    period: str
    part: int | None
    parts: int | None
    status: str
    venue_id: str
    venue_name: str
    months: frozenset[str]
    dates: tuple[str, ...]

    @property
    def label(self) -> str:
        text = f"Anforderung Nr. {self.number} ({FORM_LABELS.get(self.form_type, self.form_type)} "
        text += frame_label(self.form_type, self.period, list(self.dates))
        if self.parts and self.parts > 1:
            text += f", Teil {self.part}/{self.parts}"
        return text + ")"

    def same_form_as(self, other: Occupied) -> bool:
        """Two parts of one quarterly form."""
        return (self.form_type == other.form_type == "quarter" and self.payer_id == other.payer_id
                and self.period == other.period and bool(self.parts) and self.parts == other.parts
                and self.part != other.part)


def occupancy(conn: sqlite3.Connection, *, exclude: set[str] = frozenset()) -> dict[str, list[Occupied]]:
    """Existing (not voided) requests per venue id."""
    rows = conn.execute(
        "SELECT r.id, r.number, r.payer_id, r.form_type, r.period, r.part, r.parts, r.status, s.venue_id, "
        "       v.name AS venue_name, group_concat(s.date) AS dates "
        "FROM pay_request r JOIN request_item i ON i.request_id = r.id JOIN service s ON s.id = i.service_id "
        "JOIN venue v ON v.id = s.venue_id "
        "WHERE r.deleted_at IS NULL AND r.status != 'void' "
        "GROUP BY r.id, s.venue_id ORDER BY r.number").fetchall()
    result: dict[str, list[Occupied]] = defaultdict(list)
    for r in rows:
        if r["id"] in exclude:
            continue
        dates = sorted(set(r["dates"].split(",")))
        result[r["venue_id"]].append(Occupied(
            r["id"], r["number"], r["payer_id"], r["form_type"], r["period"], r["part"], r["parts"], r["status"],
            r["venue_id"], r["venue_name"], frame_months(r["form_type"], r["period"], dates), tuple(dates)))
    return result


def colliding(occ: dict[str, list[Occupied]], venue_id: str, form_type: str, months: frozenset[str]) -> list[Occupied]:
    return [o for o in occ.get(venue_id, []) if collide(form_type, months, o.form_type, o.months)]


# ---------------------------------------------------------------- choosing the form for a service

@dataclass(frozen=True)
class Choice:
    form_type: str                       # 'month' | 'quarter' | 'twoday'
    period: str                          # 'YYYY-MM' (quarter: its first month)
    blocked: str | None = None           # reason the service can't be requested (now)
    warning: str | None = None           # collision accepted in emergency mode
    available_on: dt.date | None = None  # set when blocked only because the time frame hasn't passed yet

    @property
    def form_label(self) -> str:
        return FORM_LABELS[self.form_type]


def _period(form_type: str, date: str) -> str:
    if form_type == "quarter":
        year, q = quarters.quarter_of(date)
        return f"{year}-{quarters.first_month(q):02d}"
    return date[:7]


def _locked_type(occ: dict[str, list[Occupied]], venue_id: str, date: str) -> str | None:
    """A form type forced by existing requests of the venue: two-day forms in the month, monthly forms in the quarter."""
    month = date[:7]
    year, q = quarters.quarter_of(date)
    q_months = months_in_quarter(year, q)
    existing = occ.get(venue_id, [])
    if any(o.form_type == "twoday" and month in o.months for o in existing):
        return "twoday"
    if any(o.form_type in ("month", "twoday") and o.months & q_months for o in existing):
        return "month"
    return None


def choose(occ: dict[str, list[Occupied]], *, date: str, venue_id: str, mode: str = "auto",
           emergency: bool = False, today: dt.date | None = None) -> Choice:
    """The form a service of this date and venue goes on.

    mode 'auto': an ended quarter → quarterly form, unless the venue is locked to monthly or two-day forms there;
    an ended month of the running quarter → monthly form. mode 'month' / 'quarter' / 'twoday' forces the type.
    """
    today = today or dt.date.today()
    if mode == "auto":
        locked = _locked_type(occ, venue_id, date)
        if locked:
            form_type = locked
        elif quarters.is_finished(*quarters.quarter_of(date), today=today):
            form_type = "quarter"
        else:
            form_type = "month"
    else:
        form_type = mode
    period = _period(form_type, date)
    dates = [date] if form_type == "twoday" else []
    start = available_from(form_type, period, dates)
    if start > today:
        what = {"month": "der Monat", "quarter": "das Quartal", "twoday": "der Diensttag"}[form_type]
        return Choice(form_type, period, available_on=start,
                      blocked=f"{FORM_LABELS[form_type]} erst ab {fmt_date(start.isoformat())} – {what} ist noch nicht vorbei.")
    hits = colliding(occ, venue_id, form_type, frame_months(form_type, period, dates))
    if hits:
        text = (f"Überschneidung bei {hits[0].venue_name}: {FORM_LABELS[form_type]} {frame_label(form_type, period, dates)}"
                f" überschneidet sich mit " + ", ".join(h.label for h in hits) + ".")
        if emergency:
            return Choice(form_type, period, warning=text)
        return Choice(form_type, period, blocked=text + " Für einen Ersatz die Notfall-Option verwenden oder die alte "
                                                         "Anforderung verwerfen.")
    return Choice(form_type, period)


# ---------------------------------------------------------------- existing collisions (doctor, overview, detail)

@dataclass(frozen=True)
class Overlap:
    venue_name: str
    a: Occupied
    b: Occupied

    @property
    def text(self) -> str:
        return f"{self.venue_name}: {self.a.label} überschneidet sich mit {self.b.label}."


def overlaps(conn: sqlite3.Connection) -> list[Overlap]:
    """Pairs of existing requests whose time frames collide for a venue (e.g. from imported data)."""
    found = []
    for entries in occupancy(conn).values():
        for i, a in enumerate(entries):
            for b in entries[i + 1:]:
                if collide(a.form_type, a.months, b.form_type, b.months) and not a.same_form_as(b):
                    found.append(Overlap(a.venue_name, a, b))
    return found
