import stat

from dienstwerk.profile import Profile, iban_valid, load_profile, missing_fields, normalize_iban, profile_path, save_profile, svnr_warnings


def test_iban_checksum():
    assert iban_valid("AT61 1904 3002 3457 3201")
    assert iban_valid("de89370400440532013000")
    assert not iban_valid("AT61 1904 3002 3457 3202")
    assert not iban_valid("hallo")
    assert normalize_iban("at611904300234573201") == "AT61 1904 3002 3457 3201"


def test_svnr_plausibility():
    assert svnr_warnings("1237010180", "01.01.1980") == []
    assert any("Prüfziffer" in w for w in svnr_warnings("1238010180", "01.01.1980"))
    assert any("Geburtsdatum" in w for w in svnr_warnings("1237010180", "02.01.1980"))
    assert any("10 Ziffern" in w for w in svnr_warnings("12345", ""))


def test_missing_fields_and_storage(tmp_path, monkeypatch):
    monkeypatch.setenv("DIENSTWERK_CONFIG_DIR", str(tmp_path))
    p = Profile(surname="Muster", given_name="Maria")
    assert "IBAN" in missing_fields(p) and "IBAN" not in missing_fields(p, "cash")
    save_profile(p)
    assert stat.S_IMODE(profile_path().stat().st_mode) == 0o600
    loaded = load_profile()
    assert loaded.form_name == "Muster Maria" and loaded.signature == "Maria Muster"
