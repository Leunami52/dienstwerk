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

## Development

```bash
uv sync
uv run pytest
```

## Development

- Python 1.x: `uv run pytest -q`.
- Rust 2.0 (in progress, `crates/`): `cargo test --workspace`. The toolchain version is pinned in `rust-toolchain.toml`
  and installed automatically by rustup. `dienstwerk-core` holds everything without a user interface;
  `dienstwerk-pdf` the check-out PDFs (Typst) and reading scans and photos; `dienstwerk-cli` the command line
  (same commands and messages as 1.x, e.g. `cargo run -p dienstwerk-cli -- status`; it uses the same settings and
  data folder as the installed 1.x program).
- Tests against the Python version (same data, same results): `DIENSTWERK_INTEROP=1 cargo test --workspace
  --test interop_python --test interop_forms --test interop_checkouts --test interop_pdf` and the conformance gate
  `… --test conformance`. Select tests by name with `--workspace` rather than `-p <crate>`: Cargo unifies features
  per command, so `-p` builds a second copy of much of the dependency tree.
  With `DIENSTWERK_INTEROP_DB=/path/to/copy.sqlite` they also compare a copy of real data (never in CI).
- Desktop app (`app/`, Tauri 2 + Svelte): once `cd app && npm ci`, then `npm run tauri dev` (window with live
  reload). Checks: `npm run check` (types), `npm test`; end-to-end tests of the real window:
  `npm run build && DIENSTWERK_E2E=1 cargo test -p dienstwerk-app --features custom-protocol --test e2e`
  (needs `cargo install tauri-driver --version 2.1.0 --locked`, Xvfb and WebKitWebDriver; screenshots in
  `app/e2e/screenshots/`).
- Everything at once (formatting, lints, tests, licence/advisory check): `scripts/check.sh`. Quick mode as git hook:
  `ln -sf ../../scripts/check.sh .git/hooks/pre-commit`. Needs `cargo install --locked cargo-deny` once.
- Installation packages (ROADMAP phase E) are built on the developer's machine: `scripts/package.sh` (or
  `… linux` / `… windows`) makes the Linux `.deb`, `.rpm` and AppImage and the Windows installer (NSIS,
  cross-built with `cargo-xwin` – no Windows needed), checks each one (program, command line, licence texts, never
  an `.xlsx`) and puts them with `SHA256SUMS` into `target/packages/<version>/`. Every package ships `LICENSE`, the
  font licence and `THIRD-PARTY-LICENSES.txt` (Rust libraries via `cargo about`, `about.toml`; the libraries of the
  app window via `app/scripts/web-licenses.mjs`). The packaging settings are in
  `app/src-tauri/tauri.bundle.json` (only used by the script).
- Trying a build next to the 1.x in daily use: `scripts/install-test.sh [--copy-data]` puts the newest AppImage
  into `~/Dienstwerk-Test/` with a launcher that uses its own settings and state there (never the real data set)
  and a menu entry "Dienstwerk 2 (Test)" (`~/.local/share/applications/Dienstwerk.desktop`); `--copy-data` copies the real data folder once to
  `~/Dienstwerk-Test/Daten`. After `scripts/package.sh linux`, run it again to swap in the new build.
- The German guide for users is in `docs/anleitung/` (Markdown, one file per chapter);
  `uv run --with markdown python scripts/guide.py OUT.pdf VERSION` makes the PDF (`scripts/package.sh` does that,
  puts it next to the packages and into them; the app's help offers to open it).
- Windows tests on this machine: `cargo xwin test --target x86_64-pc-windows-msvc -p dienstwerk-core -p dienstwerk-pdf
  -p dienstwerk-cli` with `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER=wine` (and `WINEDLLOVERRIDES="mscoree,mshtml="`
  so Wine doesn't wait for a hidden dialog). On a real Windows they run in CI for version tags.
- CI (`.github/workflows/tests.yml`) runs the quick checks on every push; the 1.x comparison, the end-to-end tests
  and Windows only for version tags or when started by hand – `scripts/check.sh` covers them before every merge.
- The build folder `target/` must not be synced: it is in `.gitignore` and in Syncthing's `.stignore`. Cargo never
  removes old build artefacts – every dependency, feature or profile change leaves a full set behind, so `target/`
  keeps growing (everything, with the packages and the Windows builds, is ~15 GB; `scripts/check.sh` points it out above 30 GB). `cargo clean` (which also removes `target/packages/` and the Wine environment)
  frees it.

## Form templates (not included)

The request forms of the Diocese of Linz (monthly, quarterly and two-day "Aufzeichnung" for the kleines
Freiwilligenpauschale) belong to the diocese and are **not distributed** with Dienstwerk – not in this repository,
not in any package. Each user adds them once:

- **Desktop app:** *Mehr → Einstellungen → Formularvorlagen* → choose the Excel files. Dienstwerk recognises each
  form by its content (SHA-256, recorded in `src/dienstwerk/forms/templates/<id>/spec.toml`), whatever the file is
  called, and stores it in `vorlagen/` of the data folder, so every device has it.
- **Development and tests:** `scripts/fetch_forms.sh FILE_OR_URL…` puts them at
  `src/dienstwerk/forms/templates/<id>/template.xlsx` (ignored by git), where Dienstwerk 1.x, 2.0 and the tests look
  for them. Tests that fill forms are skipped without them. CI fetches them from the URLs in the repository variable
  `FORM_TEMPLATE_URLS`, when it is set.

Only the exact versions described by a `spec.toml` are accepted. If the diocese changes a form, it needs a new
`spec.toml` (a new directory, the old one stays) and a new Dienstwerk version.

## Licence

Copyright (C) 2026 Imanuel Leibovitz

Dienstwerk is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any
later version. It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for details.

The bundled Liberation fonts are under the SIL Open Font License 1.1
(`crates/dienstwerk-pdf/assets/fonts/LICENSE-Liberation-OFL.txt`); libraries keep their own licences, all
compatible with the GPL (checked by `cargo deny`).

