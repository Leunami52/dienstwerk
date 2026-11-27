from dienstwerk.domain import catalog, repo, services
from dienstwerk.domain.rules import DayService, advice_text, day_limit_advice


def _setup(db):
    venue = catalog.ensure_venue(db, "Eidenberg")
    return venue


def test_within_limit_gives_no_advice(db):
    venue = _setup(db)
    services.create_service(db, date="2025-04-20", venue_id=venue)
    assert day_limit_advice(db, "2025-04-20") is None


def test_osternacht_is_recommended_for_saturday(db):
    venue = _setup(db)
    services.create_service(db, date="2025-04-20", venue_id=venue, start_time="10:00", note="Ostersonntag")
    pending = DayService("pending", None, "05:30", "Eidenberg", "Osternacht", 2000)
    advice = day_limit_advice(db, "2025-04-20", pending=pending)
    assert advice.total == 4000 and advice.shortfall == 1000
    assert advice.recommended.key == "pending"
    assert advice.previous_date == "2025-04-19"
    assert advice.reduced_fee("pending") == 1000
    text = advice_text(advice)
    assert "Samstag, 19.04.2025" in text and "„Osternacht, 05:30“" in text and "10,00 € weniger" in text


def test_existing_osternacht_is_recommended_over_new_service(db):
    venue = _setup(db)
    night = services.create_service(db, date="2025-04-20", venue_id=venue, start_time="21:00", note="Osternacht")
    pending = DayService("pending", None, "10:00", "Eidenberg", "Ostersonntag", 2000)
    advice = day_limit_advice(db, "2025-04-20", pending=pending)
    assert advice.recommended.key == night
    assert [o.key for o in advice.options] == [night, "pending"]


def test_requested_service_cannot_move_and_full_previous_day_blocks(db):
    venue = _setup(db)
    sid = services.create_service(db, date="2025-04-20", venue_id=venue, note="Osternacht")
    payer = db.execute("SELECT default_payer_id FROM venue").fetchone()[0]
    req = repo.insert(db, "pay_request", {"number": 1, "payer_id": payer, "period": "2025-04", "status": "submitted", "origin": "manual"})
    repo.insert(db, "request_item", {"request_id": req, "service_id": sid, "amount_cents": 2000})
    services.create_service(db, date="2025-04-19", venue_id=venue, fee_cents=2000)
    pending = DayService("pending", None, "10:00", "Eidenberg", None, 2000)
    advice = day_limit_advice(db, "2025-04-20", pending=pending)
    assert advice.options == [] and advice.recommended is None  # Saturday already has 20 € + 20 € > 30 €
    assert "nur 30,00 €" in advice_text(advice)


def test_edit_excludes_stored_version(db):
    venue = _setup(db)
    sid = services.create_service(db, date="2025-04-20", venue_id=venue, fee_cents=2000)
    pending = DayService("pending", 1, None, "Eidenberg", None, 2500)
    assert day_limit_advice(db, "2025-04-20", pending=pending, exclude_id=sid) is None
