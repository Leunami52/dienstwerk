# Dienstwerk — Design

A personal system for tracking paid church services (organ duty), payment requests and
received payments, with archival check-outs and automatic generation of the Diözese Linz
"kleines Freiwilligenpauschale" monthly form.

> **Note (2.0):** this document describes the design as built for 1.x (Python, `src/dienstwerk/…` – now in
> `archive/python-1.x/`). Dienstwerk 2.0 ports it to Rust and a desktop app with the same data model, sync and
> rules; what 2.0 changed or added is recorded in [ROADMAP.md](ROADMAP.md) (decisions D1–D11 and the as-built
> notes of every milestone).

Status: **v1.2** (2026-11-26, schema version 5): rename to Dienstwerk (§9.1), form rules (§8.5), two-day forms (§8.1), file names per form type, server ends with the browser (§8.6). **v1.1** (2026-11-26, schema version 4): quarterly forms, quarter reminders, per-payer limits, German date/time input. v1.0 released 2026-11-24 (schema 3); decisions recorded in §12. Renamed from "Dienstbuch" to **Dienstwerk** on 2026-11-26 (see §9.1).

---

## 1. Goals and constraints

| # | Requirement (from INIT.md + follow-up) | How this design meets it |
|---|---|---|
| R1 | Record each service: running number, date, start time, venue, fee (default €20), requested?, paid? + when, notes, optional bank reference | `service` table + derived status (§4) |
| R2 | Assisted data entry plus a manual edit mode | Smart defaults and bulk flows (§7) |
| R3 | Search/analysis views (per venue, totals, …) | Web UI views (§7.4) |
| R4 | Bulk payments speed up entry | One `payment` linked to many services; "record payment" flow (§7.3) |
| R5 | Usable on several devices (laptops/desktops only; no phone, no server) | Local app, data in a synced folder (§3) |
| R6 | Data survives syncing. Syncthing now, possibly Proton Drive or Nextcloud later | Working-copy + atomic publish + 3-way merge; makes no assumptions about the sync tool (§5) |
| R7 | Future versions compatible, or migrated losslessly | Schema versioning, automatic migrations, versioned export format (§9) |
| R8 | Archival print-outs; "delta since last check-out", full, and combined check-outs | `checkout` + snapshots (§8.2) |
| R9 | Generate the monthly XLSX request form from selected services or check-outs | Template filler (§8.1) |
| R10 | Payers are currently the small entities (Pfarrteilgemeinden) inside the large parishes; **this may change** | Payer stored per service, venue only supplies a default (§4.2) |
| R11 | Running numbers are **fixed** once assigned | `service.number`, never reused or renumbered automatically (§4.3) |
| R12 | Import paper records via CSV, with a formatting guide | CSV importer (§10) and [CSV_IMPORT_GUIDE.md](CSV_IMPORT_GUIDE.md) |
| R13 | Services paid in cash without the form have no daily/yearly limit | `service.settlement` (§4.5) |

Non-goals (for now): phone access, multi-user, hosted server, direct bank API access.

Expected volume: roughly 50–150 services per year. Performance doesn't matter. Robustness,
transparency and simplicity do.

---

## 2. Domain rules learned from the official form

From `Monat_Formular_kleines_Freiwilligenpauschale_Diözese-Linz.xlsx`:

1. **One form = one payer × one calendar month.** Example file name: `Muster_Eidenberg_2026_Jul.xlsx`.
   There is also a **quarterly form** ("QUARTALS-Aufzeichnung", 1–8 Tage): one per payer × quarter, 8 rows of
   date + amount (left column B11–B14, then right column O11–O14), no month/year fields, same personal-data
   cells and checkboxes. **It is preferred** (§8.1).
2. **Amounts are entered per calendar day, not per service.** Several services on the same day for the
   same payer are summed into one day cell.
3. **Legal limits** (printed on the form, enforced by its cell validation; applied **per payer** by default,
   or for all payers together – setting `limit_scope`, §8.4): **max €30 per day**,
   **max €1,000 per calendar year** (kleines Freiwilligenpauschale). Both values are stored as
   settings, because the law may change.
4. The form asks for personal data (name, social security number, birth date, address, IBAN, optional BIC),
   the activity ("Tätigkeit", e.g. *Organist:in*), month, year, payment method (cash / transfer),
   date and signature.
5. The template contains **form-control checkboxes (4), VML drawings and an embedded logo image**.
   Common XLSX libraries (openpyxl) drop form controls when they save a file, so the generator must patch the
   file's XML directly and leave everything else byte-identical (§8.1).
6. Payment may be **cash** ("Betrag bar erhalten am") or **bank transfer**. Not every payment has a bank reference.
7. **Not every service goes through the form** (decision 2026-11-24). Services paid in cash directly, without
   the form, are outside the Freiwilligenpauschale: **no daily or yearly limit**, never on a request form.
   See §4.5.

---

## 3. Architecture overview

```
┌──────────────────────── each device (Linux laptop/desktop) ────────────────────────┐
│                                                                                     │
│  Browser ──HTTP──▶ dienstwerk (Python, Flask, localhost only)                       │
│                       │                                                             │
│                       ├─ domain logic (services, requests, payments, checkouts)     │
│                       ├─ SQLite working copy   ~/.local/share/dienstwerk/           │
│                       │      working.sqlite  base.sqlite  device.toml               │
│                       ├─ personal profile      ~/.config/dienstwerk/profile.toml    │
│                       └─ sync layer ──atomic publish / pull / merge──┐              │
│                                                                      ▼              │
│                                    synced data folder (Syncthing / Nextcloud / …)   │
└──────────────────────────────────────────────────────────────────────┼──────────────┘
                                                                       ▼
                                                     other devices (same layout)
```

### 3.1 Technology choices

| Concern | Choice | Reason |
|---|---|---|
| Language | Python ≥ 3.12 (3.14 on this machine) | Good libraries for everything needed. `uuid.uuid7()` on 3.14 |
| Packaging | `uv` (`uv tool install` from the git repo) | One command per device to install or upgrade |
| Storage | SQLite via stdlib `sqlite3`, **no ORM** | One file, mature, transparent. Plain-SQL migrations |
| UI | Flask + Jinja2 templates, Pico.css (vendored), ~100 lines of vanilla JS | No JS build chain; works offline and without JS |
| PDF | WeasyPrint (HTML/CSS → PDF, with file attachments) | Reuses Jinja templates; pango is already installed |
| QR codes | segno (create), zxing-cpp + pypdfium2 + Pillow (read from scans/photos), pypdf (read attachments) | Check-outs restorable from paper; all have binary wheels |
| XLSX | `zipfile` + `lxml`, patching the template's XML | Keeps checkboxes/images/validation intact |
| Config | TOML (`tomllib`) | Human-editable |
| Tests | pytest | Merge, migration and form-generation logic must be tested |

Launch: `dienstwerk serve` starts the server on `127.0.0.1:<port>` and opens the browser. A `.desktop`
file provides a menu entry. The CLI also offers `import`, `export`, `checkout`, `sync`, `migrate`,
`doctor` (integrity check).

### 3.2 Repository layout (planned)

```
dienstwerk/
  pyproject.toml
  DESIGN.md  CSV_IMPORT_GUIDE.md  csv-templates/
  src/dienstwerk/
    cli.py  config.py
    db/        connection.py  migrate.py  migrations/0001_initial.sql …
    sync/      store.py (working copy, pull/publish)  merge.py (3-way merge)  conflicts.py
    domain/    services.py  requests.py  payments.py  checkouts.py  rules.py (limits, warnings)  status.py
    io/        csv_import.py  csv_export.py  json_export.py
    forms/     xlsx_filler.py  templates/linz_kfp_v1/{template.xlsx, spec.toml}
    reports/   pdf.py  templates/*.html
    web/       app.py  views/  templates/  static/
  tests/       fixtures/ (sample DBs + exports of every released schema version)
```

---

## 4. Data model

### 4.1 Conventions

- **Primary keys are UUIDs** (TEXT, UUIDv7 where available). Rows created on different devices never
  collide, and merging is safe.
- **Money is stored as integer cents** (`2000` = €20.00). No floating-point rounding.
- Dates: `TEXT 'YYYY-MM-DD'`. Times: `TEXT 'HH:MM'`. Timestamps: `TEXT` UTC ISO-8601 `…Z`.
- Every entity table has `created_at`, `updated_at`, `deleted_at`. **Deletes are soft deletes (tombstones)**,
  so merges can tell "deleted" from "never existed", and accidental deletes can be undone.
- **Status values are derived, never stored**, so they can't contradict each other (§4.4).
- Schema version: `PRAGMA user_version`.

### 4.2 Entities

```
payer ──< venue (default payer)
payer ──< service >── venue
service >── payment            (many services, one payment)
service >──< pay_request       (via request_item; normally one, several only for emergency re-requests)
service >──< checkout          (via checkout_item, with frozen snapshot)
```

**payer**: the legal entity named on the form, which pays (currently the small entity / Pfarrteilgemeinde).
`parent_id` can point to the large parish for reporting. This lets us model "paid by the large parish"
later without changing the schema.

**venue**: the church where you play. It carries **defaults only**: default payer, default fee,
default start time, municipality.

**service**: one job. It stores **its own `payer_id` and `fee_cents`**, copied from the venue's defaults
when the service is created. If a venue's paying entity changes in the future, you change the venue's
default payer: new services pick up the new payer, and old services and old forms stay correct (R10).

### 4.3 Schema (migration `0001_initial.sql`; `0002` adds `pay_request.form_json`; `0003` adds `service.settlement`, `venue.default_settlement`)

```sql
-- Dataset identity and sync bookkeeping (single-row key/value)
CREATE TABLE meta (
  key   TEXT PRIMARY KEY,         -- app_id, dataset_id, generation, parent_generation,
  value TEXT NOT NULL             -- written_by_device, written_at, app_version
);

-- Synced settings: default fee, legal limits, file-name pattern, activity text, …
CREATE TABLE setting (
  key        TEXT PRIMARY KEY,
  value      TEXT NOT NULL,       -- JSON-encoded
  updated_at TEXT NOT NULL
);

CREATE TABLE payer (
  id                TEXT PRIMARY KEY,
  name              TEXT NOT NULL,                 -- 'Pfarrteilgemeinde Eidenberg'
  short_name        TEXT NOT NULL,                 -- 'Eidenberg'  (used in file names)
  parent_id         TEXT REFERENCES payer(id),     -- larger parish, optional
  default_fee_cents INTEGER CHECK (default_fee_cents >= 0),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  note              TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE UNIQUE INDEX ux_payer_short ON payer(short_name) WHERE deleted_at IS NULL;

CREATE TABLE venue (
  id                TEXT PRIMARY KEY,
  name              TEXT NOT NULL,                 -- 'Eidenberg' (as written on paper)
  full_name         TEXT,                          -- 'Pfarrkirche Eidenberg'
  municipality      TEXT,
  default_payer_id  TEXT NOT NULL REFERENCES payer(id),
  default_fee_cents INTEGER CHECK (default_fee_cents >= 0),   -- overrides payer default
  default_time      TEXT CHECK (default_time IS NULL OR default_time GLOB '[0-2][0-9]:[0-5][0-9]'),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  note              TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE UNIQUE INDEX ux_venue_name ON venue(name) WHERE deleted_at IS NULL;

CREATE TABLE payment (
  id           TEXT PRIMARY KEY,
  received_on  TEXT,                               -- NULL only for imported "paid, date unknown"
  amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0),
  method       TEXT NOT NULL DEFAULT 'transfer' CHECK (method IN ('transfer','cash','unknown')),
  payer_id     TEXT REFERENCES payer(id),
  reference    TEXT,                               -- Zahlungsreferenz / Verwendungszweck / bank booking id
  origin       TEXT NOT NULL DEFAULT 'manual' CHECK (origin IN ('manual','imported')),
  note         TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE service (
  id          TEXT PRIMARY KEY,
  number      INTEGER NOT NULL UNIQUE CHECK (number > 0),   -- fixed running number, never reused
  date        TEXT NOT NULL CHECK (date GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
  start_time  TEXT CHECK (start_time IS NULL OR start_time GLOB '[0-2][0-9]:[0-5][0-9]'),
  venue_id    TEXT NOT NULL REFERENCES venue(id),
  payer_id    TEXT NOT NULL REFERENCES payer(id),
  fee_cents   INTEGER NOT NULL CHECK (fee_cents >= 0),
  payment_id  TEXT REFERENCES payment(id),
  note        TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_service_date  ON service(date);
CREATE INDEX ix_service_venue ON service(venue_id);
CREATE INDEX ix_service_payer ON service(payer_id);

CREATE TABLE pay_request (                        -- one form = one payer × one month
  id            TEXT PRIMARY KEY,
  number        INTEGER NOT NULL UNIQUE,           -- running request number
  payer_id      TEXT NOT NULL REFERENCES payer(id),
  period        TEXT NOT NULL CHECK (period GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
  status        TEXT NOT NULL CHECK (status IN ('draft','submitted','void')),
  submitted_on  TEXT,                              -- NULL while draft, or imported with unknown date
  origin        TEXT NOT NULL CHECK (origin IN ('generated','manual','imported')),
  file_name     TEXT,                              -- relative to data folder
  file_sha256   TEXT,
  template_id   TEXT,                              -- e.g. 'linz_kfp_v1'
  note          TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE request_item (
  request_id   TEXT NOT NULL REFERENCES pay_request(id),
  service_id   TEXT NOT NULL REFERENCES service(id),
  amount_cents INTEGER NOT NULL,                   -- as written on the form
  created_at   TEXT NOT NULL,
  PRIMARY KEY (request_id, service_id)
);

CREATE TABLE checkout (
  id                  TEXT PRIMARY KEY,
  number              INTEGER NOT NULL UNIQUE,
  kind                TEXT NOT NULL CHECK (kind IN ('full','delta','combined')),
  source_checkout_ids TEXT,                        -- JSON array, for 'combined'
  file_name           TEXT NOT NULL,
  file_sha256         TEXT NOT NULL,
  note                TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE checkout_item (
  checkout_id   TEXT NOT NULL REFERENCES checkout(id),
  service_id    TEXT NOT NULL REFERENCES service(id),
  change        TEXT NOT NULL CHECK (change IN ('new','changed','removed','unchanged')),
  snapshot_json TEXT NOT NULL,                     -- the row exactly as printed
  snapshot_hash TEXT NOT NULL,                     -- sha256 of canonical snapshot_json
  PRIMARY KEY (checkout_id, service_id)
);

-- Every published version ("generation") with its parents; merged by set union.
-- Used to find the common ancestor for 3-way merges and to detect lost publishes.
CREATE TABLE generation_log (
  id         TEXT PRIMARY KEY,
  parent_id  TEXT,
  merged_ids TEXT,                                 -- JSON array of generations merged into this one
  device     TEXT NOT NULL,
  written_at TEXT NOT NULL
);

-- What sync merges did, shown in the UI until acknowledged
CREATE TABLE merge_log (
  id           TEXT PRIMARY KEY,
  happened_at  TEXT NOT NULL,
  device       TEXT NOT NULL,
  details_json TEXT NOT NULL,                      -- renumberings, field conflicts, resolutions
  acknowledged INTEGER NOT NULL DEFAULT 0
);
```

**Running numbers (R11).** A new service gets `max(number) + 1`, counting soft-deleted services too, so a
number is never reused. Imported paper records keep their paper numbers. Gaps are allowed. A service added
retroactively (an old date) gets the next number, just like on paper: the number reflects the order
of entry, not chronology. The number can only be changed with an explicit admin action, never
automatically, except in the merge collision case (§5.4), which is logged and shown to you.

### 4.5 Settlement: through the form or cash without it (migration `0003`)

`service.settlement` is `'form'` (default) or `'cash'`. `venue.default_settlement` pre-fills it for new
services (e.g. a church that always pays cash), and each service can override it. This is a property of the
service known at entry time. It is deliberately **not** derived from `payment.method`, because a form amount
can also be paid out in cash (the form's "Betrag bar erhalten" box) and still counts towards the limit.

Cash services:
- are ignored by every limit computation: daily-limit dialog, live warnings, import, `doctor`, overview. The
  yearly limit by payment date ignores payments that cover only cash services.
- can't be selected for request forms, and appear directly under *Zahlung erfassen* (group "Bar, ohne Formular").
  *bezahlt ✓* records them with method `cash`.
- show a "bar" marker in the list, which can be filtered by *Abrechnung*. The overview shows their sum separately.

The daily-limit dialog offers *"Bar, ohne Formular – voller Betrag, kein Limit"* as a further option, and the
overview/preview offer "… war bar, ohne Formular" for each open service of an over-limit day.

### 4.4 Derived status

Defined as SQL view `v_service` (non-deleted services, joined with payer, venue, payment, request info):

| Status | Condition (first match wins) | Shown as |
|---|---|---|
| `settled` | `fee_cents = 0` | "paid, no pay date" (your INIT rule) |
| `paid` | `payment_id` set (non-deleted payment) | paid on `payment.received_on` |
| `requested` | in a non-void request with status `submitted` | requested on `submitted_on` |
| `draft` | in a `draft` request only | form generated, not yet submitted |
| `open` | otherwise | not yet requested |

Also derived: `requested_on`, `paid_on`, `payment_reference`, `request_number`.

---

## 5. Storage and sync design (R5, R6)

### 5.1 Principle

The app **never opens the database in the synced folder directly**. The sync tool could replace the file
under an open connection, or upload a half-written file, and either can corrupt it. Instead:

- The app works on a **local working copy** (`~/.local/share/dienstwerk/working.sqlite`).
- After every committed change it **publishes** a consistent copy to the synced folder by
  *write temp file → fsync → atomic rename*. The sync tool only ever sees complete files.
- It keeps **`base.sqlite`**, the last version it pulled or published, so it can do a **3-way merge** when
  another device has published in the meantime.

The only assumption about the sync tool is that it syncs whole files and may produce conflict copies.
This holds for Syncthing, Nextcloud and Proton Drive alike, so switching tools later just means pointing
`data_dir` at the new folder.

### 5.2 Synced data folder layout

```
<data_dir>/                       e.g. ~/Sync/Dienstwerk/
  dienstwerk.sqlite               canonical database (only ever replaced atomically)
  export/
    dienstwerk.json               full canonical JSON export, rewritten on each publish (readable, diffable)
    services.csv                  same format as the import CSV (round-trip)
  requests/2026/                  generated XLSX forms
    Muster_Eidenberg_2026_Jul.xlsx
  checkouts/2026/                 archival PDFs + JSON manifests
    checkout-0007-delta-2026-11-23.pdf
    checkout-0007-delta-2026-11-23.json
  history/                        compressed DB snapshots (see retention below)
    2026/11/dienstwerk-20261123T194501Z-<gen>.sqlite.gz
    merged/                       conflict copies after they were merged in
```

Local, not synced:

```
~/.local/share/dienstwerk/  working.sqlite  base.sqlite  device.toml (device_id, device_name)
~/.config/dienstwerk/       config.toml (data_dir, port)   profile.toml (personal data, §6)
```

### 5.3 Pull / publish algorithm

Every published database carries in `meta` a `generation` (a new UUID per publish), `parent_generation`,
`written_by_device` and `written_at`.

```
sync()  — at startup, when the browser tab regains focus, and before every write:
  C = canonical file in data_dir
  if C.generation == base.generation:            nothing new
  elif working == base (no unpublished changes): pull  (copy C → working, C → base)
  else:                                          working = merge3(base, working, C); base = C
  for each conflict copy X in data_dir:          (see detection below)
      working = merge3(find_base(X), working, X); move X → history/merged/
  migrate working/base/X to current schema first if they are older (§9)

publish()  — after every committed change:
  sync()                                          re-check for newer canonical file
  backup working → data_dir/.dienstwerk.sqlite.tmp (SQLite online backup API), fsync
  rename tmp → dienstwerk.sqlite                  atomic
  base = working; write export/*.json/*.csv; write history snapshot
```

If the data folder is unavailable (not mounted, disk full), changes stay in the working copy, the UI
shows an "unpublished changes" banner, and the next `sync()` publishes them.

**Conflict copy detection, based on content rather than file name:** any non-hidden file at the top level
of `data_dir` that starts with the SQLite file header, other than the canonical one, whose
`meta.app_id` is `'dienstwerk'` (or the legacy `'dienstbuch'`) and whose `dataset_id` matches. This catches Syncthing's `*.sync-conflict-*`,
Nextcloud's `(conflicted copy …)` and any other tool's naming. Hidden files are skipped, because sync tools
use them for partial downloads. Merged copies are moved to `history/merged/`.

**Common ancestor:** every publish appends a row to `generation_log` (parent + merged generations), and this
table is merged by union. The base for a merge is the most recent generation both sides descend from. It is
found locally (`base.sqlite`) or in `history/`. If it isn't found, the merge falls back to 2-way, decided by
`updated_at`.

**Lost-publish recovery:** a sync tool that silently overwrites instead of creating conflict copies could
drop a publish. Every publish also leaves a uniquely named history snapshot, so the app treats any snapshot
whose generation isn't in its `generation_log` (and is older than 15 minutes, to give the canonical file time
to arrive) as an orphan and merges it in.

**History retention:** every snapshot from the last 30 days, one per day for a year, one per month
forever. Snapshots not yet integrated (orphans) are never pruned. The database is well under 1 MB, so this
costs little and doubles as a backup.

**Local lock:** a lock file in the state directory stops two app processes on the same device (e.g. CLI and
web UI) from syncing at the same time.

### 5.4 Merge rules (`merge3(base, mine, theirs)`)

Per table, per row (matched by primary key), per column:

| Situation | Result |
|---|---|
| Row new on one side only | insert |
| Row changed on one side only | take that side |
| Same column changed on both sides, same value | fine |
| Same column changed on both sides, different values | take the newer `updated_at`, **log a conflict** in `merge_log` |
| Soft-deleted on one side, unchanged on the other | deleted |
| Soft-deleted on one side, edited on the other | keep edit + deletion flag cleared, **log** |
| Two *new* services with the same `number` (both devices offline) | the later-created one gets the next free number; **logged and shown prominently** |
| Same for `pay_request.number` / `checkout.number` | same treatment |
| Link tables (`request_item`, `checkout_item`), `generation_log`, `merge_log` | set union (rows are effectively append-only) |
| Two non-deleted payers with the same `short_name`, or venues with the same `name` (created on both devices offline) | combined: the older/already-published one stays, references are moved to it, the duplicate is soft-deleted; **logged** |

A banner in the UI lists unacknowledged `merge_log` entries. With one person using one device at a time,
merges should be rare. They exist so that nothing is ever lost silently.

### 5.5 Undo and redo (2.2)

`Store::transaction` keeps a copy of the working database from just before and just after each change (in the
store's `tmp/` folder, at most 100 steps). **Undo** is `merge3` into the current working copy with *after* as
the base and *before* as the other side; **redo** is the same with the roles swapped. So exactly that change is
reverted, and later changes (including other devices' data merged in since) stay; the result is published like
any change. A step's label is derived from the difference ("Dienst Nr. 12 angelegt", "2 Dienste gelöscht
(Nr. 3, 4)"; `sync/undo.rs`). Form files of requests that disappear on undo are moved to `tmp/` when they still
match their `file_sha256`, and put back on redo. Not covered: e-mails sent, check-out PDFs, the profile and
device settings. The history lives as long as the store: closing the window or switching data sets ends it.

---

## 6. Personal data

`~/.config/dienstwerk/profile.toml`, kept **per device and outside the synced database and all exports
and check-outs**:

```toml
surname        = "…"
given_name     = "…"
svnr           = "…"        # Sozialversicherungsnummer
birth_date     = "TT.MM.JJJJ"
address        = "…"
iban           = "…"
bic            = ""         # optional
payment_method = "transfer" # default checkbox on the form
signature_name = "…"        # typed into the signature field
```

The activity text ("Tätigkeit") isn't personal data. It's the synced setting `form.activity` (§12).

It is edited in the UI under *Einstellungen → Persönliche Daten* (file mode 600). The IBAN checksum is
validated (an error blocks saving). The Austrian social security number's check digit, and its match with
the birth date, only produce warnings, because foreign numbers exist.

You enter it once on each device (or copy the file). Generated XLSX forms do contain this data and live in the synced
`requests/` folder. That's acceptable for a private sync, but the data folder must never be pushed to a
public git remote.

---

## 7. User interface

The app runs in the browser at `127.0.0.1` (`dienstwerk serve`). It is server-rendered, with a little
vanilla JavaScript for convenience (pre-filling, live warnings, picking up other devices' changes when the tab
regains focus). Everything also works without JavaScript, and fully offline. POST requests need a per-session
CSRF token, and the server only accepts its own `Host` header. Requests are handled one at a time, each under
the store's lock.

### 7.1 Quick entry (assisted)

A form at the top of the service list. Defaults:

| Field | Default |
|---|---|
| Nr. | next free number (shown, read-only) |
| Date | today. In **batch mode** ("save & next") the last entered date is kept |
| Venue | most recently used; dropdown sorted by frequency |
| Start time | venue's `default_time`, else last time used at that venue |
| Payer | venue's default payer (shown; changeable) |
| Fee | venue default → payer default → global default (€20) |
| Note | empty |

Live warnings: day total above €30, likely duplicate (same date + venue + time), date in the future,
yearly total approaching (≥ 90 %) or exceeding €1,000.

**Daily-limit dialog.** If saving a service (new or edited) would push a day above €30, the app asks before
saving:

1. **Recommended: move a service to the previous day.** It prefers a night/early service ("…nacht", "Vigil",
   "Mette" in the note, or a start before 07:00), e.g. *"„Osternacht“ auf Samstag, 19.04.2025 verschieben"*.
   This is only offered for services that are not yet requested/paid, and only if the previous day stays
   within the limit. Moving a different service is possible behind "Anderen Dienst verschieben …".
2. **Keep it on the same day**, with a clear warning: *"Dann gibt es für diesen Tag insgesamt nur 30,00 € –
   also 10,00 € weniger."* The service's fee is reduced to what will actually be paid, so requests and
   payment checks stay consistent.
3. Back to editing.

The CSV import, `dienstwerk doctor` and the overview page show the same advice for existing data.

### 7.2 Manual edit mode

Every field of every record can be edited, including retroactively creating requests and payments with
any date. Soft-deleted records appear in a "trash" view and can be restored.

### 7.3 Bulk flows

- **Record payment (R4).** Pick a payer (optional). The app lists its `requested` services, grouped by
  request (and `open` ones behind a toggle). Ticking a request ticks all its services. Enter the received
  date (default **today**), amount (default **= sum of ticked services**), method, reference. Saving creates
  one `payment` linked to all ticked services, and **warns if the amount ≠ sum** (catches underpayment).
- **Quick "paid" checkbox** in the list: creates a single-service payment dated today (undoable). Since 2.2 a
  button "Als bezahlt markieren".
- **Several services at once (2.2):** a checkbox column in the services list (the header ticks all shown) and a
  bar for the ticked ones: one request for them (the request page shows only these and says why any can't go on
  a form), one payment, or move them to the trash together (with undo).
- **Correcting a payment afterwards** (payment page): remove services, or *add* services. Unpaid ones are
  offered by default, grouped by request. With the toggle "auch Dienste aus anderen Zahlungen", services of
  other payments can be **moved** here. Moving never happens without that explicit toggle (the server checks
  it too). The received amount stays as entered. If it no longer matches the sum of the services, a warning
  appears with a one-click "Betrag auf Summe setzen". Payments left without services are pointed out, but not
  deleted automatically. Each payment's payer is kept in line with its services (one payer, or "mehrere").
- **Request paid as a whole** ("Als bezahlt markieren …" in the requests list and on the request's page; since H1):
  asks only for the day (today is filled in) and records one payment over the sum of the request's services that
  are not paid yet, not deleted and not free of charge (`payments::record_request`), with the payment method of
  the profile. Drafts are allowed (with a hint), void requests are not. Another amount or only some of the
  services: a link leads to the payment form with the request preselected.
- **Generate request forms**: see §8.1.
- **Mark requested manually**: for forms filled out by hand; creates a `manual` request, submitted today.

### 7.4 Views

- **Services**: filterable by year, month, venue, payer, status, and full-text search in notes. Sortable.
  The footer shows count and sums (total, open, requested, paid). Since 2.2 also by time compared with today
  (`entry::When`: in advance, today, entered in advance and arrived), as a month calendar (same filters; the
  calendar always shows one month), and exportable: the filtered rows as CSV in the import format
  (`csv_export::services_csv_of`). A service can be copied into a new entry (only the date is new); "Als Serie
  speichern" creates the service every 1–4 weeks up to a last day (at most 120) in one transaction – one undo
  step; the daily limit is reported afterwards, not asked about.
- **Dashboard**: totals overall and per year. Earned vs. requested vs. paid vs. outstanding. Table per venue
  and per payer (count, sum, last service). Monthly bar chart (`MonthChart.svelte`): amount or number of services,
  one at a time, as they have different scales. The same chart stands above the services list and counts the
  filtered services (`lib/months.ts`; over several years from the first to the last month, empty ones included). Legal limits: yearly sum by service date and
  by payment date against €1,000.
- **Venue / payer detail**: all services there, plus statistics.
- **Requests**, **Payments**, **Check-outs**: lists with links to the files and linked services.
- **Settings**: venues, payers, defaults, limits, file-name pattern; profile check ("profile.toml found / missing fields").
- **Sync status**: device, last publish, unpublished changes, merge log.
- **New versions (2.2, off by default):** per device (`update_check` in `desktop.toml`); when on, the window asks
  GitHub's API for the latest release once per start (`lib/update.ts`, a plain `fetch`; the CSP allows only
  `https://api.github.com` besides the program) and shows a note if it is newer. The program itself has no HTTP
  client; switched off, Dienstwerk makes no internet connection.

UI strings live in one place so the language (English/German) can be switched easily.

---

## 8. Outputs

### 8.1 Request form generation (R9)

**Which form (1.1, rules from 1.2 in §8.5):** services of a quarter that has **already ended** go on the
**quarterly form**; services of an ended month of the running quarter on the monthly form ("Formular:
automatisch"; can be overridden to always monthly or always quarterly). A form is only possible once its time
frame has passed, and time frames of one venue must not overlap (§8.5). A quarterly form holds up to **8 days**. More days are split **chronologically** into several forms,
"Teil 1", "Teil 2" … Rows are always in date order, and several services of one day share a row (day sum). File
names follow the monthly pattern with `{mon}` = `Q1`…`Q4`, plus `_Teil1`… when split, e.g.
`Muster_Eidenberg_2026_Q1_Teil1.xlsx`. Requests store `form_type` ('month'|'quarter'), `part`/`parts`
(migration `0004`), with `period` = first month of the quarter. The quarterly template is
`forms/templates/linz_kfp_q_v1/` (verified against `Muster_Eidenberg_2026_Jän-Mär.xlsx`). Its date
cells are pre-formatted `mm-dd-yy`, so dates are written as text `TT.MM.JJJJ`, as in the example.

**Two-day form (1.2):** "Aufzeichnung über Einsätze" for **1–2 services**, one row per service (two services of
one day = two rows with the same date). Only used when chosen explicitly ("Formular: 2-Tage-Formular") or when
a month is locked to it (§8.5). Services of one payer and month are paired **chronologically**. Every two-day
form gets a **running number per payer and year** (`seq`, shown as `2T07`; voided ones keep theirs), stored in
`pay_request.seq` with `form_type = 'twoday'` and `period` = the month (migration `0005`, which rebuilds
`pay_request` because SQLite can't change a CHECK constraint). File name setting `form.filename_twoday`, default
`{surname}_{payer_short}_{dates}_{seq}.xlsx` → `Muster_Eidenberg_12.06.2026_2T07.xlsx`, or
`…_07.06.2026+12.06.2026_2T08.xlsx` for two days (one date if both services are on the same day). Template
`forms/templates/linz_kfp_2t_v1/`: dates B11/B12 (text), amounts I11/I12, total M13, IBAN E24, BIC E26, date
B29, signature Q29; same checkbox mapping as the other forms. Verified cell by cell against
`Muster_Eidenberg_12.06.2026.xlsx`.

1. **Selection.** Pick services manually or by filter (payer, year); "all services from check-out(s) #…"
   follows with M4. All open services are pre-ticked. Only `open` services can be selected by default. An **emergency toggle** also allows `draft`/`requested` ones.
   `settled` (€0) services are always excluded.
2. **Grouping.** Group by `(payer, year-month of service date)`, one file per group. A preview shows each
   file with its day cells and total.
3. **Validation.** Day sum > €30 (only possible in imported or legacy data) → the preview shows the advice
   with the same two fixes as at entry (§7.1): move the recommended service to the previous day, or reduce
   its fee. Both lead back to the selection. The form is generated only once every day is within the limit;
   the official form rejects anything else. Missing profile fields → blocked with a list of what's missing.
   As an alternative to generating, "Nur als angefordert markieren" records services as requested on a form
   filled out by hand (origin `manual`, no file).
4. **Filling.** Copy the template, patch `xl/worksheets/sheet1.xml`: personal data, activity, month (German
   name, e.g. "Juli"), year, day amounts, checkboxes (confirmation + payment method, in both
   `xl/ctrlProps/*.xml` and the VML drawing), signature date (default today) and name. Write the computed
   total as the cached value of the total formula and set `fullCalcOnLoad="1"` in `workbook.xml`. Nothing
   else in the file is touched.
5. **File name.** One pattern per form type (1.2; `domain/filenames.py`), placeholders checked per type and an
   example shown under each field in the settings:
   - monthly `form.filename_month`, default `{surname}_{payer_short}_{year}_{mon}.xlsx` (`{mon}` Jän…Dez, `{month}` 01…12);
   - quarterly `form.filename_quarter`, default `{surname}_{payer_short}_{year}_{quarter}{part}.xlsx` (`{quarter}` Q1…Q4,
     `{part}` `_Teil1`… or empty; a split form always gets `_Teil<n>`, even without `{part}`);
   - two-day `form.filename_twoday`, default `{surname}_{payer_short}_{dates}_{seq}.xlsx` (`{dates}`, `{date1}`, `{date2}`,
     `{seq}` 2T01…).
   Common: `{surname}`, `{given_name}`, `{payer_short}`, `{year}`. A pattern stored by 1.1 under `form.filename_pattern`
   counts as the monthly pattern until that one is saved. Unsafe characters become "-". If the name already exists, a
   suffix `_2`, `_3` is added. Saved under `requests/<year>/`.
6. **Record.** A `pay_request` with status `draft` (+ `request_item`s with the amounts) is created, together
   with `form_json` (activity, sign date, payment method; added by migration `0002`). One click marks it
   `submitted` (date defaults to today). This can be undone ("zurücknehmen" → draft). `void` releases its
   services again (the file is kept). If a file is missing on a device, or got lost, *Datei neu erzeugen*
   recreates it from the stored amounts and options plus the current profile. If writing any file fails,
   the transaction is rolled back and the files already written are deleted.

**Checkboxes** (from the template's drawing anchors): *Kontrollkästchen 22* = confirmation 1)
(`ctrlProp4`), *26* = cash (`ctrlProp2`), *27* = bank transfer (`ctrlProp3`). *23* belongs to the paying office
and is never touched. The confirmation is always ticked, plus exactly one of cash/transfer. For cash, IBAN/BIC
stay empty.

**Verified** against the filled example `Muster_Eidenberg_2026_Jul.xlsx`. Regenerating it from its own
values gives identical cell values and checkbox states, and only five parts of the file differ from the blank
template (`workbook.xml`, `sheet1.xml`, the VML drawing, two `ctrlProp`s). LibreOffice renders the result
correctly. Strings are written as inline strings, so the shared-string table stays untouched.

**Template versioning.** Each template lives in `forms/templates/<template_id>/` with a `spec.toml`
containing the template's sha256 and the cell map. Day *d* → cell: rows 11–13 hold days 1–10, 11–20,
21–30 in columns D G J M P S V Y AB AE; day 31 → D14. Verified against the example: day 12 = G12,
day 26 = S13. If the diocese publishes a new template, it gets a new `template_id` and spec. The
generator refuses templates whose hash it doesn't know, so a changed layout can never be filled wrongly.

### 8.2 Check-outs (R8) – printable, and restorable from paper

A check-out is **one PDF that is both an archival printout and a data carrier**. It is stored under
`checkouts/<year>/checkout-NNNN-<kind>-<date>.pdf` (+ the same data as `.json`), and recorded in `checkout` /
`checkout_item` with a **frozen snapshot of every printed service**.

| Kind | Content |
|---|---|
| `delta` ("neu und geändert") | services whose current snapshot differs from their latest checked-out one: `new`, `changed` (e.g. paid in the meantime), `removed` |
| `full` ("vollständig") | all current services |
| `combined` ("Rekonstruktion") | rebuilt from the **stored snapshots** of selected earlier check-outs (newest per service wins), to replace lost printouts |

**Snapshot** (per service, canonical JSON, compared via `snapshot_hash`): number, date, time, fee, settlement,
note, deleted flag; venue (name, full name, municipality, default payer, settlement); payer (short, name,
parent); payment (key, date, amount, method, reference, note, payer); requests (number, payer, month, status,
submitted, origin, amount). Editing a payment therefore marks all its services as changed.

**Content of the PDF** (A4 landscape): services (changes highlighted in deltas), totals per year × payer,
requests, payments, venues & payers, page numbers, payload checksum in the footer. Then **data pages with QR
codes**.

**Payload** (`f: "dwco"`, legacy `"dbco"`; `v: 1`): a compact, self-contained JSON with the check-out header and lists of payers,
venues, requests, payments and services. Records are referenced by **printed, stable identifiers**: service
and request *numbers*, venue *names*, payer *short names*, and payment *keys* (the last 10 hex digits of the
payment UUID, printed in the payment table). The payload is carried three times:
1. embedded in the PDF as a file attachment (`dienstwerk-checkout-NNNN.json`),
2. as the `.json` file next to the PDF,
3. **printed as QR codes**: `base45(zlib(payload))` split into parts of 1,150 characters. Each code is
   `DW1:<no>:<part>/<parts>:<CRC32>:<data>` (legacy prefix `DB1` still read), entirely in QR alphanumeric mode, version ≈ 23, error correction M,
   printed 7 cm wide. Measured: 60 services fit into 2 codes, and they still decode from a 100–120 dpi scan.

**Restore** (*Import → Aus Check-out wiederherstellen*, `domain/restore.py`): accepts check-out PDFs (embedded
data), JSON files, scanned PDFs or photos/scans of the pages (QR codes are found automatically; pages without
codes are ignored), or QR texts pasted from a phone scanner app (any order, duplicates allowed). Several
check-outs at once are merged, and the newest one wins per record. Like the CSV import, it first only checks:
- **"Nur Fehlendes ergänzen"** (default): adds missing payers, venues, requests, payments and services, plus
  purely additive links (an unpaid service gets its restored payment, missing request entries). Nothing
  existing is changed.
- **"Auch Abweichungen übernehmen"**: additionally applies every listed difference, including deletions and
  un-deletions. The check-out's state wins.
Restored payments keep their printed key (the new UUID ends in it), so restoring the same check-out twice
changes nothing. A backup snapshot is taken before every restore.

**Requests from a check-out:** *Anforderung aus diesen Diensten* on a check-out's page pre-selects its services
(those still requestable).

### 8.3 Exports

- `export/dienstwerk.json`: complete dataset, versioned format (§9), deterministically sorted, so it
  diffs well and could be put in a (private) git repo.
- `export/services.csv`: same format as the import CSV, so a CSV round-trip is always possible.

---

## 9. Versioning, compatibility and migration (R7)

- **Schema version** = `PRAGMA user_version`. Migrations are numbered files `db/migrations/NNNN_name.sql`
  (or `.py` when data must be transformed), applied in order inside one transaction.
- **Before migrating**, a snapshot is written to `history/pre-migration-v<old>-<timestamp>.sqlite.gz`.
- Released migrations are **never edited**, only new ones are added.
- **Mixed versions across devices:** if device A has upgraded and published a newer schema, device B with an
  older app detects `user_version > supported`, opens **read-only** and asks you to upgrade
  (`uv tool upgrade dienstwerk`). An older DB is always migrated automatically.
- Before a 3-way merge, all three copies are migrated to the current schema.
- **Export format** `{"format": "dienstwerk-export", "format_version": N, "app_version": …, "data": {…}}`
  (exports from ≤ 1.1 carry `"dienstbuch-export"` and are still accepted).
  Every future version must be able to **import every older format version** (lossless re-creation of
  the database from an export is the ultimate escape hatch).
- **Tests:** `tests/fixtures/` keeps a sample DB and export from every released schema version. CI/pytest
  migrates each to the latest and checks that no data was lost.
- App versions follow semantic versioning. The schema version is independent.

### 9.1 Rename "Dienstbuch" → "Dienstwerk" (2026-11-26)

Until 1.1 the program was called *Dienstbuch*. Since then every name uses *Dienstwerk*: package and command
`dienstwerk`, per-device folders `~/.config/dienstwerk` and `~/.local/share/dienstwerk`, launcher, and the data
folder (`dienstwerk.sqlite`, `export/dienstwerk.json`, history snapshots `dienstwerk-*.sqlite.gz`), plus the
identifiers inside files (`meta.app_id`, export format, check-out payload `dwco`, QR prefix `DW1`).

Everything written under the old name stays readable, so nothing has to be converted by hand:

| Old | Handling |
|---|---|
| `~/.config/dienstbuch`, `~/.local/share/dienstbuch` | moved to the new folder on first start (only if no new folder exists yet) |
| `dienstbuch.sqlite` in the data folder | renamed if it's the only database there; if `dienstwerk.sqlite` exists too (an old version wrote again on another device), it's treated as a conflict copy: merged, then moved aside |
| `export/dienstbuch.json` | deleted as soon as `export/dienstwerk.json` has been written |
| history snapshots `dienstbuch-*.sqlite.gz` | recognised as they are (orphan recovery, retention) |
| `meta.app_id = 'dienstbuch'`, export format `dienstbuch-export` | accepted when reading |
| check-outs with payload `dbco` / QR prefix `DB1` (printed and PDF) | restorable as before |
| launcher `dienstbuch.desktop` / icon | removed when the new launcher is installed |

A device still running 1.1 doesn't know the new names: it sees no database and writes `dienstbuch.sqlite` again
from its local copy. A device with the new version then merges that file as a conflict copy, so no data is lost,
but every device should be updated promptly.

---

## 10. CSV import of paper records (R12)

Full user guide: [CSV_IMPORT_GUIDE.md](CSV_IMPORT_GUIDE.md); templates in `csv-templates/`.

Available in the web UI (*Import*) and on the command line, with the same two steps. In the UI, uploads are
stored under `<state dir>/uploads/<random token>/` (local, not synced; deleted after import or cancellation,
and after 24 h at the latest). *Prüfen* runs the dry run. *Jetzt importieren* re-runs the full validation
inside the write transaction, so if the data changed in between (e.g. a number got taken on another device),
nothing is imported and the new result is shown.

```
dienstwerk import services.csv [--venues venues.csv] [--dry-run]
```

- **All or nothing.** Every row is validated first. Any error → nothing is written, and a report lists
  errors with line numbers. A backup snapshot is taken before a real import.
- **Venues/payers** come from `venues.csv`. Unknown venue names in `services.csv` are listed, and with
  `--auto-venues` they are created with a payer of the same name.
- **Numbers** must be unique and must not already exist in the database. Gaps produce a warning only.
- **Requests and payments are reconstructed** from the `requested` / `paid_on` columns. Services are grouped
  into imported `pay_request`s by payer + month + requested date (or `request_group`), and into imported
  `payment`s by payer + paid date + method + reference (or `payment_group`). A payment's amount = the sum
  of its services' fees (editable afterwards).
- Duplicate-looking rows (same date + venue + time) produce warnings.

---

## 11. Milestones

| M | Content | Result for you |
|---|---|---|
| M1 ✅ | Repo skeleton, schema + migrations, sync layer (working copy, publish, merge) with tests, CSV/JSON import & export via CLI | You can import your paper records; data syncs safely |
| M2 ✅ | Web UI: quick entry, edit mode, service list with filters, venues/payers, basic dashboard | Daily use replaces paper |
| M3 ✅ | Request form generation + request lifecycle + bulk payment flow | Forms generated automatically |
| M4 ✅ | Check-outs (PDF with embedded data + QR codes; delta/full/reconstruction), restore from PDF/JSON/scans/QR texts | Archival printouts, restorable from paper |
| M5 | Desktop launcher ✅ (`dienstwerk launcher install`, "Beenden" button); compatibility fixtures ✅. **Version 1.0 released.** Later: bank-CSV payment matching | Ready for daily use |

You can start transcribing paper records into CSV now, using the guide. M1 will import them.

---

### 8.4 Quarter countdown and reminders (1.1)

- The **overview** shows a countdown to the end of the running quarter and the submission target (quarter end
  + 14 days), plus how many officially paid services of the quarter are not yet requested.
- A **banner on every page** reminds about ended quarters with officially paid (form-settled, fee > 0) services
  that are not yet submitted (open, or only in a draft): within 14 days after the quarter's end as a notice ("bitte
  bis … einreichen", link to a pre-selection of that quarter's services); afterwards as a red **"Überfällig"**
  warning. Cash services without the form are never reminded.

**Limits per payer or in total** (setting `limit_scope`, default `payer`): the daily limit (€30) and the yearly
limit (€1,000) count each payer separately, or all payers together. Applied everywhere: entry dialog, live
warnings, import, `doctor`, overview (yearly bar shows the payer with the highest share), request preview.

**Dates and times in the UI** are always `TT.MM.JJJJ` and 24-hour `HH:MM`. They're text fields (native browser
date/time fields follow the browser's locale, e.g. MM/DD/YYYY and AM/PM), with a calendar button that opens the
browser's date picker and writes the result back in German format. Shorthand is completed ("6.1." → 06.01. of
the current year, "6.1.25", "930" → 09:30), and the server accepts the same.

**Check-out data format v3** (1.2): requests also carry the two-day number (`seq`). **v2** (1.1): requests carry form type and part. v1 check-outs (1.0) are still read and
restore their requests as monthly. Snapshots only gain these fields for quarterly requests, so existing monthly
entries don't appear as "changed".


### 8.6 Lifetime of the local server (1.2)

`dienstwerk serve` (also behind the desktop launcher) ends by itself once no browser tab is open any more
(`web/lifecycle.py`): each page reports in every 20 s (`POST /tab/alive`, id per tab in `sessionStorage`) and says
goodbye on `pagehide` (`navigator.sendBeacon("/tab/bye")`). Navigating within the app is a goodbye followed at once
by a new report, so the server only stops 8 s after the last tab is gone; a tab without any sign of life for 150 s
(browser crash; background tabs are throttled to about one timer per minute) counts as closed. The clock is
monotonic, so sleep/suspend doesn't count. Nothing stops before the first tab has reported in; `--keep-running`
disables it. Both endpoints skip opening the store and still require the CSRF token.

Start-up: first look for a running instance on the configured port and the next nine (`GET /ping` →
`dienstwerk`) and just open the browser there, *before* opening the data; otherwise use the first free port of
that range (checked with a socket of our own, because Werkzeug ends the program on a busy port instead of raising).
An explicit `--port` is used strictly.

### 8.5 Form rules (1.2): time frames and overlaps

Implemented in `domain/form_rules.py`; used for generated forms, "Nur als angefordert markieren", the selection
page (services that can't be requested are listed separately with the reason) and the preview.

- **Not before the time frame has passed:** monthly form from the 1st of the following month, quarterly form from
  the 1st day after the quarter, two-day form from the day after its last service. Since 2.1 the option
  **"Im Voraus"** lifts this rule (and only this one), e.g. when a payer wants all Q4 forms before Christmas;
  "automatisch" then uses the quarterly form for running quarters, too. Quarters that haven't begun are listed but
  not ticked.
- **In advance (2.1)** is never stored but derived from the dates, so it ends by itself: a service after today, a
  request (not voided) whose time frame hasn't passed (`requests::ahead`), a payment received after today or
  covering a service after today (`payments::ahead`). The window marks them with the badge "im Voraus" and a
  tinted row; the overview shows how much of the totals is in advance.
- **Today (2.2)** is derived the same way (`domain::today`): a service on today's date, a payment received today
  or covering a service held today, a request whose time frame ends today. It is *entered in advance* when its row
  was created on an earlier (local) day. Today's items get one colour and the badge "heute"; entered in advance,
  the edge is dashed and the badge says "heute · im Voraus erfasst". The overview lists everything entered in
  advance whose day lies after the last "Alles geprüft" on this device (`reviewed_<data set>` in
  `desktop.toml`; the first time: today), with "Fiel aus – löschen" for services.
- **Occupancy:** every request that isn't voided occupies the months of its time frame (quarter: 3 months,
  two-day form: the month(s) of its services) for every venue whose services are on it. Forms are still grouped
  per payer; only the overlap check is per venue.
- **Overlap:** two requests of one venue collide when they share a month; two-day forms never collide with each
  other; parts of one quarterly form ("Teil 1/2", "Teil 2/2") belong together.
- **Locks in "automatisch":** a monthly or two-day form in a quarter → the rest of that quarter goes on monthly
  forms for that venue; a two-day form in a month → the rest of that month goes on two-day forms.
- **Emergency option ("Notfall")** turns a collision into a warning (e.g. a replacement for a lost form; the
  replaced request should then be voided).
- **Existing overlaps** (imported data, emergency replacements) are reported by `doctor`, on the overview and on
  the affected requests.

## 12. Decisions (2026-11-24)

1. **File name month format**: German abbreviations `Jän Feb Mär Apr Mai Jun Jul Aug Sep Okt Nov Dez`.
2. **Explicit submit**: generating a form creates a `draft`. The services count as requested only after
   you click "submitted".
3. **Activity text**: **empty by default**. The synced setting `form.activity` can be set to "Organist:in"
   or any custom text, and is then pre-filled on every new form (still editable per form).
4. **Signature**: your name is typed into the signature field.
5. **UI language**: German (UI and CLI messages; code and identifiers stay English).
6. **Name**: `dienstwerk`.
7. **Quarterly form preferred** (2026-11-26): ended quarters → quarterly form automatically; split into
   parts of 8 days chronologically; file names `…_Q1.xlsx` / `…_Q1_Teil1.xlsx`.
8. **Reminders**: notice within 2 weeks after a quarter ends, "überfällig" warning afterwards, only for
   officially paid services.
9. **Limits per payer** by default; switchable to "all payers together".
10. **German date/time format everywhere** (TT.MM.JJJJ, 24 h), independent of the browser.
