"""Dienstwerk – Verwaltung bezahlter Kirchendienste."""

__version__ = "1.2.0"
APP_ID = "dienstwerk"
LEGACY_APP_IDS = ("dienstbuch",)   # until 1.1 the program was called "Dienstbuch"; still accepted when reading
ACCEPTED_APP_IDS = (APP_ID, *LEGACY_APP_IDS)
