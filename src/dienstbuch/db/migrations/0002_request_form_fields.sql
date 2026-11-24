-- Parameters a request form was generated with (no personal data), so a lost file can be regenerated
-- exactly: {"activity": "...", "sign_date": "YYYY-MM-DD", "payment_method": "transfer" | "cash"}.
ALTER TABLE pay_request ADD COLUMN form_json TEXT;
