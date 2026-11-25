# Dienstbuch

Personal tracking of paid church services, payment requests and payments. Design: [DESIGN.md](DESIGN.md).

Status: **1.1** (schema version 4): services, safe sync, CSV import, monthly and **quarterly** request forms (with
quarter countdown and reminders), (bulk) payments, cash without the form, limits per payer or in total, archival
check-outs (PDF, restorable even from the paper printout), desktop launcher.

From 1.0 on, every later version reads and migrates the data of all earlier versions automatically. This is
enforced by the frozen sample data in `tests/fixtures/` (see DESIGN.md §9).

Before generating the first form, enter your personal data once per device under
*Einstellungen → Persönliche Daten*. It is stored only on that device.

## Starting the web UI

```bash
dienstbuch serve              # opens http://127.0.0.1:8765 in the browser; stop with Ctrl+C
dienstbuch serve --port 8766 --no-browser
```

Running it a second time just opens the browser on the instance that's already running.

## Installation (once per device)

```bash
cd /path/to/this/folder
uv tool install --editable .     # makes the `dienstbuch` command available
```

Without installing: `uv run dienstbuch …` inside this folder.

**Updating:** with `--editable`, the installed command always uses the code in this folder. Just **restart** a
running `dienstbuch serve` ("Beenden" in the UI or Ctrl+C, then start it again), because code is only loaded at
startup. **When new libraries were added** (e.g. version 0.9 for check-outs), reinstall once:

```bash
uv tool install --editable --reinstall .
```

The page footer and `dienstbuch --version` show the program and schema version.

## Desktop launcher

```bash
dienstbuch launcher install     # adds "Dienstbuch" to the application menu (with icon)
dienstbuch launcher remove
```

The launcher starts the server in the background and opens the browser. Clicking it again while it runs just
opens the browser. Stop it with **Beenden** in the navigation bar. If it can't start (e.g. the data folder isn't
set up yet), a desktop notification says why.
The page footer and `dienstbuch --version` show the program and schema version.

## First device

```bash
dienstbuch init ~/Sync/Dienstbuch --new --device-name laptop
```

`~/Sync/Dienstbuch` is any folder your sync tool (Syncthing, Nextcloud, …) synchronises.

## Further devices

Wait until the sync tool has delivered the folder, then:

```bash
dienstbuch init ~/Sync/Dienstbuch --device-name desktop
```

## Importing paper records

See [CSV_IMPORT_GUIDE.md](CSV_IMPORT_GUIDE.md) and the templates in `csv-templates/`.

Easiest in the web UI: *Import* → choose file(s) → *Prüfen* → *Jetzt importieren*. Or on the command line:

```bash
dienstbuch import services.csv --venues venues.csv --dry-run   # check only
dienstbuch import services.csv --venues venues.csv             # import
```

## Everyday commands

| Command | Purpose |
|---|---|
| `dienstbuch list [--year 2025] [--venue Eidenberg] [--status offen]` | list services with totals |
| `dienstbuch status` | sync state, counts, merge notices |
| `dienstbuch sync` | synchronise with the data folder (happens automatically with every command) |
| `dienstbuch doctor` | integrity check, legal limits, payment amounts |
| `dienstbuch ack` | mark merge notices as read |
| `dienstbuch checkout [--full]` | create a check-out PDF (same as on the *Check-outs* page) |
| `dienstbuch export [--out DIR]` | write JSON/CSV export (also written automatically to `<data folder>/export/`) |
| `dienstbuch restore export.json NEW_EMPTY_FOLDER` | recreate a dataset from a JSON export |

## Where data lives

- Synced folder: `dienstbuch.sqlite` (canonical database), `export/` (JSON + CSV, human-readable),
  `history/` (automatic compressed backups), `requests/<year>/` (generated forms), `checkouts/<year>/`
  (archival check-outs: PDF + JSON).
- Per device, not synced: `~/.local/share/dienstbuch/` (working copy) and `~/.config/dienstbuch/` (settings,
  and `profile.toml` with your personal data for the form).

Never edit `dienstbuch.sqlite` in the synced folder directly. The app works on a local copy and replaces
that file atomically.

## Development

```bash
uv sync
uv run pytest
```
