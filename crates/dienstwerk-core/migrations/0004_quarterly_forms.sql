-- Quarterly request forms ("Quartals-Aufzeichnung", up to 8 days per form).
--   form_type: 'month' (period = that month) or 'quarter' (period = first month of the quarter, e.g. 2026-01 = Q1)
--   part/parts: a quarter with more than 8 days is split chronologically into several forms (Teil 1 von 2, …)
ALTER TABLE pay_request ADD COLUMN form_type TEXT NOT NULL DEFAULT 'month' CHECK (form_type IN ('month', 'quarter'));
ALTER TABLE pay_request ADD COLUMN part INTEGER CHECK (part IS NULL OR part > 0);
ALTER TABLE pay_request ADD COLUMN parts INTEGER CHECK (parts IS NULL OR parts > 0);
