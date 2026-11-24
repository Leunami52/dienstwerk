"""Payment requests: grouping services into forms (one per payer × month), generating files, lifecycle."""

from __future__ import annotations

import hashlib
import json
import re
import sqlite3
from dataclasses import dataclass, field
from pathlib import Path

from ..forms.xlsx_filler import FormData, FormTemplate, fill
from ..profile import Profile
from ..util import atomic_write_bytes, fmt_date, today_iso
from . import repo, rules, settings

_UNSAFE = re.compile(r'[/\\:*?"<>|\x00-\x1f]')


class RequestError(Exception):
    pass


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
    period: str                                  # 'YYYY-MM'
    services: list[sqlite3.Row] = field(default_factory=list)
    problems: list[str] = field(default_factory=list)
    problem_dates: list[str] = field(default_factory=list)
    advices: list = field(default_factory=list)   # rules.DayLimitAdvice per problem

    @property
    def year(self) -> int:
        return int(self.period[:4])

    @property
    def month(self) -> int:
        return int(self.period[5:])

    @property
    def day_amounts(self) -> dict[int, int]:
        days: dict[int, int] = {}
        for s in self.services:
            day = int(s["date"][8:])
            days[day] = days.get(day, 0) + s["fee_cents"]
        return dict(sorted(days.items()))

    @property
    def total(self) -> int:
        return sum(s["fee_cents"] for s in self.services)


# ---------------------------------------------------------------- selection & grouping

def selectable(conn: sqlite3.Connection, *, include_requested: bool = False, payer_id: str | None = None,
               year: str | None = None) -> list[sqlite3.Row]:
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
    return conn.execute(query + " ORDER BY payer_short, date, start_time, number", params).fetchall()


def build_groups(conn: sqlite3.Connection, service_ids: list[str], *, include_requested: bool = False) -> list[FormGroup]:
    if not service_ids:
        raise RequestError("Bitte mindestens einen Dienst auswählen.")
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

    groups: dict[tuple[str, str], FormGroup] = {}
    for r in rows:
        key = (r["payer_id"], r["date"][:7])
        if key not in groups:
            groups[key] = FormGroup(r["payer_id"], r["payer_short"], r["payer_name"], r["date"][:7])
        groups[key].services.append(r)
    day_limit = int(settings.get(conn, "limit_day_cents"))
    for g in groups.values():
        for date in sorted({s["date"] for s in g.services}):
            advice = rules.day_limit_advice(conn, date)
            in_group = sum(s["fee_cents"] for s in g.services if s["date"] == date)
            if advice is not None:
                g.problems.append(rules.advice_text(advice))
                g.problem_dates.append(date)
                g.advices.append(advice)
            elif in_group > day_limit:  # pragma: no cover - implied by the advice above
                g.problems.append(f"{fmt_date(date)}: mehr als das Tageslimit.")
                g.problem_dates.append(date)
    return sorted(groups.values(), key=lambda g: (g.period, g.payer_short))


# ---------------------------------------------------------------- files

def _existing_file_names(conn: sqlite3.Connection) -> set[str]:
    return {r[0] for r in conn.execute("SELECT file_name FROM pay_request WHERE file_name IS NOT NULL")}


def file_name(conn: sqlite3.Connection, profile: Profile, group: FormGroup, data_dir: Path,
              reserved: set[str] | None = None) -> str:
    """Relative path like 'requests/2026/Muster_Eidenberg_2026_Jul.xlsx', unique on disk and in the database."""
    pattern = str(settings.get(conn, "form.filename_pattern"))
    abbr = list(settings.get(conn, "form.month_abbr"))
    name = pattern.format(surname=profile.surname, given_name=profile.given_name, payer_short=group.payer_short,
                          year=group.year, mon=abbr[group.month - 1], month=f"{group.month:02d}")
    name = _UNSAFE.sub("-", name).strip() or "Anforderung.xlsx"
    stem, suffix = (name[:-5], ".xlsx") if name.lower().endswith(".xlsx") else (name, ".xlsx")
    taken = _existing_file_names(conn) | (reserved or set())
    candidate, n = f"requests/{group.year}/{stem}{suffix}", 1
    while candidate in taken or (data_dir / candidate).exists():
        n += 1
        candidate = f"requests/{group.year}/{stem}_{n}{suffix}"
    return candidate


def form_data(conn: sqlite3.Connection, profile: Profile, year: int, month: int, day_amounts: dict[int, int],
              options: FormOptions) -> FormData:
    names = list(settings.get(conn, "form.month_names"))
    return FormData(
        name=profile.form_name, svnr=profile.svnr, birth_date=profile.birth_date, address=profile.address,
        activity=options.activity, month_name=names[month - 1], year=year, day_amounts=day_amounts,
        payment_method=options.payment_method, iban=profile.iban, bic=profile.bic,
        sign_date=fmt_date(options.sign_date), signature=profile.signature,
    )


@dataclass
class Created:
    request_id: str
    number: int
    file_name: str
    group: FormGroup


def create_requests(conn: sqlite3.Connection, groups: list[FormGroup], *, template: FormTemplate, profile: Profile,
                    options: FormOptions, data_dir: Path) -> list[Created]:
    """Generate one form per group, write the files, and record the requests as drafts.

    Runs inside the caller's transaction; on any error the files written so far are removed again.
    """
    if any(g.problems for g in groups):
        raise RequestError("Zuerst das Tageslimit klären (siehe Hinweise).")
    written: list[Path] = []
    reserved: set[str] = set()
    created = []
    try:
        for g in groups:
            rel = file_name(conn, profile, g, data_dir, reserved)
            reserved.add(rel)
            content = fill(template, form_data(conn, profile, g.year, g.month, g.day_amounts, options))
            atomic_write_bytes(data_dir / rel, content)
            written.append(data_dir / rel)
            number = repo.next_number(conn, "pay_request")
            request_id = repo.insert(conn, "pay_request", {
                "number": number, "payer_id": g.payer_id, "period": g.period, "status": "draft",
                "origin": "generated", "file_name": rel, "file_sha256": hashlib.sha256(content).hexdigest(),
                "template_id": template.id, "form_json": options.to_json(),
            })
            for s in g.services:
                repo.insert(conn, "request_item", {"request_id": request_id, "service_id": s["id"], "amount_cents": s["fee_cents"]})
            created.append(Created(request_id, number, rel, g))
    except BaseException:
        for path in written:
            path.unlink(missing_ok=True)
        raise
    return created


def regenerate(conn: sqlite3.Connection, request_id: str, *, template: FormTemplate, profile: Profile,
               data_dir: Path, options: FormOptions | None = None) -> str:
    """(Re)create the file of an existing request from its stored amounts, e.g. when a copy got lost."""
    req = load(conn, request_id)
    items = conn.execute(
        "SELECT s.date, i.amount_cents FROM request_item i JOIN service s ON s.id = i.service_id WHERE i.request_id = ?",
        (request_id,)).fetchall()
    days: dict[int, int] = {}
    for it in items:
        days[int(it["date"][8:])] = days.get(int(it["date"][8:]), 0) + it["amount_cents"]
    options = options or FormOptions.from_json(req["form_json"])
    payer = conn.execute("SELECT short_name, name FROM payer WHERE id = ?", (req["payer_id"],)).fetchone()
    rel = req["file_name"]
    if not rel:
        group = FormGroup(req["payer_id"], payer["short_name"], payer["name"], req["period"])
        rel = file_name(conn, profile, group, data_dir)
    content = fill(template, form_data(conn, profile, int(req["period"][:4]), int(req["period"][5:]), days, options))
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


def mark_manual(conn: sqlite3.Connection, service_ids: list[str], date: str, *, include_requested: bool = False) -> int:
    """Record services as requested on paper filled out by hand (no file). Returns the number of requests."""
    groups = build_groups(conn, service_ids, include_requested=include_requested)
    for g in groups:
        request_id = repo.insert(conn, "pay_request", {
            "number": repo.next_number(conn, "pay_request"), "payer_id": g.payer_id, "period": g.period,
            "status": "submitted", "submitted_on": date, "origin": "manual",
        })
        for s in g.services:
            repo.insert(conn, "request_item", {"request_id": request_id, "service_id": s["id"], "amount_cents": s["fee_cents"]})
    return len(groups)
