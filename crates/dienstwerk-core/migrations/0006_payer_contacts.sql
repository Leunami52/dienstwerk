-- Schema 6 (Dienstwerk 2.0, ROADMAP D-2): contact details of a payer – whom to write to about requests.
-- The existing column `note` serves as the contact note. 1.x (schema 5) opens a data set of this version
-- read-only ("Nur-Lese-Modus"), so nothing written by 2.0 can be lost by an older device.
ALTER TABLE payer ADD COLUMN contact_person TEXT;
ALTER TABLE payer ADD COLUMN email TEXT;
ALTER TABLE payer ADD COLUMN phone TEXT;
ALTER TABLE payer ADD COLUMN address TEXT;
