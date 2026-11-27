-- How a service is settled:
--   'form' – through the Freiwilligenpauschale request form (counts towards the daily and yearly limit)
--   'cash' – paid in cash directly, without the form (no limits, never part of a request form)
ALTER TABLE service ADD COLUMN settlement TEXT NOT NULL DEFAULT 'form' CHECK (settlement IN ('form', 'cash'));
ALTER TABLE venue ADD COLUMN default_settlement TEXT NOT NULL DEFAULT 'form' CHECK (default_settlement IN ('form', 'cash'));

DROP VIEW v_service;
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
