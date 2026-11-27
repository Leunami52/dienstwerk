-- migrate: foreign_keys=off
-- Two-day forms ("2-Tage-Formular", 1–2 services):
--   form_type gains 'twoday' (period = month of its first service);
--   seq: running number of the two-day forms of a payer within a year (file name "…_2T07.xlsx").
-- SQLite can't change a CHECK constraint, so pay_request is rebuilt (SQLite's 12-step procedure);
-- v_service depends on it and is recreated unchanged.

DROP VIEW v_service;

CREATE TABLE pay_request_new (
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
  deleted_at   TEXT,
  form_json    TEXT,
  form_type    TEXT NOT NULL DEFAULT 'month' CHECK (form_type IN ('month', 'quarter', 'twoday')),
  part         INTEGER CHECK (part IS NULL OR part > 0),
  parts        INTEGER CHECK (parts IS NULL OR parts > 0),
  seq          INTEGER CHECK (seq IS NULL OR (seq > 0 AND form_type = 'twoday'))
);

INSERT INTO pay_request_new (id, number, payer_id, period, status, submitted_on, origin, file_name, file_sha256,
                             template_id, note, created_at, updated_at, deleted_at, form_json, form_type, part, parts)
SELECT id, number, payer_id, period, status, submitted_on, origin, file_name, file_sha256,
       template_id, note, created_at, updated_at, deleted_at, form_json, form_type, part, parts
FROM pay_request;

DROP TABLE pay_request;
ALTER TABLE pay_request_new RENAME TO pay_request;

CREATE VIEW v_service AS
SELECT
  s.id, s.number, s.date, s.start_time, s.fee_cents, s.note, s.settlement,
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
