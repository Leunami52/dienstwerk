"""Personal data for the request form – stored per device in ~/.config/dienstwerk/profile.toml, never synced."""

from __future__ import annotations

import os
import re
from dataclasses import asdict, dataclass

from .config import config_dir, read_toml, write_toml

LABELS = {
    "surname": "Familienname",
    "given_name": "Vorname",
    "svnr": "Sozialversicherungsnummer",
    "birth_date": "Geburtsdatum",
    "address": "Wohnanschrift",
    "iban": "IBAN",
    "bic": "BIC",
    "payment_method": "Zahlungsart",
    "signature_name": "Name für das Unterschriftsfeld",
}
_REQUIRED = ("surname", "given_name", "svnr", "birth_date", "address")
_SVNR_WEIGHTS = (3, 7, 9, 0, 5, 8, 4, 2, 1, 6)


@dataclass
class Profile:
    surname: str = ""
    given_name: str = ""
    svnr: str = ""
    birth_date: str = ""       # as printed on the form: TT.MM.JJJJ
    address: str = ""
    iban: str = ""
    bic: str = ""
    payment_method: str = "transfer"
    signature_name: str = ""   # empty = "Vorname Familienname"

    @property
    def form_name(self) -> str:
        """'Familien- und Vorname' as on the form."""
        return f"{self.surname} {self.given_name}".strip()

    @property
    def signature(self) -> str:
        return self.signature_name or f"{self.given_name} {self.surname}".strip()


def profile_path():
    return config_dir() / "profile.toml"


def load_profile() -> Profile:
    data = read_toml(profile_path())
    known = {k: str(v) for k, v in data.items() if k in Profile.__dataclass_fields__}
    return Profile(**known)


def save_profile(profile: Profile) -> None:
    path = profile_path()
    write_toml(path, asdict(profile), header="Dienstwerk – persönliche Daten (nur auf diesem Gerät, wird nicht synchronisiert)")
    os.chmod(path, 0o600)


def missing_fields(profile: Profile, payment_method: str | None = None) -> list[str]:
    method = payment_method or profile.payment_method
    missing = [LABELS[k] for k in _REQUIRED if not getattr(profile, k).strip()]
    if method == "transfer" and not profile.iban.strip():
        missing.append(LABELS["iban"])
    return missing


def normalize_iban(text: str) -> str:
    compact = re.sub(r"\s+", "", text).upper()
    return " ".join(compact[i:i + 4] for i in range(0, len(compact), 4))


def iban_valid(text: str) -> bool:
    compact = re.sub(r"\s+", "", text).upper()
    if not re.fullmatch(r"[A-Z]{2}\d{2}[A-Z0-9]{10,30}", compact):
        return False
    rearranged = compact[4:] + compact[:4]
    return int("".join(str(int(c, 36)) for c in rearranged)) % 97 == 1


def svnr_warnings(svnr: str, birth_date: str) -> list[str]:
    """Plausibility of an Austrian social security number (warnings only – foreign numbers exist)."""
    digits = re.sub(r"\s+", "", svnr)
    if not digits:
        return []
    if not re.fullmatch(r"\d{10}", digits):
        return ["Die Sozialversicherungsnummer hat nicht 10 Ziffern – bitte prüfen."]
    check = sum(int(d) * w for d, w in zip(digits, _SVNR_WEIGHTS)) % 11
    warnings = []
    if check != int(digits[3]):
        warnings.append("Die Prüfziffer der Sozialversicherungsnummer stimmt nicht – Tippfehler?")
    m = re.fullmatch(r"(\d{1,2})\.(\d{1,2})\.(\d{4})", birth_date.strip())
    if m and digits[4:] != f"{int(m.group(1)):02d}{int(m.group(2)):02d}{m.group(3)[2:]}":
        warnings.append("Die Sozialversicherungsnummer passt nicht zum Geburtsdatum – bitte prüfen.")
    return warnings
