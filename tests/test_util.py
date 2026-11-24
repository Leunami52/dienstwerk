import pytest

from dienstbuch.util import fmt_cents, parse_amount_cents, parse_date, parse_flag_or_date, parse_time


@pytest.mark.parametrize("text, expected", [
    ("06.01.2025", "2025-01-06"), ("6.1.2025", "2025-01-06"), ("2025-01-06", "2025-01-06"), (" 29.02.2024 ", "2024-02-29"),
])
def test_parse_date(text, expected):
    assert parse_date(text) == expected


@pytest.mark.parametrize("text", ["31.02.2025", "06.01.25", "6/1/2025", "", "gestern"])
def test_parse_date_rejects(text):
    with pytest.raises(ValueError):
        parse_date(text)


@pytest.mark.parametrize("text, expected", [("9:30", "09:30"), ("09:30", "09:30"), ("9.30", "09:30"), ("18:00", "18:00")])
def test_parse_time(text, expected):
    assert parse_time(text) == expected


@pytest.mark.parametrize("text", ["24:00", "9:60", "930", "9 Uhr"])
def test_parse_time_rejects(text):
    with pytest.raises(ValueError):
        parse_time(text)


@pytest.mark.parametrize("text, cents", [
    ("20", 2000), ("20,00", 2000), ("20.00", 2000), ("20,-", 2000), ("€ 25", 2500), ("25 €", 2500),
    ("0", 0), ("1.000,50", 100050), ("12,5", 1250),
])
def test_parse_amount(text, cents):
    assert parse_amount_cents(text) == cents


@pytest.mark.parametrize("text", ["-5", "20,001", "zwanzig", "NaN"])
def test_parse_amount_rejects(text):
    with pytest.raises(ValueError):
        parse_amount_cents(text)


@pytest.mark.parametrize("text, expected", [
    ("", (False, None)), ("nein", (False, None)), ("0", (False, None)),
    ("x", (True, None)), ("Ja", (True, None)), ("12.02.2025", (True, "2025-02-12")),
])
def test_parse_flag_or_date(text, expected):
    assert parse_flag_or_date(text) == expected


def test_fmt_cents():
    assert fmt_cents(2000) == "20,00 €"
    assert fmt_cents(100050) == "1.000,50 €"
