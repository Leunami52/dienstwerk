-- Dienstbuch schema v1. See DESIGN.md §4.
-- Conventions: UUID text keys, money in integer cents, dates 'YYYY-MM-DD', times 'HH:MM',
-- timestamps UTC ISO-8601, soft deletes via deleted_at.

CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE setting (
  key        TEXT PRIMARY KEY,
  value      TEXT NOT NULL,                        -- JSON
  updated_at TEXT NOT NULL
);

CREATE TABLE payer (
  id                TEXT PRIMARY KEY,
  name              TEXT NOT NULL,
  short_name        TEXT NOT NULL,
  parent_id         TEXT REFERENCES payer (id),
  default_fee_cents INTEGER CHECK (default_fee_cents >= 0),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  note              TEXT,
  created_at        TEXT NOT NULL,
  updated_at        TEXT NOT NULL,
  deleted_at        TEXT
);
CREATE UNIQUE INDEX ux_payer_short ON payer (short_name) WHERE deleted_at IS NULL;

CREATE TABLE venue (
  id                TEXT PRIMARY KEY,
  name              TEXT NOT NULL,
  full_name         TEXT,
  municipality      TEXT,
  default_payer_id  TEXT NOT NULL REFERENCES payer (id),
  default_fee_cents INTEGER CHECK (default_fee_cents >= 0),
  default_time      TEXT CHECK (default_time IS NULL OR default_time GLOB '[0-2][0-9]:[0-5][0-9]'),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  note              TEXT,
  created_at        TEXT NOT NULL,
  updated_at        TEXT NOT NULL,
  deleted_at        TEXT
);
CREATE UNIQUE INDEX ux_venue_name ON venue (name) WHERE deleted_at IS NULL;

CREATE TABLE payment (
  id           TEXT PRIMARY KEY,
  received_on  TEXT CHECK (received_on IS NULL OR received_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
  amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0),
  method       TEXT NOT NULL DEFAULT 'transfer' CHECK (method IN ('transfer', 'cash', 'unknown')),
  payer_id     TEXT REFERENCES payer (id),
  reference    TEXT,
  origin       TEXT NOT NULL DEFAULT 'manual' CHECK (origin IN ('manual', 'imported')),
  note         TEXT,
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL,
  deleted_at   TEXT
);

CREATE TABLE service (
  id         TEXT PRIMARY KEY,
  number     INTEGER NOT NULL UNIQUE CHECK (number > 0),
  date       TEXT NOT NULL CHECK (date GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
  start_time TEXT CHECK (start_time IS NULL OR start_time GLOB '[0-2][0-9]:[0-5][0-9]'),
  venue_id   TEXT NOT NULL REFERENCES venue (id),
  payer_id   TEXT NOT NULL REFERENCES payer (id),
  fee_cents  INTEGER NOT NULL CHECK (fee_cents >= 0),
  payment_id TEXT REFERENCES payment (id),
  note       TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  deleted_at TEXT
);
CREATE INDEX ix_service_date ON service (date);
CREATE INDEX ix_service_venue ON service (venue_id);
CREATE INDEX ix_service_payer ON service (payer_id);
CREATE INDEX ix_service_payment ON service (payment_id);

CREATE TABLE pay_request (
  id           TEXT PRIMARY KEY,
  number       INTEGER NOT NULL UNIQUE CHECK (number > 0),
  payer_id     TEXT NOT NULL REFERENCES payer (id),
  period       TEXT NOT NULL CHECK (period GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
  status       TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'void')),
  submitted_on TEXT,
  origin       TEXT NOT NULL CHECK (origin IN ('generated', 'manual', 'imported')),
  file_name    TEXT,
  file_sha256  TEXT,
  template_id  TEXT,
  note         TEXT,
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL,
  deleted_at   TEXT
);

CREATE TABLE request_item (
  request_id   TEXT NOT NULL REFERENCES pay_request (id),
  service_id   TEXT NOT NULL REFERENCES service (id),
  amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0),
  created_at   TEXT NOT NULL,
  PRIMARY KEY (request_id, service_id)
);
CREATE INDEX ix_request_item_service ON request_item (service_id);

CREATE TABLE checkout (
  id                  TEXT PRIMARY KEY,
  number              INTEGER NOT NULL UNIQUE CHECK (number > 0),
  kind                TEXT NOT NULL CHECK (kind IN ('full', 'delta', 'combined')),
  source_checkout_ids TEXT,
  file_name           TEXT NOT NULL,
  file_sha256         TEXT NOT NULL,
  note                TEXT,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL,
  deleted_at          TEXT
);

CREATE TABLE checkout_item (
  checkout_id   TEXT NOT NULL REFERENCES checkout (id),
  service_id    TEXT NOT NULL REFERENCES service (id),
  change        TEXT NOT NULL CHECK (change IN ('new', 'changed', 'removed', 'unchanged')),
  snapshot_json TEXT NOT NULL,
  snapshot_hash TEXT NOT NULL,
  PRIMARY KEY (checkout_id, service_id)
);

CREATE TABLE merge_log (
  id           TEXT PRIMARY KEY,
  happened_at  TEXT NOT NULL,
  device       TEXT NOT NULL,
  details_json TEXT NOT NULL,
  acknowledged INTEGER NOT NULL DEFAULT 0 CHECK (acknowledged IN (0, 1))
);

CREATE TABLE generation_log (
  id         TEXT PRIMARY KEY,
  parent_id  TEXT,
  merged_ids TEXT,
  device     TEXT NOT NULL,
  written_at TEXT NOT NULL
);

-- Non-deleted services with derived status (DESIGN.md §4.4).
CREATE VIEW v_service AS
SELECT
  s.id, s.number, s.date, s.start_time, s.fee_cents, s.note,
  s.venue_id, v.name AS venue_name,
  s.payer_id, p.short_name AS payer_short, p.name AS payer_name,
  s.payment_id, pm.received_on AS paid_on, pm.method AS payment_method, pm.reference AS payment_reference,
  rq.id AS request_id, rq.number AS request_number, rq.status AS request_status,
  rq.submitted_on AS requested_on,
  CASE
    WHEN s.fee_cents = 0 THEN 'settled'
    WHEN pm.id IS NOT NULL THEN 'paid'
    WHEN rq.status = 'submitted' THEN 'requested'
    WHEN rq.status = 'draft' THEN 'draft'
    ELSE 'open'
  END AS status,
  s.created_at, s.updated_at
FROM service s
JOIN venue v ON v.id = s.venue_id
JOIN payer p ON p.id = s.payer_id
LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL
LEFT JOIN pay_request rq ON rq.id = (
  SELECT r.id
  FROM request_item ri
  JOIN pay_request r ON r.id = ri.request_id
  WHERE ri.service_id = s.id AND r.deleted_at IS NULL AND r.status <> 'void'
  ORDER BY (r.status = 'submitted') DESC, r.created_at DESC
  LIMIT 1
)
WHERE s.deleted_at IS NULL;
