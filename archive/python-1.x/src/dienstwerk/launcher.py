"""Desktop launcher (freedesktop.org menu entry + icon) for Linux desktops."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from importlib import resources
from pathlib import Path

from .util import atomic_write_text


def _data_home() -> Path:
    value = os.environ.get("XDG_DATA_HOME")
    return Path(value) if value else Path.home() / ".local" / "share"


def desktop_file() -> Path:
    return _data_home() / "applications" / "dienstwerk.desktop"


def icon_file() -> Path:
    return _data_home() / "icons" / "hicolor" / "scalable" / "apps" / "dienstwerk.svg"


def executable() -> str:
    found = shutil.which("dienstwerk")
    if found:
        return str(Path(found).resolve())
    script = Path(sys.argv[0])
    if script.name == "dienstwerk" and script.exists():
        return str(script.resolve())
    raise RuntimeError("Der Befehl „dienstwerk“ wurde nicht gefunden. Zuerst installieren: uv tool install --editable .")


def _refresh_caches() -> None:
    for cmd in (["update-desktop-database", str(desktop_file().parent)],
                ["gtk-update-icon-cache", "-f", "-t", str(_data_home() / "icons" / "hicolor")]):
        if shutil.which(cmd[0]):
            subprocess.run(cmd, capture_output=True, check=False)


def _legacy_files() -> list[Path]:
    """Launcher files from the time the program was called "Dienstbuch" (≤ 1.1)."""
    return [desktop_file().with_name("dienstbuch.desktop"), icon_file().with_name("dienstbuch.svg")]


def install() -> list[Path]:
    exe = executable()
    for old in _legacy_files():
        old.unlink(missing_ok=True)
    icon = resources.files("dienstwerk.web") / "static" / "icon.svg"
    icon_file().parent.mkdir(parents=True, exist_ok=True)
    atomic_write_text(icon_file(), icon.read_text(encoding="utf-8"))
    atomic_write_text(desktop_file(), "\n".join([
        "[Desktop Entry]",
        "Type=Application",
        "Name=Dienstwerk",
        "GenericName=Kirchendienste",
        "Comment=Kirchendienste, Anforderungen und Zahlungen verwalten",
        f'Exec="{exe}" serve',
        "Icon=dienstwerk",
        "Terminal=false",
        "Categories=Office;Finance;",
        "Keywords=Orgel;Kirche;Dienste;Freiwilligenpauschale;",
        "StartupNotify=false",
        "",
    ]))
    desktop_file().chmod(0o755)
    _refresh_caches()
    return [desktop_file(), icon_file()]


def remove() -> list[Path]:
    removed = []
    for path in (desktop_file(), icon_file(), *_legacy_files()):
        if path.exists():
            path.unlink()
            removed.append(path)
    _refresh_caches()
    return removed


def notify(title: str, message: str) -> None:
    """Best-effort desktop notification (used when started without a terminal)."""
    if shutil.which("notify-send"):
        subprocess.run(["notify-send", "--app-name=Dienstwerk", title, message], capture_output=True, check=False)
