# Dienstwerk

Personal tracking of paid church services (e.g. as an organist), the pay requests on the diocese's forms and the
payments – on several devices through a synchronised folder, with check-outs to archive everything on paper.
Desktop app for Linux and Windows, plus a command line. Design: [DESIGN.md](DESIGN.md) (written for 1.x; 2.0 ports
it), plan and decisions: [ROADMAP.md](ROADMAP.md).

Status: **2.0** (schema version 6). Every version reads and migrates the data of all earlier ones – enforced by the
frozen sample data in `tests/fixtures/`. Version 1.x (Python, web UI) is archived in
[`archive/python-1.x/`](archive/python-1.x/README.md).

## Installation and use

Installation packages: Windows installer (`…_x64-setup.exe`), `.deb` (Ubuntu, Mint, Debian), `.rpm` (Fedora,
openSUSE) and AppImage (any Linux, no installation). The German guide **Dienstwerk-Anleitung.pdf**
([`docs/anleitung/`](docs/anleitung/)) describes installation, first steps, several devices with Syncthing,
backups, restoring and switching from 1.x; inside the app, *Hilfe* explains every page and notice.

The request forms of the diocese are **not included** (see below): add them once under
*Mehr → Einstellungen → Formularvorlagen*. Personal data for the forms is entered once per device under
*Mehr → Persönliche Daten* and stays on that device.

## Command line

`.deb` and `.rpm` also install the command `dienstwerk` (same commands and messages as in 1.x):

| Command | Purpose |
|---|---|
| `dienstwerk init FOLDER [--new] [--device-name NAME]` | set up this device: a new data set, or join an existing one |
| `dienstwerk list [--year 2025] [--venue Eidenberg] [--status offen]` | list services with totals |
| `dienstwerk status` | sync state, counts, merge notices |
| `dienstwerk sync` | synchronise with the data folder (happens automatically with every command) |
| `dienstwerk import services.csv [--venues venues.csv] [--dry-run]` | import paper records ([CSV_IMPORT_GUIDE.md](CSV_IMPORT_GUIDE.md)) |
| `dienstwerk doctor` | integrity check, legal limits, payment amounts |
| `dienstwerk ack` | mark merge notices as read |
| `dienstwerk checkout [--full]` | create a check-out PDF |
| `dienstwerk export [--out DIR]` | write the JSON/CSV export (also written automatically to `<data folder>/export/`) |
| `dienstwerk restore export.json NEW_EMPTY_FOLDER` | recreate a data set from a JSON export |

## Where data lives

- Synced data folder: `dienstwerk.sqlite` (the shared data set), `export/` (JSON + CSV, human-readable), `history/`
  (automatic compressed backups), `requests/<year>/` (generated forms), `checkouts/<year>/` (check-outs: PDF +
  JSON), `vorlagen/` (the diocese's form templates, added by the user).
- Per device, not synced: `~/.local/share/dienstwerk/` (working copy) and `~/.config/dienstwerk/` (settings,
  `profile.toml` with the personal data, `desktop.toml` with the app's settings for this device); on Windows the
  corresponding folders under `%APPDATA%`/`%LOCALAPPDATA%`. The same folders as 1.x – 2.0 takes them over.

Never edit `dienstwerk.sqlite` in the data folder directly: Dienstwerk works on a local copy and replaces that file
in one step.

## Form templates (not included)

The request forms of the Diocese of Linz (monthly, quarterly and two-day "Aufzeichnung" for the kleines
Freiwilligenpauschale) belong to the diocese and are **not distributed** – not in this repository, not in any
package. Users get them from their parish or the diocese and add them once in the app; Dienstwerk recognises each
form by its content (SHA-256, recorded in `crates/dienstwerk-core/forms/<id>/spec.toml`), whatever the file is
called, and stores it in `vorlagen/` of the data folder. Only the exact versions described by a `spec.toml` are
accepted; a changed form needs a new `spec.toml` (a new directory – the old one stays) and a new Dienstwerk version.

## Development

- **Structure:** a Rust workspace (toolchain pinned in `rust-toolchain.toml`). `crates/dienstwerk-core`: everything
  without a user interface (data, schema migrations in `migrations/`, sync, rules, forms, check-outs, import and
  export); `crates/dienstwerk-pdf`: the check-out PDFs (Typst) and reading scans and photos;
  `crates/dienstwerk-cli`: the command line; `app/`: the desktop app (Tauri 2 + Svelte 5, frontend in `app/src`,
  Rust side in `app/src-tauri`).
- **Checks:** `scripts/check.sh` runs everything – formatting, clippy, the app's type check and unit tests, all
  Rust tests, `cargo deny` (licences and advisories), the end-to-end tests of the real window (needs
  `cargo install tauri-driver --version 2.1.0 --locked`, Xvfb and WebKitWebDriver; screenshots in
  `app/e2e/screenshots/`) and the Windows tests under Wine. Quick mode as git hook:
  `ln -sf ../../scripts/check.sh .git/hooks/pre-commit`. Run tests by name with `--workspace` rather than
  `-p <crate>`: Cargo unifies features per command, so `-p` builds a second copy of much of the dependency tree.
- **The app during development:** `cd app && npm ci`, then `npm run tauri dev` (window with live reload).
- **Form templates for tests:** `scripts/fetch_forms.sh FILE_OR_URL…` puts them at
  `crates/dienstwerk-core/forms/<id>/template.xlsx` (ignored by git); tests that fill forms are skipped without
  them. CI fetches them from the URLs in the repository variable `FORM_TEMPLATE_URLS`, when it is set.
- **Packages** are built on the developer's machine: `scripts/package.sh` (or `… linux` / `… windows`) makes the
  `.deb`, `.rpm`, AppImage and the Windows installer (NSIS, cross-built with `cargo-xwin` – no Windows needed) and
  the guide PDF, checks each package (program, command line, licence texts, guide, never an `.xlsx`) and puts them
  with `SHA256SUMS` into `target/packages/<version>/`. Every package ships `LICENSE`, the font licence and
  `THIRD-PARTY-LICENSES.txt` (Rust libraries via `cargo about`, `about.toml`; the libraries of the app window via
  `app/scripts/web-licenses.mjs`). Packaging settings: `app/src-tauri/tauri.bundle.json` (only used by the script).
- **The guide:** `docs/anleitung/` (Markdown, one file per chapter); `scripts/guide.py` makes the PDF
  (`uv run --no-project --with markdown --with weasyprint python scripts/guide.py OUT.pdf VERSION`).
- **Trying a build** next to an installed Dienstwerk: `scripts/install-test.sh [--copy-data]` puts the newest
  AppImage into `~/Dienstwerk-Test/` with a launcher that uses its own settings and state there (never the real data
  set) and a menu entry "Dienstwerk 2 (Test)"; `--copy-data` copies the real data folder once to
  `~/Dienstwerk-Test/Daten`.
- **Windows tests on this machine:** `scripts/check-windows.sh` (core, PDF and command line built for Windows with
  `cargo-xwin`, run with Wine). On a real Windows they run in CI for version tags.
- **Frozen sample data:** `tests/fixtures/schema_vN.sqlite` (+ `export_vN.json`, `expected_vN.json`) for every
  released schema – never changed. A release with a new schema adds its own with
  `cargo run -p dienstwerk-core --example make_fixture` (a test refuses a release without it).
- **CI** (`.github/workflows/tests.yml`): the Rust checks on every push; the end-to-end tests and real Windows only
  for version tags or when started by hand – `scripts/check.sh` covers them before every merge.
- The build folder `target/` must not be synced (it is in `.gitignore` and Syncthing's `.stignore`). Cargo never
  removes old build artefacts, so it keeps growing (everything, with packages and Windows builds, is ~15 GB;
  `scripts/check.sh` points it out above 30 GB); `cargo clean` frees it (also removing `target/packages/` and the
  Wine environment).

## Licence

Copyright (C) 2026 Imanuel Leibovitz

Dienstwerk is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any
later version. It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for details.

The bundled Liberation fonts are under the SIL Open Font License 1.1
(`crates/dienstwerk-pdf/assets/fonts/LICENSE-Liberation-OFL.txt`); libraries keep their own licences, all
compatible with the GPL (checked by `cargo deny`).
