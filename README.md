# Dienstbuch

Personal tracking of paid church services, payment requests and payments. Design: [DESIGN.md](DESIGN.md).

Status: **M3**: database, safe sync, CSV/JSON import & export, command line, web UI (entry, editing, lists,
venues/payers, overview, settings, sync status), generation of the Diözese Linz request forms, request
lifecycle (draft → submitted), and (bulk) payments. Archival check-outs come in M4.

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

**Updating:** with `--editable`, the installed command always uses the code in this folder, so there's nothing
to reinstall. Just **restart** a running `dienstbuch serve` (Ctrl+C, then start it again), because code is only
loaded at startup. After dependency changes, run `uv tool install --editable --reinstall .` once.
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
| `dienstbuch export [--out DIR]` | write JSON/CSV export (also written automatically to `<data folder>/export/`) |
| `dienstbuch restore export.json NEW_EMPTY_FOLDER` | recreate a dataset from a JSON export |

## Where data lives

- Synced folder: `dienstbuch.sqlite` (canonical database), `export/` (JSON + CSV, human-readable),
  `history/` (automatic compressed backups), `requests/<year>/` (generated forms).
- Per device, not synced: `~/.local/share/dienstbuch/` (working copy) and `~/.config/dienstbuch/` (settings,
  and `profile.toml` with your personal data for the form).

Never edit `dienstbuch.sqlite` in the synced folder directly. The app works on a local copy and replaces
that file atomically.

## Development

```bash
uv sync
uv run pytest
```
