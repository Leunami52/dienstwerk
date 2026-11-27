# Dienstwerk 1.x (Python) – archived

This is the Python version 1.x of Dienstwerk (last release 1.2.0, schema version 5: Flask web UI, command line,
WeasyPrint check-outs), archived with the release of **Dienstwerk 2.0** (Rust, desktop app – see the main
[README](../../README.md)). It is kept for reference and is not maintained; the files are as they were, with
paths as they were in the repository root (`src/`, `tests/`, `pyproject.toml`).

- **Compatibility** lives on in 2.0: it reads and migrates every 1.x data set; the frozen sample data of
  1.x (`tests/fixtures/schema_v3…v5.sqlite` in the repository root) is part of 2.0's tests. A data set saved by 2.0
  (schema 6) opens read-only in 1.x.
- **`interop-tests/`**: the Rust tests that compared 2.0 with this version until the switch (same data, same
  results – sync format, business rules, forms, check-outs, PDFs, and the conformance gate of the command line).
  They need this Python code and are no longer run.
- `src/dienstwerk/forms/templates/*/template.xlsx`, the diocese's forms, were never part of the repository.
- The full history of 1.x is in git (tags `v1.0.0`, `v1.1.0`, `v1.2.0`).

The README of 1.x as it was:

---

# Dienstwerk

Personal tracking of paid church services, payment requests and payments. Design: [DESIGN.md](DESIGN.md).

Status: **1.2** (schema version 5): services, safe sync, CSV import, monthly, **quarterly** and **two-day** request
forms (with quarter countdown and reminders; no form before its period has ended, no overlapping periods per venue;
one file-name pattern per form type), (bulk) payments, cash without the form, limits per payer or in total, archival
check-outs (PDF, restorable even from the paper printout), desktop launcher; closing the browser ends the program.
Renamed from "Dienstbuch" in 1.2.

From 1.0 on, every later version reads and migrates the data of all earlier versions automatically. This is
enforced by the frozen sample data in `tests/fixtures/` (see DESIGN.md §9).

Before generating the first form, enter your personal data once per device under
*Einstellungen → Persönliche Daten*. It is stored only on that device.

## Starting the web UI

```bash
dienstwerk serve              # opens http://127.0.0.1:8765 in the browser; stop with Ctrl+C
dienstwerk serve --port 8766 --no-browser
```

Running it a second time just opens the browser on the instance that's already running.

## Installation (once per device)

```bash
cd /path/to/this/folder
uv tool install --editable .     # makes the `dienstwerk` command available
```

Without installing: `uv run dienstwerk …` inside this folder.

**Updating:** with `--editable`, the installed command always uses the code in this folder. Just **restart** a
running `dienstwerk serve` ("Beenden" in the UI or Ctrl+C, then start it again), because code is only loaded at
startup. **When new libraries were added** (e.g. version 0.9 for check-outs), reinstall once:

```bash
uv tool install --editable --reinstall .
```

The page footer and `dienstwerk --version` show the program and schema version.

**Coming from "Dienstbuch" (≤ 1.1):** the program was renamed. Replace the old command once per device:

```bash
uv tool uninstall dienstbuch
uv tool install --editable .
dienstwerk launcher install      # replaces the old menu entry
```

Settings, personal data and the data folder are taken over automatically on the first start (DESIGN.md §9.1).
Update all devices promptly; until then the old version keeps writing the database under the old name.

## Desktop launcher

```bash
dienstwerk launcher install     # adds "Dienstwerk" to the application menu (with icon)
dienstwerk launcher remove
```

The launcher starts the server in the background and opens the browser. Clicking it again while it runs just
opens the browser. **Closing all Dienstwerk tabs/windows ends the program** (after about 10 seconds; if the
browser crashed, after 2½ minutes). **Beenden** in the navigation bar ends it immediately. If the usual port 8765
is taken by another program, the next free one (up to 8774) is used. If it can't start (e.g. the data folder isn't
set up yet), a desktop notification says why. `dienstwerk serve --keep-running` keeps it running without a browser.
The page footer and `dienstwerk --version` show the program and schema version.

## First device

```bash
dienstwerk init ~/Sync/Dienstwerk --new --device-name laptop
```

`~/Sync/Dienstwerk` is any folder your sync tool (Syncthing, Nextcloud, …) synchronises.

## Further devices

Wait until the sync tool has delivered the folder, then:

```bash
dienstwerk init ~/Sync/Dienstwerk --device-name desktop
```

## Importing paper records

See [CSV_IMPORT_GUIDE.md](CSV_IMPORT_GUIDE.md) and the templates in `csv-templates/`.

Easiest in the web UI: *Import* → choose file(s) → *Prüfen* → *Jetzt importieren*. Or on the command line:

```bash
dienstwerk import services.csv --venues venues.csv --dry-run   # check only
dienstwerk import services.csv --venues venues.csv             # import
```

## Everyday commands

| Command | Purpose |
|---|---|
| `dienstwerk list [--year 2025] [--venue Eidenberg] [--status offen]` | list services with totals |
| `dienstwerk status` | sync state, counts, merge notices |
| `dienstwerk sync` | synchronise with the data folder (happens automatically with every command) |
| `dienstwerk doctor` | integrity check, legal limits, payment amounts |
| `dienstwerk ack` | mark merge notices as read |
| `dienstwerk checkout [--full]` | create a check-out PDF (same as on the *Check-outs* page) |
| `dienstwerk export [--out DIR]` | write JSON/CSV export (also written automatically to `<data folder>/export/`) |
| `dienstwerk restore export.json NEW_EMPTY_FOLDER` | recreate a dataset from a JSON export |

## Where data lives

- Synced folder: `dienstwerk.sqlite` (canonical database), `export/` (JSON + CSV, human-readable),
  `history/` (automatic compressed backups), `requests/<year>/` (generated forms), `checkouts/<year>/`
  (archival check-outs: PDF + JSON).
- Per device, not synced: `~/.local/share/dienstwerk/` (working copy) and `~/.config/dienstwerk/` (settings,
  and `profile.toml` with your personal data for the form).

Never edit `dienstwerk.sqlite` in the synced folder directly. The app works on a local copy and replaces
that file atomically.

