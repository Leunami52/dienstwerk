import pytest

from dienstbuch.cli import main

from test_import import GUIDE_EXAMPLE, write


@pytest.fixture
def cli_env(tmp_path, monkeypatch):
    monkeypatch.setenv("DIENSTBUCH_CONFIG_DIR", str(tmp_path / "config"))
    monkeypatch.setenv("DIENSTBUCH_STATE_DIR", str(tmp_path / "state"))
    return tmp_path


def test_end_to_end(cli_env, capsys):
    data = cli_env / "Sync" / "Dienstbuch"
    assert main(["init", str(data)]) == 1  # nothing there, --new missing
    assert main(["init", str(data), "--new", "--device-name", "laptop"]) == 0

    csv = write(cli_env, "services.csv", GUIDE_EXAMPLE)
    assert main(["import", str(csv)]) == 2  # unknown venues
    assert main(["import", str(csv), "--auto-venues", "--dry-run"]) == 0
    capsys.readouterr()
    assert main(["list"]) == 0
    assert "0 Dienste" in capsys.readouterr().out

    assert main(["import", str(csv), "--auto-venues"]) == 0
    assert "Importiert: 5 Dienste" in capsys.readouterr().out
    assert list((data / "history" / "pre-import").iterdir())

    assert main(["list", "--status", "offen"]) == 0
    out = capsys.readouterr().out
    assert "Osternacht" in out and "Firmung" not in out

    assert main(["status"]) == 0
    assert "Dienste:          5" in capsys.readouterr().out
    assert main(["doctor"]) == 0
    assert main(["export", "--out", str(cli_env / "out")]) == 0
    assert (cli_env / "out" / "dienstbuch.json").exists()

    assert main(["restore", str(cli_env / "out" / "dienstbuch.json"), str(data)]) == 1  # target not empty
