# Dienstwerk – Roadmap to 2.0 (working plan)

Status: **agreed** (2026-11-26; decisions in §2), based on the change list of 2026-11-26. Current release: **1.2.0** (Python,
schema 5). This file is the plan Claude works through milestone by milestone. Each milestone is ticked off here
when it's done, and open decisions are recorded in §2.

---

## 1. Overview

| Phase | Version | Content | Why in this order |
|---|---|---|---|
| A | **1.2** (Python) | Form rules (no overlaps per venue, no forms before the period has passed), **two-day form**, one file-name setting per form type, shutdown fix for the browser version | You file real forms now; these rules protect the forms you hand in. The Rust port will take a while. The tests written here become the specification for the port |
| B | 2.0-alpha | **Rust core**: database, sync, merge, rules, forms, check-outs, import/export, CLI – byte-compatible with the 1.x data folder | Everything risky (data, sync, forms) is ported and tested before any GUI work |
| C | 2.0-beta | **Desktop app** (own window), setup wizard, choosing between data sets, light/dark/auto theme, all current screens | Replaces the browser version |
| D | 2.0-beta | **New features**: running counts instead of ID numbers, payer contacts with e-mail (subject presets, optional attachments) | Built once, in Rust |
| E | 2.0-rc | **Packages**: .deb, .rpm, AppImage, Windows installer (.exe/.msi); user documentation for lay people | Distribution to other people |
| F | **2.0** | Migration from 1.x installations, release, Python version archived | |

Phase A was chosen (decision D2), so its content isn't repeated in phase D.

---

## 2. Decisions

Decided 2026-11-26 unless marked open.

| # | Question | Decision | Blocks |
|---|---|---|---|
| D1 | **GUI framework** for Rust (§6) | ✅ **Tauri 2** (frontend: strict TypeScript + Svelte, types generated from Rust) | Phase C |
| D2 | Interim Python **1.2** with the form rules and the two-day form? | ✅ **Yes**, phase A first | Phase A |
| D3 | Forms stay grouped **per payer** (one form per paying entity), while the overlap rule is checked **per venue**? | ✅ Yes | A |
| D4 | **Running counts:** the GUI shows chronological counts per view; the fixed number (your paper "Nr.") remains stored, shown on hover and on detail pages | ✅ Yes. Check-out printouts keep printing the fixed number too, since it's the key for restoring from paper. CSV import keeps using it | D |
| D5 | **Two-day form numbering:** always a sequential number per payer and year (e.g. `…_2T07_…`), or a suffix only on collisions? | ✅ **Always sequential** | A |
| D6 | **Distribution:** a private GitHub repository with CI (automatic Windows builds and tests), or local builds only (Windows exe cross-compiled, tested in a VM)? | ✅ **Private GitHub repository** with Actions | E |
| D7 | **Windows code signing** (otherwise SmartScreen warns "unbekannter Herausgeber"; a certificate costs money) and **automatic updates** (need a download location + signing key) | ✅ **No signing for now**, manual updates; revisit later | E |
| D8 | **E-mail attachments:** best effort via `xdg-email` (Linux) and MAPI (Windows), with "Ordner öffnen" as fallback | ✅ **No attachments** – dropped entirely; `mailto:` with recipient, subject and body only | D |
| D9 | **Personal data** (name, social security number, IBAN): per device as now, or per data set? | ✅ Per device, with an optional per-data-set override | C |
| D10 | **License** for passing the program on (e.g. MIT, GPL-3.0) | ✅ **GPL-3.0-or-later** (decided 2026-11-27): `LICENSE`, all manifests, notices in the help page; all dependency licences are GPL-compatible (checked by cargo-deny). The diocese's form templates are not part of it and are not distributed (see E) | E |
| D11 | **Product name** (the generic "Dienstbuch" is used by many fire-brigade logs) | ✅ **Dienstwerk** – free on PyPI, crates.io and GitHub; renamed everywhere incl. the data folder, old names still read (DESIGN.md §9.1). Official trade-mark registers (TMview, DPMA, see.ip) still to be checked by hand | – |

---

## 3. Domain rules – the form changes in detail

These rules hold in both the Python 1.2 and the Rust version, and the 1.2 tests define them.

### 3.1 Form types and time frames

| Form | Template | Rows | Time frame | Chosen |
|---|---|---|---|---|
| Two-day form ("2-Tage") | `2-Tage_Formular_…xlsx` | **1–2 services** (one row per service; two services of the same day = two rows with the same date) | the service date(s) | **only when explicitly chosen**, or forced (§3.3) |
| Monthly form | `Monat_Formular_…xlsx` | one cell per day | the calendar month | default for a single ended month |
| Quarterly form | `Quartal-1-8-Tage_Formular_…xlsx` | up to 8 days, more → "Teil 1", "Teil 2" … (implemented in 1.1, kept) | the calendar quarter | **preferred** for ended quarters |

Two-day template (verified 2026-11-26): dates in B11/B12, amounts in I11/I12, total M13 (`=I11+I12`). The lower
part is shifted up 2 rows compared with the other forms: IBAN E24, BIC E26, date B29, signature Q29. Same personal
data cells (E3, E4, U4, E6, activity B9) and the same checkbox mapping (Kontrollkästchen 22 confirmation /
ctrlProp4, 26 cash / ctrlProp2, 27 transfer / ctrlProp3). The filled example was saved by LibreOffice and renamed
its checkbox parts, so the cell map was taken from the blank template.

### 3.2 No forms before their time frame has passed

- Monthly form: only once the month has ended. Quarterly form: only once the quarter has ended. Two-day form: only
  once every service on it lies in the past (before today).
- Services that don't qualify yet show up in the selection as "noch nicht möglich – ab 01.12.2026" and can't be
  ticked.
- Effect on "automatisch": ended quarter → quarterly form; ended month in the running quarter → monthly form;
  running month → no form (two-day form possible if chosen explicitly).

### 3.3 No overlapping time frames per venue

A request occupies its time frame **for every venue whose services are on it**. Voided requests occupy nothing.
A new request is blocked if it overlaps an existing request of the same venue:

| New request | blocked by an existing … |
|---|---|
| quarterly form for Q | any request of the venue in Q (monthly, two-day or quarterly) |
| monthly form for M | quarterly form covering M; monthly form for M; any two-day form in M |
| two-day form | quarterly form covering the month; monthly form for that month |

Consequences, which the selection and "automatisch" follow:
- **One monthly form in a quarter → the whole quarter stays monthly** for that venue. The other ended months are
  offered as monthly forms, and the quarterly form is not offered.
- **One two-day form in a month → the rest of that month must be two-day forms** (automatic in that month), and the
  quarter can't be a quarterly form either.
- The emergency option ("Notfall") may override, with a clear warning, e.g. to replace a lost form.
- **Warnings for existing overlaps** (e.g. from imported data) appear in `doctor`, on the overview and on the
  affected requests.

### 3.4 File names – one setting per form type

| Form | Setting | Default | Placeholders |
|---|---|---|---|
| Monthly | `form.filename_month` | `{surname}_{payer_short}_{year}_{mon}.xlsx` | `{mon}` Jän…Dez, `{month}` 01…12 |
| Quarterly | `form.filename_quarter` | `{surname}_{payer_short}_{year}_{quarter}{part}.xlsx` | `{quarter}` Q1…Q4, `{part}` `_Teil1`… (empty if only one form) |
| Two-day | `form.filename_twoday` | `{surname}_{payer_short}_{dates}_{seq}.xlsx` | `{dates}` `12.06.2026` or `12.06.2026+19.06.2026` (one date if both services are on the same day), `{date1}`, `{date2}`, `{seq}` e.g. `2T07` (D5) |

Common placeholders: `{surname}`, `{given_name}`, `{payer_short}`, `{year}`. The existing setting
`form.filename_pattern` becomes `form.filename_month` (settings migration). Quarterly part numbering stays as in
1.1: chronological, rows in date order.

---

## 4. Phase A – Python 1.2 (if D2 = yes)

- [x] **A0 Rename to Dienstwerk** (D11): package, command, per-device folders, launcher, data folder and file
      identifiers; automatic takeover of everything named "dienstbuch"; tests in `tests/test_legacy_name.py`.
- [x] **A1 Form rules** (§3.2, §3.3): occupancy model, "not before end of period", the overlap matrix, auto-mode
      selection that respects locks, override with warning, overlap check in `doctor` and on the overview. Tests:
      the full matrix (each new form type × each existing type × same/different venue × voided).
- [x] **A2 Two-day form**: template `linz_kfp_2t_v1` (hash + cell map from §3.1), grouping into pairs of services
      in chronological order, explicit choice, forced in locked months. Schema 5: `form_type` adds `'twoday'`
      (requires rebuilding `pay_request`, because SQLite can't change a CHECK constraint – done as a careful
      table-rebuild migration) and a sequential number for two-day forms (`seq`). Check-out data v3 (reads v1/v2).
      Verified against `Muster_Eidenberg_12.06.2026.xlsx`, as was done for the other forms.
- [x] **A3 File-name settings** per form type (§3.4), settings migration, settings page with three fields and a
      preview of an example name.
- [x] **A4 Browser-version shutdown fix**: the page sends a heartbeat; the server publishes and stops by itself
      ~30 s after the last tab is closed. Reproduce and fix the reported "can't start again" case: second start
      must reliably open the running instance, and a stale port is detected and cleared.
- [x] **A5 Release 1.2**: fixtures for schema 5 (frozen), `TESTING.md` sections N–R, docs, tag `v1.2.0` (2026-11-26).

---

## 5. Phase B – Rust core (2.0-alpha)

### 5.1 Principles

- **The data folder stays exactly compatible:** same SQLite schema and migrations (the `.sql` files are reused), same
  sync protocol (local working copy, atomic publish, `generation_log`, 3-way merge, conflict-copy detection,
  history snapshots), same JSON export, same check-out data format (QR codes from 1.x restore in 2.0 and vice
  versa). Devices can switch one at a time.
- **Port test-first:** the ~200 Python tests are the specification. Each module is ported together with its tests,
  plus **cross-language conformance tests**: the frozen fixtures (`schema_v3/v4/v5.sqlite`, `export_v*.json`), XLSX
  files generated by Python compared cell-by-cell with the Rust output, QR texts from Python decoded in Rust.
- **Tried and trusted crates instead of own code** (§5.3). Own code only where nothing suitable exists (XLSX form
  patching, the merge logic), and then with property tests.
- **Safety settings:** `#![forbid(unsafe_code)]` in all own crates, `clippy -D warnings` (incl. `pedantic` where
  sensible), `cargo fmt`, `cargo deny` (licenses, advisories, duplicate crates), no `unwrap()` outside tests
  (enforced by clippy lint), typed errors with `thiserror`, money as integer cents in a newtype, dates as proper date
  types, never strings.

### 5.2 Workspace layout

```
crates/
  dienstwerk-core/     domain, db, migrations, sync/merge, rules, quarters, requests, forms (xlsx), checkouts
                       (payload, QR, restore), csv/json import-export, profile, settings  – no GUI dependencies
  dienstwerk-pdf/      check-out PDF rendering
  dienstwerk-cli/      the current CLI commands (import, export, restore, doctor, checkout, list, …)
  dienstwerk-app/      desktop app (phase C) – as built: app/ (UI) and app/src-tauri (crate), see C1
python/                1.x code until 2.0, then archived (tag v1.x stays)
```

*As built (B1):* the Python code stays in `src/` and `tests/` until 2.0, so the installed `dienstwerk` command and
the launcher keep working; it moves when 1.x is archived (F2). The Rust crates embed the shared assets (SQL
migrations, form templates) from there and use the frozen fixtures in `tests/fixtures/`. Toolchain pinned in
`rust-toolchain.toml`; lints in the workspace `Cargo.toml`; `deny.toml`; `scripts/check.sh` runs every check
(also as git pre-commit hook in quick mode) and GitHub Actions runs the same for Rust and Python.

### 5.3 Crates (tried and trusted)

| Purpose | Crate | Note |
|---|---|---|
| SQLite | `rusqlite` (feature `bundled`) | SQLite compiled in → identical on all platforms |
| Migrations | own runner (~40 lines, `db.rs`) | *as built:* instead of `rusqlite_migration`, which runs all pending migrations in one transaction – a table rebuild needs foreign keys off outside a transaction, exactly as the Python runner does it |
| Serialization | `serde`, `serde_json`, `toml`, `csv` | |
| Dates/times | `jiff` | *as built:* `chrono` was declared unmaintained (RUSTSEC-2026-0543, found by `cargo deny` in B2); `jiff` is the recommended successor. German formatting by own small helpers |
| UUIDs | `uuid` (v4 + v7) | |
| XLSX form patching | `zip` + `regex` | same approach as today (no XLSX library keeps form checkboxes). *As built:* the same regular-expression patches as Python (so the XML parts are identical); unchanged parts are copied raw |
| Compression / hashes | `flate2`, `sha2` | *as built:* `flate2` with the `zlib-rs` backend – compresses like zlib(-ng), so check-outs need as many QR codes as with Python (the texts are even identical where Python uses zlib-ng) |
| base45 | own (~40 lines) | *as built:* RFC 9285 is tiny; tested against the RFC examples and the Python version |
| QR create / read | `qrcode` / `rxing` (ZXing port) + `image` | reading photos and scans. *As built:* `rqrr` was tried first and read only 1 of 3 codes on 110-dpi scans; `rxing` reads all, also at 90 dpi |
| PDF: read attachments | `hayro-syntax` | *as built:* instead of `lopdf` (which pulls in `chrono`, see above); comes with `hayro` anyway |
| PDF: scanned PDFs | `hayro` | *decided in B5:* a PDF renderer in pure Rust (Typst uses it) renders the pages like PDFium does for Python – no native library to ship on Linux and Windows; reads scanner PDFs (JPEG, JBIG2, CCITT) and re-printed PDFs |
| PDF: create check-outs | `typst` (as a library) | real layout engine with tables and page numbers. *As built:* separate crate `dienstwerk-pdf`; fonts (Liberation Sans/Mono, SIL OFL) embedded, so the PDF looks the same everywhere |
| Platform folders | `directories` | XDG on Linux, AppData on Windows. *As built:* plus `gethostname` for the default device name (as Python's `socket.gethostname`) |
| File locking | `std::fs::File::lock` | *as built:* the standard library has file locks since Rust 1.89 (`flock` on Unix – the same lock Python's `fcntl.flock` takes, so both versions exclude each other; `LockFileEx` on Windows), so `fs4` isn't needed |
| Temp files | `tempfile` | |
| Errors / logging | `thiserror`, `anyhow` (only in binaries), `tracing`, `tracing-appender` | log file for the desktop app (no terminal) |
| CLI | `clap` | |
| Tests | `proptest`, `insta`, `pretty_assertions` | property tests for merge, base45, money parsing; snapshot tests for PDFs/XLSX |

### 5.4 Milestones

- [x] **B1 Workspace & tooling**: workspace, lints, `cargo deny`, pre-commit checks, test fixtures shared with Python.
- [x] **B2 Database layer**: connection settings (rollback journal, foreign keys), migrations from the shared `.sql`
      files, typed row models, `v_service` and status logic. Conformance: open all frozen fixtures.
- [x] **B3 Sync store & merge**: working copy, atomic publish (`rename` replaces atomically on Linux and Windows),
      generation graph, 3-way merge with all rules, conflict copies, orphan recovery, history retention, file lock
      (`fs4`). Port all sync tests plus property tests ("merging never loses a row"). The most critical milestone.
      *As built:* `sync::{merge, graph, retention, store}`; all Python sync scenarios ported, a property test
      (random offline edits on two devices, also as conflict copy or silent overwrite: no service is ever lost,
      numbers stay unique; 400 cases pass, 24 per normal run) and a cross-language test: Python and Rust on the
      same folder (fast-forward and merges both ways) and on the same device (shared working copy and
      `state.json`). Writing the exports after a publish is a hook filled in B4; creating a dataset from a JSON
      export (`restore`) moves to B4 with the export code.
- [x] **B4 Domain**: services, catalog, payments, settings, rules (limits per payer/total), quarters, requests incl.
      §3 rules, CSV import/export (same messages, German), JSON export/restore.
      *As built:* `input` (German parsing), `domain::{repo, settings, catalog, services, rules, stats, quarters,
      form_rules, filenames, requests, payments}`, `io::{json_export, csv_export, csv_import, exports}`; the store
      writes the exports after each publish and can restore a dataset from a JSON export. The JSON export is
      byte-identical to Python's (checked against the frozen fixture); a cross-language test compares CSV/JSON
      exports, limits, quarter status, the form chosen for every service, overlaps, gaps and mismatches on the
      fixture and on a richer generated dataset for four different "today"s (also run once on a copy of the real
      data: identical). Generating XLSX files (`create_requests`, `regenerate`) moves to B5 with the filler.
- [x] **B5 Forms & check-outs**: XLSX filling for all three templates (cell-by-cell comparison with Python
      output), check-out payload + QR (cross-tested with Python), restore, PDF rendering with Typst.
      *As built:* `forms` (templates embedded from the Python package, checksum verified), `profile`,
      `requests::{create_requests, regenerate}`, `domain::{checkouts, restore}`, `io::checkout_codec`; the PDF
      side in the crate `dienstwerk-pdf` (Typst rendering, reading attachments, rendering scanned PDFs with `hayro`,
      QR codes with `rxing`). `checkouts::create` takes the renderer as a function, so the core has no Typst
      dependency. Cross-language tests: identical XLSX parts (11 cases, all templates) and generated requests
      (123 files over 3 dates × 3 modes; on a copy of real data, too); identical snapshots and hashes (also on real
      data with its 1.x check-outs), so a check-out made by either version leaves nothing pending for the other;
      identical payload JSON; QR codes read both ways; four restore scenarios with identical plans and results;
      each version reads the other's PDF and 110-dpi scans of it. `cargo deny` reports two advisories in `quick-xml` 0.38,
      which Typst's bibliography support (hayagriva) pulls in; unreachable for us (no bibliography), so they are a
      documented exception in `deny.toml` (approved 2026-11-27) – remove it once Typst updates.
- [x] **B6 CLI parity** and **conformance gate**: the Rust CLI and the Python version produce the same results on
      the same data (export JSON identical, `doctor` output equivalent). Only then does phase C start.
      *As built:* `dienstwerk-cli` (binary `dienstwerk`, `clap`) with `init`, `status`, `sync`, `import`, `export`,
      `restore`, `list`, `doctor`, `checkout`, `ack`; `serve` and `launcher` are not ported (replaced by the
      desktop app, phase C, and the packages, phase E). `core::config`: device settings and identity in the same
      files, environment overrides and (on Linux) folders as 1.x. Conformance gate (`tests/conformance.rs`, CI
      job "interop"): every command run by both versions on the same device and data – exit code, output and
      error output identical (including errors before setup, wrong folders, CSV errors and duplicates, all
      `list` filters, `doctor` with limit, overlap and payment warnings, check-outs made by one version seen by
      the other); changing commands in twin environments give the same exports (random ids and times
      normalised). The only accepted difference: the wording of operating-system error details (e.g. a missing
      file) inside an otherwise identical message. Also passed on a copy of real data. **Phase B complete.**

---

## 6. GUI framework options (decision D1)

Requirements from this project: forms-heavy business app (entry forms, tables with filters, dialogs), German date
fields with a calendar, light/dark/auto theme, own window, **packages for Linux (.deb, .rpm) and Windows (.exe)**,
easy for lay people, long-term maintainable, as few bugs as possible.

| Option | How it works | Pros for Dienstwerk | Cons for Dienstwerk |
|---|---|---|---|
| **Tauri 2** | Rust backend; UI in HTML/CSS/TypeScript in the system's web view (WebView2 on Windows, WebKitGTK on Linux) | Very mature (2.0 since 2024, large user base). **Packaging built in**: .deb, .rpm, AppImage, .msi and NSIS .exe from one command. Plugins for single instance, file dialogs, opening mail links/files, notifications, window state and updates. **The existing, already-validated UI (HTML/CSS, German date fields, tables) can largely be reused**. Rich widgets (tables, date pickers) available. Themes via CSS (already prepared). Type safety across the boundary via `tauri-specta` (TypeScript types generated from Rust) | UI code in TypeScript, not Rust (mitigated: strict TypeScript + generated types). Depends on the system web view: WebKitGTK on Linux can differ between distributions; Windows needs WebView2 (the installer includes it). Two languages in the project |
| **Slint** | Declarative UI language compiled to Rust; native rendering | **Everything type-checked at compile time**, also the UI. Small, fast, no web view (no WebKitGTK issues). Built-in styles (Fluent, Material, Cupertino) with dark/light. Good on Windows | Smaller widget set: tables are basic, date picker newer, no rich text. More UI to build from scratch → more own code. Packaging via separate tools (`cargo-deb`, `cargo-generate-rpm`, `cargo-wix`/`cargo-packager`). Licence: free royalty-free licence for desktop apps (with attribution) or GPL-3.0 |
| **egui / eframe** | Immediate-mode GUI in pure Rust | Very easy and quick to build; pure Rust; dark/light built in; good for tools | Doesn't look like a native app; less polished for a form-heavy app used by lay people; accessibility still maturing; custom tables/date pickers (`egui_extras`) |
| **Iced** | Elm-style architecture in pure Rust | Elegant, type-safe state handling | Not yet 1.0, API changes between versions; few ready widgets (no date picker or data table built in); limited accessibility → more own code and churn |
| **Dioxus (desktop)** | React-like UI written in Rust, rendered in a web view | UI in Rust (type safety) with web styling (CSS could be reused) | Younger, API still changing between versions; smaller ecosystem than Tauri; packaging tooling less proven |
| **GTK 4 + libadwaita (gtk-rs, Relm4)** | Native GNOME toolkit | Mature, native on Linux, good accessibility | **Windows packaging is painful** (bundling GTK), looks foreign on Windows |

**Recommendation: Tauri 2.** It's the most proven route for exactly the requirements that are hardest here
(.deb/.rpm/.exe packages, single instance, dialogs, updates). It also lets the current, already-tested UI move over
instead of being rebuilt, which is itself a bug-avoidance argument. The frontend would be **TypeScript in strict mode
with Svelte** (small, little boilerplate), with types generated from Rust so a mismatch between UI and backend is a
compile error.
**If "the whole program in Rust" weighs more for you than reuse and packaging, Slint is the best pure-Rust
alternative.**

---

## 7. Phase C – Desktop app (2.0-beta)

- [x] **C1 App shell**: own window, single instance (a second start focuses the running window), closing the window
      publishes pending changes and exits cleanly (fixes the "keeps running" problem for good), log file, crash
      handler that shows a message instead of disappearing.
      *As built:* Tauri 2.12 in `app/` (Tauri's standard layout instead of `crates/dienstwerk-app`, so its tools
      work unchanged): UI in `app/src` (Svelte 5, TypeScript strict, Vite; Pico CSS and the 1.x stylesheet), crate
      in `app/src-tauri`. Types of the commands are generated from Rust with `ts-rs` (stable) instead of
      `tauri-specta` (still a release candidate); CI fails if they are out of date. Commands catch panics and
      return a German message; unexpected errors in the window show an error banner and go to the log file.
      The data set stays open while the window is open (it holds the lock, like the 1.x web server).
      End-to-end tests drive the real window (tauri-driver + WebKitWebDriver) on a virtual display with its own
      D-Bus session, with screenshots: first start, opening a data set, the "data folder unreachable" banner,
      publishing on close and releasing the lock, the error banner, single instance.
- [x] **C2 First-run wizard** (no command line): "Neuen Datenbestand anlegen" (folder picker, suggested
      `Dokumente/Dienstwerk`) or "Bestehenden öffnen" (e.g. a Syncthing folder delivered from another device),
      device name, optional personal data, optional CSV import.
      *As built:* `core::setup` (shared with `dienstwerk init`, whose output stays identical – conformance gate)
      decides new / join / already set up / local copy of another folder (offered to back up and replace);
      `core::profile::from_input` checks and normalises personal data (birth date, IBAN, BIC) as the 1.x form
      did. The wizard shows live hints about the chosen folder (will be created, empty, contains a data set, no
      data set found), takes typed paths as well as the folder picker, marks wrong fields, checks the CSV files
      before importing (all or nothing, backup first). End-to-end tests: a new data set with personal data
      (including a wrong IBAN) and CSV import; opening a data set created by another device.
- [x] **C3 Several data sets**: list of known data sets with "zuletzt verwendet"; the most recent one opens
      automatically; switch, add, remove from the list (data stays on disk); a clearly marked test data set
      (coloured window bar). Local state is kept **per data set** (today there's only one working copy; it moves to
      `…/datasets/<id>/`, migrated automatically).
      *As built:* `core::datasets` keeps the list in `datasets.toml` (configuration folder, 2.0 only). Deviation
      for compatibility: the **main** data set – the one `config.toml` points to, used by 1.x and the command
      line – keeps its local copy directly in the state folder, so 1.x keeps working on the same computer; only
      further data sets get `…/datasets/<key>/`. The "migration" is therefore just creating the list from
      `config.toml` (the main entry always follows it). The device identity is shared by all data sets. The
      window: data-set switch in the header, page "Datenbestände" (open, rename, test mark, remove from the
      list with confirmation – not the main or the open one; the folder stays), adding through the wizard (name,
      test mark, optional CSV import), test data with a striped orange header and a badge, a data set that
      fails to open names itself and offers switching. End-to-end test: add a test data set, switch, the most
      recently used opens on the next start, remove it (folder stays), 1.x configuration unchanged.
- [x] **C4 All screens** with feature parity to 1.2: services, entry dialog, requests (all three forms), payments,
      overview, check-outs, import/restore, places & payers, settings, personal data, sync status, trash.
      *As built:* C4a – services (quick entry with venue defaults, date/time shorthand and calendar, live
      warnings, daily-limit dialog, filters and sums, "paid today" with undo), editing (number change, its
      requests and payment), delete with undo, trash; venues and payers (new payer from the venue form, payer
      change with open services, parish without cycles, delete only when unused). The logic of the 1.x web views
      moved into the core (`domain::entry`, `domain::places`) with ported tests. Build fix: the app crate is a
      plain Rust library (the mobile crate types filled the CI disk) and debug info is line tables only.
      C4b – requests (list with status tabs; detail with submit / take back / void / regenerate, open the
      file or show it in its folder; new requests: selection with form mode, emergency and blocked services,
      preview with file names and daily-limit fixes, generation, "filled out by hand") and payments (list,
      bulk payment from grouped candidates, editing, adding and moving services, taking one out, "set amount to
      sum", delete), on top of the existing core functions.
      C4c – overview (quarter countdown, tiles, monthly chart with table, years with the yearly-limit meter,
      by venue and by payer with links to the filtered list, overlapping requests, days over the limit with
      their fixes, payment mismatches), quarter reminder banners (due / overdue), settings (amounts, limit
      scope, activity, file name patterns with example), personal data, sync status with merge log and
      "mark as read", taking over changes from other devices when the window gets the focus (with a reload
      banner), check-outs (new and changed, full, reconstruction; detail; open the PDF), import (CSV, empty
      templates) and restore from check-out files (PDF, JSON, scans, photos) or pasted QR texts, with a check
      first. In the desktop app files are picked on disk, so the upload step of 1.x falls away.
- [x] **C5 Themes**: light / dark / automatic (follows the system), switch in the settings, per device.
      *As built:* stored in `desktop.toml` in the configuration folder (the 1.x `config.toml` stays untouched),
      applied through Pico's `data-theme` and to the window frame; the last choice is cached in the web view so
      the window opens without a flash.
- [x] **C6 Help in the app**: CSV guide, first steps, what the banners mean – no external documents needed.
      *As built:* a help page (menu "Mehr", footer) with first steps, further devices, every banner and notice,
      limits and form rules, the CSV guide with column tables and an example, and where the data lives; the
      import page links to its CSV part.

---

## 8. Phase D – New features (2.0-beta)

- [x] **D-1 Running counts instead of ID numbers** (decision D4): every list shows a chronological count starting at 1
      for exactly what's displayed (after filters and sorting by date). The fixed number appears on hover and on
      detail pages. Applies to services, requests, payments and check-outs.
      *As built:* a `#` column in every list of the desktop app (services, trash, requests and their services,
      payments and their services, check-outs and their services, selections, previews, the daily-limit dialog),
      counted in date order (start time, then the fixed number) over exactly the rows shown, whatever the sort
      order; requests by period, payments by date received (unknown first), check-outs by creation. Detail pages,
      notes, check-out printouts, CSV import and the command line keep the fixed number.
- [x] **D-2 Payer contacts**: contact person, e-mail, phone, address, note (schema migration). E-mail addresses are
      clickable everywhere.
      *As built:* schema 6 (`crates/dienstwerk-core/migrations/0006_payer_contacts.sql` – 2.0's own migrations
      start here; 1.x stays at schema 5): `contact_person`, `email` (one or more, checked and tidied to
      "a@b.at, c@d.at"), `phone`, `address` on the payer; the existing `note` is the contact note. Payer form with
      a contact section, contact column in the payer list, e-mail addresses open the mail program. A 1.x data
      set is upgraded on first opening (snapshot first); 1.x then opens it read-only and changes nothing – proven
      by the new interop test `a_1x_data_set_is_upgraded_by_2_0_and_then_read_only_for_1x`. The sync-format
      test with 1.x keeps running at schema 5 (`Store::schema`), and the conformance gate compares Python and
      Rust on twin copies, accepting only the schema differences. **At the 2.0 release:** freeze a
      `tests/fixtures/schema_v6.sqlite` like the earlier ones.
- [x] **D-3 E-mail with subject presets**: in the settings, a few presets plus your own, built from placeholders
      (`{surname}`, `{payer_short}`, `{payer_name}`, `{period}` such as "Q3/2026", "Juli 2026" or "12.06.2026",
      `{year}`, `{form}`). E.g. `{surname} - Freiwilligenpauschale - {payer_short} - {period}` →
      "Muster - Freiwilligenpauschale - Eidenberg - Q3/2026". On a request (or a selection of freshly generated
      forms), "E-Mail an Zahler" opens a small dialog with recipient, subject and body, all editable, then opens the
      mail program (`mailto:`).
      *As built:* `domain::mail` (placeholders, presets, text; periods worded "Q3/2026", "Juli 2026" or the dates of
      a two-day form; several requests of one payer make one mail). Settings: subject presets (three built in,
      own ones added and removed, one chosen as the default, live examples, unknown placeholders refused) and the
      text. "E-Mail an Zahler" on a request and, after generating, one per payer; the dialog shows recipient,
      subject (with the other presets one click away) and text, offers the folder of the forms and hands over
      to the mail program. Without a stored address it points to the payer form.
- ~~D-4 Attachments~~ – dropped (decision D8). The e-mail dialog may offer "Ordner mit den Formularen öffnen" as a
  convenience, so files can be dragged into the e-mail by hand.

---

## 9. Phase E – Packages & distribution (2.0-rc)

- **Not distributed: the diocese's form templates** (decided 2026-11-27 – they may be under copyright). They are
  not in git (`.gitignore`), and no package may contain them. Users add them in the app (Einstellungen →
  Formularvorlagen; recognised by checksum, stored in `vorlagen/` of the data folder); developers and CI use
  `scripts/fetch_forms.sh`. Users get the forms from their parish or the diocese. The git history was purged of
  them on 2026-11-27 (every `.xlsx` ever committed, with git-filter-repo; branch and tags rewritten, Actions
  caches deleted).
- [x] **E1 Linux**: .deb, .rpm, AppImage (portable, no installation), with menu entry and icon. All packages ship
      the licence texts of the embedded fonts (SIL OFL, `crates/dienstwerk-pdf/assets/fonts/`) and of the crates.
      *As built:* `scripts/package.sh linux` (Tauri bundler, settings in `app/src-tauri/tauri.bundle.json`); .deb and
      .rpm also install the command line as `/usr/bin/dienstwerk`; every package has `LICENSE`, the font licence and
      `THIRD-PARTY-LICENSES.txt` (Rust: `cargo about`; app window: `app/scripts/web-licenses.mjs`, which lists what the
      build really bundles). The script checks each package (program, command line, licences, no `.xlsx`). Smoke
      tested: the AppImage and the unpacked .rpm start; the command line works. Note: Debian sorts `2.0.0-alpha.0`
      after `2.0.0` – only alpha test packages are affected.
      Desktop integration (2026-11-27, from testing on KDE Plasma/Wayland): the program calls itself "Dienstwerk"
      (`glib::set_prgname`), so Wayland finds the window's icon through `Dienstwerk.desktop` (also `StartupWMClass`
      via `app/src-tauri/linux/dienstwerk.desktop`); file dialogs go through the XDG portal – the desktop's own
      dialog (KDE: Dolphin's, GNOME: GNOME's), zenity as fallback.
- [ ] **E2 Windows**: installer (.exe via NSIS and/or .msi), start-menu entry, WebView2 included. Check that
      "today" uses the Windows time zone (`jiff` needs a time-zone database there: bundle it, B4 used only the
      system zone files available on Linux). Tests: file lock,
      atomic replace and Syncthing on Windows; paths with umlauts.
      *In progress:* the installer (NSIS, German, per user – no admin rights, WebView2 bootstrapper) is cross-built
      by `scripts/package.sh windows` and its contents checked. The time-zone database is bundled on Windows
      (`jiff` feature `tzdb-bundle-platform`). All core, PDF and command-line tests run for Windows under Wine
      (`scripts/check-windows.sh`, part of `scripts/check.sh`) – they found that publishing failed on Windows
      ("Access denied": a file was flushed through a read-only handle; fixed with `fsutil::sync_file`). On a real
      Windows (CI job `windows`, 2026-11-27): all core, PDF and command-line tests pass (after `.gitattributes` –
      CRLF checkouts had changed the embedded SQL), the installer installs silently per user and the app starts.
      Still open: a person trying the cross-built installer on a Windows PC.
- [ ] **E3 Build pipeline** (D6): every tag builds all packages and runs all tests on Linux and Windows.
      *Changed 2026-11-27 (user: shift the work to the developer's machine):* packages are built locally with
      `scripts/package.sh` (Windows cross-built); Windows tests also run locally under Wine. CI runs the quick
      checks on every push; the 1.x comparison, the end-to-end tests and a real-Windows job only for version tags or
      when started by hand.
- [ ] **E4 Signing & updates**: not for now (D7); revisit after 2.0.
- [x] **E5 Documentation for lay people** (German): installation, first steps, syncing between devices with
      Syncthing, backups, restoring from check-outs.
      *As built:* `docs/anleitung/` (eight chapters: what it is, installation for Windows/.deb/.rpm/AppImage incl.
      the SmartScreen warning of the unsigned installer, first steps incl. the form templates from the parish or
      diocese, several devices with Syncthing, backups – Syncthing is no backup –, restoring from a copy of the data
      folder, from check-outs or from the export, new versions and switching from 1.x, help and licence).
      `scripts/guide.py` renders it as `Dienstwerk-Anleitung.pdf` (Liberation fonts, table of contents with page
      numbers); every package contains it and the help page opens it.

---

## 10. Phase F – Release 2.0

- [x] **F1 Migration from 1.x**: on first start the 2.0 app takes over the 1.x configuration and working copy (the data
      folder needs no change), replaces the 1.x launcher, and explains how to remove the old `uv tool` install.
      Mixed operation during the transition: 2.0 and 1.2 on different devices work as long as the schema version is
      the same; 2.0 features that change the schema switch older devices to read-only (existing mechanism).
      *As built:* 2.0 uses the 1.x folders as they are (config, device identity, working copy, profile) – checked on
      a copy of the real setup (device, data set and all services taken over, schema 5 → 6, originals unchanged).
      `legacy::find` recognises the 1.x menu entry (`dienstwerk.desktop` starting `… serve`, plus icon and the old
      "Dienstbuch" names) and a `uv tool` install; the app shows a hint "Dienstwerk 1 ist auf diesem Gerät noch
      eingerichtet" with "Alten Starter entfernen", the `uv tool uninstall dienstwerk` command and "Nicht mehr
      anzeigen" (remembered in `desktop.toml`). Never on a test installation (own `DIENSTWERK_CONFIG_DIR`), never
      deleting anything without a click. Guide chapter "Umstieg von Dienstwerk 1" step by step.
      Note for F2: the owner's 1.x is an editable `uv tool` install of this working copy (`src/`) – archive the
      Python code only after the switch.
- [x] **F2 Release**: fixtures for the 2.0 schema, compatibility tests green against all earlier fixtures, tag `v2.0.0`,
      Python code archived.
      *As built:* frozen schema 6 sample (`tests/fixtures/schema_v6.sqlite`, `export_v6.json`, `expected_v6.json`,
      written by 2.0.0 with `cargo run -p dienstwerk-core --example make_fixture` from the newest sample plus payer
      contacts and the mail settings – made-up data only); all compatibility tests include it. Version 2.0.0
      everywhere. Python 1.x archived in `archive/python-1.x/` (code, tests, `pyproject.toml`, `uv.lock`,
      `TESTING.md`, its README, the Rust comparison tests with their Python helpers); the shared assets moved to the
      Rust side (`crates/dienstwerk-core/migrations/` 0001–0006, `crates/dienstwerk-core/forms/<id>/spec.toml`;
      developers keep the diocese's forms next to them). pytest, the 1.x comparison and the conformance gate left
      `scripts/check.sh` and CI. Tag `v2.0.0` (decided by the owner: straight to 2.0.0).
---

## 10a. After 2.0

- [x] **G1 In advance** (requested by the owner on 2026-12-08: a payer wants all Q4 requests by 22 December): option
      "Im Voraus" for new requests (quarterly, monthly and two-day forms before their time frame has passed), payments
      in advance, and everything in advance visibly marked until it no longer is.
      *As built:* separate from "Notfall", which still only concerns overlaps. No schema change – derived from the
      dates (DESIGN.md §8.5). Also reachable from the overview's quarter countdown and from the list "Noch nicht
      anforderbar". The overview now starts with the running year, not with the newest one (services entered ahead
      for January would otherwise hide it).
      Released as 2.1.0 (schema 6 unchanged, so 2.0 and 2.1 can share a data set).

Requested by the owner on 2026-12-09 for the next version (all suggestions accepted):

- [x] **G2 Window and keys:** the window starts maximised and remembers its size (`desktop.toml`), F11 toggles
      full screen; menu entries are buttons with the current page filled in; "bezahlt ✓" became a button "Als
      bezahlt markieren"; shortcuts Strg+N/S/F, Alt+1…5, Esc, F1, Strg+Plus/Minus/0 (Help → Tastenkürzel).
- [x] **G3 Several services at once:** checkbox column and a bar in the services list – one request, one payment,
      or the trash for all ticked services (DESIGN.md §7.3).
- [x] **G4 Today:** one colour and the badge "heute" for what concerns today, dashed and "im Voraus erfasst" when
      it was entered on an earlier day; the overview collects what was entered in advance and has come to pass
      until "Alles geprüft" (DESIGN.md §8.5).
- [x] **G5 Undo and redo** of every change of the session: ↶/↷ in the header, Strg+Z, Strg+Y / Strg+Umschalt+Z
      (in text fields Strg+Z stays the field's own). Three-way merge, so later changes and other devices' data
      stay (DESIGN.md §5.5).
- [x] **G6 Extras:** series of services, time filter ("im Voraus", "heute", "inzwischen eingetreten"), copy a
      service, month calendar, CSV export of the filtered list, optional notice of new versions (off by default;
      DESIGN.md §7.4).

G2–G6 released as 2.2.0 (schema 6 unchanged, so 2.0, 2.1 and 2.2 can share a data set).

Requested by the owner after using 2.2.0:

- [x] **H1 Feedback on 2.2.0:** the menu buttons and calendar entries were white on white in light mode (a window
      test now measures the contrast of all buttons on the main pages in both themes); a whole request can be marked as paid,
      today or on a given day (DESIGN.md §7.3); the monthly chart switches between amount and number of services
      and also stands above the services list, for the filtered services (DESIGN.md §7.4).

H1 released as 2.3.0 (schema 6 unchanged, so 2.0 to 2.3 can share a data set).

---

## 11. Working method (for Claude)

- **One milestone at a time**, on a branch `m/<milestone>` in the local repository, merged into `main` once the
  milestone is done (tests green, docs updated, this file ticked off).
- **Definition of done for every milestone**: tests for the new behaviour written *first*; full suite green; lints and
  `cargo deny` clean (from phase B on); `TESTING.md` gets a section for what you should try; visual check of every
  changed screen (screenshots); `DESIGN.md` updated.
- **Releases** (1.2, 2.0-alpha/beta/rc, 2.0): commit, tag and frozen fixtures only after your OK.
- **Data safety first**: no milestone may change the data folder format without a migration, a fixture and a
  compatibility test. Before risky migrations, a backup is automatic (existing mechanism).
- **Questions** go into §2 of this file and are asked before the blocked milestone starts.
