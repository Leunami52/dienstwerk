"""Payment requests: grouping services into forms, generating files, lifecycle.

Three official forms exist (DESIGN.md §8.1):
  * monthly form – one per payer × month, one cell per day of the month;
  * quarterly form – one per payer × quarter, up to 8 days (rows); more days → several parts ("Teil 1", …);
  * two-day form – 1–2 services (one row each), only by explicit choice or when a month is locked to it;
    services of a payer and month are paired chronologically; every two-day form gets a running number
    per payer and year ("2T07").
Services of a quarter that has already ended go on quarterly forms automatically (preferred); services of
an ended month of the current quarter on monthly forms. The form type can be overridden. Which form is allowed
at all (time frame passed, no overlap per venue) is decided in `form_rules`.
"""

from __future__ import annotations

import hashlib
import json
import re
import sqlite3
from dataclasses import dataclass, field
from pathlib import Path

from ..forms.xlsx_filler import TEMPLATE_FOR, FormData, FormTemplate, fill, load_template
from ..profile import Profile
from ..util import atomic_write_bytes, fmt_date, today_iso
from . import form_rules, quarters, repo, rules, settings

_UNSAFE = re.compile(r'[/\\:*?"<>|\x00-\x1f]')
QUARTER_ROWS = 8          # rows (days) on the quarterly form "1–8 Tage"
TWODAY_ROWS = 2           # rows (services) on the two-day form
FORM_MODES = {"auto": "automatisch", "month": "Monatsformular", "quarter": "Quartalsformular",
              "twoday": "2-Tage-Formular"}


class RequestError(Exception):
    pass


def seq_label(seq: int | None) -> str:
    return f"2T{seq:02d}" if seq else "2T"


def period_label(form_type: str, period: str, part: int | None = None, parts: int | None = None,
                 seq: int | None = None) -> str:
    """'07/2026' for a month, 'Q1/2026' (+ ' – Teil 1/2') for a quarter, '06/2026 – 2T07' for a two-day form."""
    year, month = int(period[:4]), int(period[5:7])
    if form_type == "twoday":
        return f"{month:02d}/{year} – {seq_label(seq)}" if seq else f"{month:02d}/{year}"
    if form_type == "quarter":
        text = quarters.quarter_label(year, (month - 1) // 3 + 1)
        if parts and parts > 1:
            text += f" – Teil {part}/{parts}"
        return text
    return f"{month:02d}/{year}"


@dataclass
class FormOptions:
    activity: str = ""
    sign_date: str = ""            # ISO date
    payment_method: str = "transfer"

    def to_json(self) -> str:
        return json.dumps({"activity": self.activity, "sign_date": self.sign_date,
                           "payment_method": self.payment_method}, ensure_ascii=False)

    @classmethod
    def from_json(cls, text: str | None) -> FormOptions:
        data = json.loads(text) if text else {}
        return cls(data.get("activity", ""), data.get("sign_date") or today_iso(), data.get("payment_method", "transfer"))


@dataclass
class FormGroup:
    payer_id: str
    payer_short: str
    payer_name: str
    period: str                                  # 'YYYY-MM' (quarter: its first month)
    form_type: str = "month"                     # 'month' | 'quarter' | 'twoday'
    part: int | None = None                      # quarterly form split into several parts
    parts: int | None = None
    seq: int | None = None                       # two-day form: running number per payer and year
    services: list = field(default_factory=list)  # rows with at least "date" and "fee_cents"
    problems: list[str] = field(default_factory=list)
    problem_dates: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)    # overlaps accepted in emergency mode
    advices: list = field(default_factory=list)   # rules.DayLimitAdvice per problem

    @property
    def year(self) -> int:
        return int(self.period[:4])

    @property
    def month(self) -> int:
        return int(self.period[5:7])

    @property
    def quarter(self) -> int:
        return (self.month - 1) // 3 + 1

    @property
    def label(self) -> str:
        if self.form_type == "twoday":
            return f"{' + '.join(fmt_date(d) for d in self.dates)} ({seq_label(self.seq)})"
        return period_label(self.form_type, self.period, self.part, self.parts)

    @property
    def form_label(self) -> str:
        return form_rules.FORM_LABELS[self.form_type]

    @property
    def day_amounts(self) -> dict[int, int]:
        days: dict[int, int] = {}
        for s in self.services:
            day = int(s["date"][8:])
            days[day] = days.get(day, 0) + s["fee_cents"]
        return dict(sorted(days.items()))

    @property
    def dates(self) -> list[str]:
        return sorted({s["date"] for s in self.services})

    @property
    def entries(self) -> list[tuple[str, int]]:
        """Rows, chronological: quarterly form (TT.MM.JJJJ, cents per day); two-day form one row per service."""
        if self.form_type == "twoday":
            ordered = sorted(self.services, key=lambda s: (s["date"], _get(s, "start_time") or ""))
            return [(fmt_date(s["date"]), s["fee_cents"]) for s in ordered]
        return [(fmt_date(d), sum(s["fee_cents"] for s in self.services if s["date"] == d)) for d in self.dates]

    @property
    def total(self) -> int:
        return sum(s["fee_cents"] for s in self.services)


def _get(row, key: str):
    """Value of a service row (sqlite3.Row or dict) that may lack the key."""
    try:
        return row[key]
    except (KeyError, IndexError):
        return None


def next_seq(conn: sqlite3.Connection, payer_id: str, year: int) -> int:
    """Next running number of a payer's two-day forms in a year (voided and deleted ones keep their number)."""
    row = conn.execute("SELECT MAX(seq) FROM pay_request WHERE form_type = 'twoday' AND payer_id = ? "
                       "AND substr(period, 1, 4) = ?", (payer_id, f"{year:04d}")).fetchone()
    return (row[0] or 0) + 1


# ---------------------------------------------------------------- selection & grouping

def selectable(conn: sqlite3.Connection, *, include_requested: bool = False, payer_id: str | None = None,
               year: str | None = None, quarter: tuple[int, int] | None = None) -> list[sqlite3.Row]:
    statuses = ("open", "draft", "requested") if include_requested else ("open",)
    query = (f"SELECT * FROM v_service WHERE fee_cents > 0 AND settlement = 'form' "
             f"AND status IN ({', '.join('?' * len(statuses))})")
    params: list = list(statuses)
    if payer_id:
        query += " AND payer_id = ?"
        params.append(payer_id)
    if year:
        query += " AND substr(date, 1, 4) = ?"
        params.append(year)
    if quarter:
        start, end = quarters.quarter_bounds(*quarter)
        query += " AND date BETWEEN ? AND ?"
        params += [start.isoformat(), end.isoformat()]
    return conn.execute(query + " ORDER BY payer_short, date, start_time, number", params).fetchall()


def plan(conn: sqlite3.Connection, rows: list[sqlite3.Row], *, mode: str = "auto", emergency: bool = False,
         today=None) -> dict[str, form_rules.Choice]:
    """The form each service (by id) goes on – or why it can't be requested (yet)."""
    occ = form_rules.occupancy(conn)
    return {r["id"]: form_rules.choose(occ, date=r["date"], venue_id=r["venue_id"], mode=mode, emergency=emergency,
                                       today=today) for r in rows}


def build_groups(conn: sqlite3.Connection, service_ids: list[str], *, include_requested: bool = False,
                 mode: str = "auto", today=None) -> list[FormGroup]:
    if not service_ids:
        raise RequestError("Bitte mindestens einen Dienst auswählen.")
    if mode not in FORM_MODES:
        raise RequestError(f"Unbekannte Formularart {mode}")
    placeholders = ", ".join("?" * len(service_ids))
    rows = conn.execute(f"SELECT * FROM v_service WHERE id IN ({placeholders}) ORDER BY date, start_time, number",
                        service_ids).fetchall()
    if len(rows) != len(set(service_ids)):
        raise RequestError("Mindestens ein ausgewählter Dienst existiert nicht mehr (gelöscht?).")
    allowed = {"open", "draft", "requested"} if include_requested else {"open"}
    for r in rows:
        if r["fee_cents"] == 0:
            raise RequestError(f"Nr. {r['number']} hat den Betrag 0 € und wird nicht angefordert.")
        if r["settlement"] != "form":
            raise RequestError(f"Nr. {r['number']} wird bar ohne Formular bezahlt und kommt nicht aufs Formular.")
        if r["status"] not in allowed:
            what = {"paid": "bereits bezahlt", "requested": "bereits angefordert", "draft": "bereits in einem Formularentwurf"}
            raise RequestError(f"Nr. {r['number']} ist {what.get(r['status'], r['status'])}."
                               + ("" if r["status"] == "paid" else " (Notfall-Option „auch bereits angeforderte“ verwenden.)"))

    choices = plan(conn, rows, mode=mode, emergency=include_requested, today=today)
    blocked = [f"Nr. {r['number']} ({fmt_date(r['date'])}): {choices[r['id']].blocked}" for r in rows if choices[r["id"]].blocked]
    if blocked:
        raise RequestError(" ".join(blocked))
    collected: dict[tuple[str, str, str], list] = {}
    warnings: dict[tuple[str, str, str], list[str]] = {}
    for r in rows:
        choice = choices[r["id"]]
        key = (r["payer_id"], choice.form_type, choice.period)
        collected.setdefault(key, []).append(r)
        if choice.warning and choice.warning not in warnings.setdefault(key, []):
            warnings[key].append(choice.warning)

    groups: list[FormGroup] = []
    for (payer_id, form_type, period), services in collected.items():
        first = services[0]
        group_warnings = warnings.get((payer_id, form_type, period), [])
        if form_type == "month":
            groups.append(FormGroup(payer_id, first["payer_short"], first["payer_name"], period, "month", services=services,
                                    warnings=list(group_warnings)))
            continue
        if form_type == "twoday":
            ordered = sorted(services, key=lambda s: (s["date"], s["start_time"] or "", s["number"]))
            for i in range(0, len(ordered), TWODAY_ROWS):
                groups.append(FormGroup(payer_id, first["payer_short"], first["payer_name"], period, "twoday",
                                        services=ordered[i:i + TWODAY_ROWS], warnings=list(group_warnings)))
            continue
        dates = sorted({s["date"] for s in services})
        chunks = [dates[i:i + QUARTER_ROWS] for i in range(0, len(dates), QUARTER_ROWS)]
        for i, chunk in enumerate(chunks, 1):
            part_services = [s for s in services if s["date"] in chunk]
            groups.append(FormGroup(payer_id, first["payer_short"], first["payer_name"], period, "quarter",
                                    part=i if len(chunks) > 1 else None, parts=len(chunks) if len(chunks) > 1 else None,
                                    services=part_services, warnings=list(group_warnings)))
    day_limit = int(settings.get(conn, "limit_day_cents"))
    for g in groups:
        for date in g.dates:
            advice = rules.day_limit_advice(conn, date, payer_id=g.payer_id)
            in_group = sum(s["fee_cents"] for s in g.services if s["date"] == date)
            if advice is not None:
                g.problems.append(rules.advice_text(advice))
                g.problem_dates.append(date)
                g.advices.append(advice)
            elif in_group > day_limit:  # pragma: no cover - implied by the advice above
                g.problems.append(f"{fmt_date(date)}: mehr als das Tageslimit.")
                g.problem_dates.append(date)
    groups.sort(key=lambda g: (g.period, g.form_type, g.payer_short, g.part or 0, g.dates))
    seqs: dict[tuple[str, int], int] = {}
    for g in groups:
        if g.form_type == "twoday":
            key = (g.payer_id, g.year)
            seqs[key] = seqs[key] + 1 if key in seqs else next_seq(conn, g.payer_id, g.year)
            g.seq = seqs[key]
    return groups


# ---------------------------------------------------------------- files

def _existing_file_names(conn: sqlite3.Connection) -> set[str]:
    return {r[0] for r in conn.execute("SELECT file_name FROM pay_request WHERE file_name IS NOT NULL")}


def file_name(conn: sqlite3.Connection, profile: Profile, group: FormGroup, data_dir: Path,
              reserved: set[str] | None = None) -> str:
    """Relative path like 'requests/2026/Muster_Eidenberg_2026_Jul.xlsx', '…_2026_Q1_Teil1.xlsx' or
    '…_12.06.2026_2T07.xlsx', unique."""
    abbr = list(settings.get(conn, "form.month_abbr"))
    if group.form_type == "quarter":
        mon = month = f"Q{group.quarter}"
    else:
        mon, month = abbr[group.month - 1], f"{group.month:02d}"
    dates = [fmt_date(d) for d in group.dates]
    key = "form.filename_twoday" if group.form_type == "twoday" else "form.filename_pattern"
    name = str(settings.get(conn, key)).format(
        surname=profile.surname, given_name=profile.given_name, payer_short=group.payer_short, year=group.year,
        mon=mon, month=month, dates="+".join(dates), date1=dates[0] if dates else "",
        date2=dates[1] if len(dates) > 1 else "", seq=seq_label(group.seq))
    name = _UNSAFE.sub("-", name).strip() or "Anforderung.xlsx"
    stem, suffix = (name[:-5], ".xlsx") if name.lower().endswith(".xlsx") else (name, ".xlsx")
    if group.parts and group.parts > 1:
        stem += f"_Teil{group.part}"
    taken = _existing_file_names(conn) | (reserved or set())
    candidate, n = f"requests/{group.year}/{stem}{suffix}", 1
    while candidate in taken or (data_dir / candidate).exists():
        n += 1
        candidate = f"requests/{group.year}/{stem}_{n}{suffix}"
    return candidate


def form_data(conn: sqlite3.Connection, profile: Profile, group: FormGroup, options: FormOptions) -> FormData:
    common = dict(
        name=profile.form_name, svnr=profile.svnr, birth_date=profile.birth_date, address=profile.address,
        activity=options.activity, payment_method=options.payment_method, iban=profile.iban, bic=profile.bic,
        sign_date=fmt_date(options.sign_date), signature=profile.signature,
    )
    if group.form_type in ("quarter", "twoday"):
        return FormData(**common, entries=group.entries)
    names = list(settings.get(conn, "form.month_names"))
    return FormData(**common, month_name=names[group.month - 1], year=group.year, day_amounts=group.day_amounts)


class _Templates(dict):
    """Loads (and verifies) each official template once, on demand."""

    def __missing__(self, key: str) -> FormTemplate:
        self[key] = load_template(key)
        return self[key]


@dataclass
class Created:
    request_id: str
    number: int
    file_name: str
    group: FormGroup


def create_requests(conn: sqlite3.Connection, groups: list[FormGroup], *, profile: Profile, options: FormOptions,
                    data_dir: Path, templates: dict[str, FormTemplate] | None = None) -> list[Created]:
    """Generate one form per group, write the files, and record the requests as drafts.

    `templates` maps template ids to loaded templates (loaded on demand otherwise).
    Runs inside the caller's transaction; on any error the files written so far are removed again.
    """
    if any(g.problems for g in groups):
        raise RequestError("Zuerst das Tageslimit klären (siehe Hinweise).")
    loaded = _Templates(templates or {})
    written: list[Path] = []
    reserved: set[str] = set()
    created = []
    try:
        for g in groups:
            template = loaded[TEMPLATE_FOR[g.form_type]]
            rel = file_name(conn, profile, g, data_dir, reserved)
            reserved.add(rel)
            content = fill(template, form_data(conn, profile, g, options))
            atomic_write_bytes(data_dir / rel, content)
            written.append(data_dir / rel)
            number = repo.next_number(conn, "pay_request")
            request_id = repo.insert(conn, "pay_request", {
                "number": number, "payer_id": g.payer_id, "period": g.period, "status": "draft",
                "origin": "generated", "file_name": rel, "file_sha256": hashlib.sha256(content).hexdigest(),
                "template_id": template.id, "form_json": options.to_json(),
                "form_type": g.form_type, "part": g.part, "parts": g.parts, "seq": g.seq,
            })
            for s in g.services:
                repo.insert(conn, "request_item", {"request_id": request_id, "service_id": s["id"], "amount_cents": s["fee_cents"]})
            created.append(Created(request_id, number, rel, g))
    except BaseException:
        for path in written:
            path.unlink(missing_ok=True)
        raise
    return created


def regenerate(conn: sqlite3.Connection, request_id: str, *, profile: Profile, data_dir: Path,
               options: FormOptions | None = None, templates: dict[str, FormTemplate] | None = None) -> str:
    """(Re)create the file of an existing request from its stored amounts, e.g. when a copy got lost."""
    req = load(conn, request_id)
    items = [{"date": r["date"], "start_time": r["start_time"], "fee_cents": r["amount_cents"]} for r in conn.execute(
        "SELECT s.date, s.start_time, i.amount_cents FROM request_item i JOIN service s ON s.id = i.service_id "
        "WHERE i.request_id = ? ORDER BY s.date, s.start_time", (request_id,))]
    options = options or FormOptions.from_json(req["form_json"])
    payer = conn.execute("SELECT short_name, name FROM payer WHERE id = ?", (req["payer_id"],)).fetchone()
    group = FormGroup(req["payer_id"], payer["short_name"], payer["name"], req["period"], req["form_type"],
                      req["part"], req["parts"], req["seq"], services=items)
    template = _Templates(templates or {})[req["template_id"] or TEMPLATE_FOR[req["form_type"]]]
    rel = req["file_name"] or file_name(conn, profile, group, data_dir)
    content = fill(template, form_data(conn, profile, group, options))
    atomic_write_bytes(data_dir / rel, content)
    repo.update(conn, "pay_request", request_id, {
        "file_name": rel, "file_sha256": hashlib.sha256(content).hexdigest(), "template_id": template.id,
        "form_json": options.to_json(),
    })
    return rel


# ---------------------------------------------------------------- lifecycle

def load(conn: sqlite3.Connection, request_id: str) -> sqlite3.Row:
    row = conn.execute("SELECT * FROM pay_request WHERE id = ? AND deleted_at IS NULL", (request_id,)).fetchone()
    if row is None:
        raise RequestError("Diese Anforderung gibt es nicht.")
    return row


def submit(conn: sqlite3.Connection, request_id: str, date: str) -> None:
    req = load(conn, request_id)
    if req["status"] == "void":
        raise RequestError("Eine verworfene Anforderung kann nicht eingereicht werden.")
    repo.update(conn, "pay_request", request_id, {"status": "submitted", "submitted_on": date})


def unsubmit(conn: sqlite3.Connection, request_id: str) -> None:
    load(conn, request_id)
    repo.update(conn, "pay_request", request_id, {"status": "draft", "submitted_on": None})


def void(conn: sqlite3.Connection, request_id: str) -> None:
    load(conn, request_id)
    repo.update(conn, "pay_request", request_id, {"status": "void"})


def mark_manual(conn: sqlite3.Connection, service_ids: list[str], date: str, *, include_requested: bool = False,
                mode: str = "auto", today=None) -> int:
    """Record services as requested on paper filled out by hand (no file). Returns the number of requests."""
    groups = build_groups(conn, service_ids, include_requested=include_requested, mode=mode, today=today)
    for g in groups:
        request_id = repo.insert(conn, "pay_request", {
            "number": repo.next_number(conn, "pay_request"), "payer_id": g.payer_id, "period": g.period,
            "status": "submitted", "submitted_on": date, "origin": "manual",
            "form_type": g.form_type, "part": g.part, "parts": g.parts, "seq": g.seq,
        })
        for s in g.services:
            repo.insert(conn, "request_item", {"request_id": request_id, "service_id": s["id"], "amount_cents": s["fee_cents"]})
    return len(groups)
