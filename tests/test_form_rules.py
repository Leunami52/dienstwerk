"""Form rules (ROADMAP §3.2/§3.3): no form before its time frame has passed, no overlapping time frames per venue."""

import datetime as dt

import pytest

from test_web import web  # noqa: F401  (fixture)

from dienstwerk.domain import catalog, form_rules, repo, requests, services
from dienstwerk.domain.form_rules import Occupied, choose, collide, frame_months
from dienstwerk.domain.requests import RequestError

AFTER_Q1 = dt.date(2026, 4, 5)      # Q1/2026 ended, April running
AFTER_APRIL = dt.date(2026, 5, 3)   # April ended, Q2 still running


@pytest.fixture
def venues(db):
    return catalog.ensure_venue(db, "Eidenberg"), catalog.ensure_venue(db, "Musterort")


def _svc(db, venue, *dates):
    return [services.create_service(db, date=d, venue_id=venue) for d in dates]


def _request(db, ids, *, mode="auto", today, emergency=False):
    """Record the services as requested (paper form), keeping the groups – the cheapest way to occupy a time frame."""
    groups = requests.build_groups(db, ids, mode=mode, include_requested=emergency, today=today)
    for g in groups:
        rid = repo.insert(db, "pay_request", {
            "number": repo.next_number(db, "pay_request"), "payer_id": g.payer_id, "period": g.period,
            "status": "submitted", "submitted_on": today.isoformat(), "origin": "manual",
            "form_type": g.form_type, "part": g.part, "parts": g.parts})
        for s in g.services:
            repo.insert(db, "request_item", {"request_id": rid, "service_id": s["id"], "amount_cents": s["fee_cents"]})
    return groups


def _plan(db, ids, *, mode="auto", today, emergency=False):
    rows = db.execute(f"SELECT * FROM v_service WHERE id IN ({', '.join('?' * len(ids))}) ORDER BY date",
                      ids).fetchall()
    choices = requests.plan(db, rows, mode=mode, emergency=emergency, today=today)
    return [choices[r["id"]] for r in rows]


# ---------------------------------------------------------------- time frames

def test_frame_arithmetic():
    assert frame_months("quarter", "2026-04") == {"2026-04", "2026-05", "2026-06"}
    assert frame_months("month", "2026-02") == {"2026-02"}
    assert frame_months("twoday", "2026-05", ["2026-05-31", "2026-06-01"]) == {"2026-05", "2026-06"}
    assert form_rules.frame_end("month", "2026-02") == dt.date(2026, 2, 28)
    assert form_rules.frame_end("month", "2026-12") == dt.date(2026, 12, 31)
    assert form_rules.frame_end("quarter", "2026-10") == dt.date(2026, 12, 31)
    assert form_rules.available_from("twoday", "2026-06", ["2026-06-12", "2026-06-07"]) == dt.date(2026, 6, 13)


def test_monthly_form_only_after_the_month(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-04-02")
    [c] = _plan(db, ids, today=AFTER_Q1)
    assert c.blocked and c.available_on == dt.date(2026, 5, 1) and "erst ab 01.05.2026" in c.blocked
    [c] = _plan(db, ids, today=dt.date(2026, 4, 30))
    assert c.blocked                                  # last day of the month: still running
    [c] = _plan(db, ids, today=dt.date(2026, 5, 1))
    assert not c.blocked and (c.form_type, c.period) == ("month", "2026-04")
    with pytest.raises(RequestError, match="erst ab 01.05.2026"):
        requests.build_groups(db, ids, today=AFTER_Q1)
    with pytest.raises(RequestError, match="erst ab"):
        requests.mark_manual(db, ids, "2026-04-05", today=AFTER_Q1)   # paper forms follow the same rule
    assert requests.mark_manual(db, ids, "2026-05-02", today=dt.date(2026, 5, 2)) == 1


def test_quarterly_form_only_after_the_quarter(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-04-02")
    [c] = _plan(db, ids, mode="quarter", today=AFTER_APRIL)
    assert c.blocked and c.available_on == dt.date(2026, 7, 1)
    [c] = _plan(db, ids, mode="quarter", today=dt.date(2026, 7, 1))
    assert not c.blocked and c.form_type == "quarter"


def test_auto_mode(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-03-15", "2026-04-02", "2026-05-06")
    q1, april, may = _plan(db, ids, today=AFTER_APRIL)
    assert (q1.form_type, q1.period, q1.blocked) == ("quarter", "2026-01", None)
    assert (april.form_type, april.period, april.blocked) == ("month", "2026-04", None)
    assert may.blocked and may.form_type == "month"


# ---------------------------------------------------------------- overlaps per venue

def test_monthly_form_keeps_the_whole_quarter_monthly_for_that_venue(db, venues):
    a, b = venues
    april = _svc(db, a, "2026-04-02")
    _request(db, april, today=AFTER_APRIL)                       # monthly form for April (venue a)
    rest = _svc(db, a, "2026-05-10", "2026-06-14")
    other = _svc(db, b, "2026-05-10")
    after_q2 = dt.date(2026, 7, 2)
    may, june = _plan(db, rest, today=after_q2)
    assert (may.form_type, june.form_type) == ("month", "month") and not may.blocked and not june.blocked
    [c] = _plan(db, other, today=after_q2)
    assert c.form_type == "quarter" and not c.blocked            # other venue: unaffected
    [c] = _plan(db, rest[:1], mode="quarter", today=after_q2)
    assert c.blocked and "Überschneidung bei Eidenberg" in c.blocked and "Anforderung Nr. 1" in c.blocked
    groups = requests.build_groups(db, rest + other, today=after_q2)
    assert sorted((g.payer_short, g.form_type, g.period) for g in groups) == [
        ("Eidenberg", "month", "2026-05"), ("Eidenberg", "month", "2026-06"), ("Musterort", "quarter", "2026-04")]


def test_second_form_for_the_same_month_or_quarter_is_blocked(db, venues):
    a, _ = venues
    _request(db, _svc(db, a, "2026-04-02"), today=AFTER_APRIL)
    late = _svc(db, a, "2026-04-26")                              # forgotten service of the same month
    [c] = _plan(db, late, today=AFTER_APRIL)
    assert c.blocked and "Monatsformular 04/2026 überschneidet sich" in c.blocked
    _request(db, _svc(db, a, "2026-01-11"), today=AFTER_APRIL)    # quarterly form Q1
    [c] = _plan(db, _svc(db, a, "2026-02-01"), today=AFTER_APRIL)
    assert c.blocked and c.form_type == "quarter"
    [c] = _plan(db, _svc(db, a, "2026-03-01"), mode="month", today=AFTER_APRIL)
    assert c.blocked and "Quartalsformular Q1/2026" in c.blocked


def test_emergency_turns_overlap_into_warning(db, venues):
    a, _ = venues
    ids = _svc(db, a, "2026-01-11")
    _request(db, ids, today=AFTER_Q1)
    groups = requests.build_groups(db, ids, include_requested=True, today=AFTER_Q1)   # replacement for a lost form
    assert len(groups) == 1 and groups[0].warnings and "Anforderung Nr. 1" in groups[0].warnings[0]
    assert not groups[0].problems


def test_voided_requests_occupy_nothing(db, venues):
    a, _ = venues
    _request(db, _svc(db, a, "2026-01-11"), today=AFTER_Q1)
    rid = db.execute("SELECT id FROM pay_request").fetchone()[0]
    requests.void(db, rid)
    [c] = _plan(db, _svc(db, a, "2026-02-01"), today=AFTER_Q1)
    assert not c.blocked and c.form_type == "quarter"


def test_overlap_is_per_venue_not_per_payer(db):
    payer = catalog.create_payer(db, "Pfarre")
    a = catalog.create_venue(db, "Kirche", default_payer_id=payer)
    b = catalog.create_venue(db, "Kapelle", default_payer_id=payer)
    _request(db, _svc(db, a, "2026-04-02"), today=AFTER_APRIL)    # monthly form, only venue a on it
    after_q2 = dt.date(2026, 7, 2)
    [ca] = _plan(db, _svc(db, a, "2026-05-03"), today=after_q2)
    [cb] = _plan(db, _svc(db, b, "2026-05-03"), today=after_q2)
    assert ca.form_type == "month" and cb.form_type == "quarter" and not ca.blocked and not cb.blocked


# ---------------------------------------------------------------- two-day forms (rules only; the form itself is A2)

def _occ(form_type, period, dates, venue="v", number=1):
    return Occupied(f"r{number}", number, "p", form_type, period, None, None, "submitted", venue, "Eidenberg",
                    frame_months(form_type, period, dates), tuple(dates))


def test_collision_matrix():
    q2, may, twoday_may = frame_months("quarter", "2026-04"), frame_months("month", "2026-05"), {"2026-05"}
    assert collide("quarter", q2, "month", may) and collide("month", may, "quarter", q2)
    assert collide("month", may, "twoday", frozenset(twoday_may)) and collide("quarter", q2, "twoday", frozenset(twoday_may))
    assert not collide("twoday", frozenset(twoday_may), "twoday", frozenset(twoday_may))
    assert not collide("month", may, "month", frame_months("month", "2026-06"))
    assert not collide("quarter", q2, "quarter", frame_months("quarter", "2026-07"))


def test_two_day_form_locks_its_month_to_two_day_forms_and_the_quarter_to_monthly():
    occ = {"v": [_occ("twoday", "2026-05", ["2026-05-10"])]}
    today = dt.date(2026, 7, 2)
    c = choose(occ, date="2026-05-24", venue_id="v", today=today)
    assert (c.form_type, c.blocked) == ("twoday", None)
    c = choose(occ, date="2026-06-07", venue_id="v", today=today)
    assert (c.form_type, c.blocked) == ("month", None)
    assert choose(occ, date="2026-05-24", venue_id="v", mode="month", today=today).blocked
    assert choose(occ, date="2026-06-07", venue_id="v", mode="quarter", today=today).blocked
    assert choose(occ, date="2026-05-24", venue_id="other", today=today).form_type == "quarter"


def test_two_day_form_only_after_the_service_day():
    c = choose({}, date="2026-06-12", venue_id="v", mode="twoday", today=dt.date(2026, 6, 12))
    assert c.blocked and c.available_on == dt.date(2026, 6, 13)
    assert not choose({}, date="2026-06-12", venue_id="v", mode="twoday", today=dt.date(2026, 6, 13)).blocked


# ---------------------------------------------------------------- reporting existing overlaps

def test_existing_overlaps_are_reported_but_quarter_parts_are_not(db, venues):
    a, _ = venues
    nine_days = [f"2026-0{m}-{d:02d}" for m, d in [(1, 4), (1, 11), (1, 18), (2, 1), (2, 8), (2, 15), (3, 1), (3, 8), (3, 15)]]
    groups = _request(db, _svc(db, a, *nine_days), today=AFTER_Q1)
    assert [g.parts for g in groups] == [2, 2]
    assert form_rules.overlaps(db) == []
    _request(db, _svc(db, a, "2026-02-22"), mode="month", today=AFTER_Q1, emergency=True)   # Notfall
    found = form_rules.overlaps(db)
    assert len(found) == 2 and all("Eidenberg" in o.text and "Anforderung Nr. 3" in o.text for o in found)


# ---------------------------------------------------------------- web

def test_web_selection_shows_blocked_services_and_overlaps(web):
    from test_web import db_rows, entry, post

    today = dt.date.today()
    entry(web, date=today.isoformat(), note="heute")
    page = web.client.get("/anforderungen/neu").get_data(as_text=True)
    assert "Noch nicht anforderbar" in page and "heute" in page and "erst ab" in page
    assert 'name="service_id"' not in page                                   # nothing selectable
    last_year = today.year - 1
    entry(web, date=f"{last_year}-01-11", note="Jänner")
    entry(web, date=f"{last_year}-01-18", note="später")
    jan, later = [r[0] for r in db_rows(web, "SELECT id FROM service WHERE note IN ('Jänner', 'später') ORDER BY date")]
    post(web, "/anforderungen/manuell", service_id=[jan], form_mode="month", sign_date="1.2.")
    page = web.client.get("/anforderungen/neu").get_data(as_text=True)
    assert "später" in page and "Überschneidung bei Eidenberg" in page          # 2nd form for January: blocked
    page = web.client.get("/anforderungen/neu?notfall=1").get_data(as_text=True)
    assert "Notfall – Überschneidung" in page
    post(web, "/anforderungen/manuell", service_id=[later], notfall="1", sign_date="1.2.")
    page = web.client.get("/uebersicht").get_data(as_text=True)
    assert "Überschneidende Anforderungen" in page
    rid = db_rows(web, "SELECT id FROM pay_request ORDER BY number")[0][0]
    assert "Überschneidung:" in web.client.get(f"/anforderungen/{rid}").get_data(as_text=True)
