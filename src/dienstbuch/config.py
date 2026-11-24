"""Per-device configuration (never synced): data folder location and device identity."""

from __future__ import annotations

import json
import os
import socket
import tomllib
from dataclasses import dataclass
from pathlib import Path

from .util import atomic_write_text, new_id


def _xdg(var: str, fallback: str) -> Path:
    value = os.environ.get(var)
    return Path(value) if value else Path.home() / fallback


def config_dir() -> Path:
    if value := os.environ.get("DIENSTBUCH_CONFIG_DIR"):
        return Path(value)
    return _xdg("XDG_CONFIG_HOME", ".config") / "dienstbuch"


def state_dir() -> Path:
    if value := os.environ.get("DIENSTBUCH_STATE_DIR"):
        return Path(value)
    return _xdg("XDG_DATA_HOME", ".local/share") / "dienstbuch"


def _toml_value(value: object) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    return json.dumps(str(value), ensure_ascii=False)  # valid TOML basic string


def write_toml(path: Path, data: dict[str, object], header: str = "") -> None:
    lines = [f"# {header}"] if header else []
    lines += [f"{key} = {_toml_value(value)}" for key, value in data.items() if value is not None]
    atomic_write_text(path, "\n".join(lines) + "\n")


def read_toml(path: Path) -> dict:
    try:
        with open(path, "rb") as f:
            return tomllib.load(f)
    except FileNotFoundError:
        return {}


@dataclass
class Config:
    data_dir: Path | None = None
    port: int = 8765


def load_config() -> Config:
    data = read_toml(config_dir() / "config.toml")
    data_dir = Path(data["data_dir"]).expanduser() if data.get("data_dir") else None
    return Config(data_dir=data_dir, port=int(data.get("port", 8765)))


def save_config(cfg: Config) -> None:
    write_toml(
        config_dir() / "config.toml",
        {"data_dir": str(cfg.data_dir) if cfg.data_dir else None, "port": cfg.port},
        header="Dienstbuch – Einstellungen dieses Geräts",
    )


@dataclass(frozen=True)
class Device:
    id: str
    name: str


def load_or_create_device(sdir: Path, name: str | None = None) -> Device:
    path = sdir / "device.toml"
    data = read_toml(path)
    if data.get("device_id") and (name is None or name == data.get("device_name")):
        return Device(data["device_id"], data.get("device_name") or socket.gethostname())
    device = Device(data.get("device_id") or new_id(), name or data.get("device_name") or socket.gethostname())
    write_toml(path, {"device_id": device.id, "device_name": device.name}, header="Dienstbuch – Geräteidentität")
    return device
