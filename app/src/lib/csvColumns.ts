// Column help of the CSV import (from the 1.x import page).
export type Column = [name: string, required: string, meaning: string];

export const SERVICE_COLUMNS: Column[] = [
  ["nr", "ja", "laufende Nummer vom Papier (eindeutig, Lücken erlaubt)"],
  ["date", "ja", "Datum, z. B. 06.01.2025"],
  ["time", "", "Beginn, z. B. 9:30"],
  ["venue", "ja", "Ort – wie in venues.csv"],
  ["fee", "", "Betrag; leer = Standard des Orts (meist 20 €), 0 = unbezahlt"],
  ["payer", "", "nur wenn ausnahmsweise ein anderer Zahler gezahlt hat"],
  ["settlement", "", "formular oder bar (= bar ohne Formular, kein Limit); leer = Vorgabe des Orts"],
  ["requested", "", "angefordert? leer = nein, x = ja (Datum unbekannt), oder Datum"],
  ["request_group", "", "nur zum Aufteilen in getrennte Anforderungen"],
  ["paid_on", "", "bezahlt? leer = nein, x = ja (Datum unbekannt), oder Datum"],
  ["payment_method", "", "bank / überweisung oder bar"],
  ["payment_ref", "", "Zahlungsreferenz, falls bekannt"],
  ["payment_group", "", "gleiche Bezeichnung = eine gemeinsame Zahlung"],
  ["note", "", "Notiz"],
];

export const VENUE_COLUMNS: Column[] = [
  ["venue", "ja", "Name des Orts, genau wie in services.csv"],
  ["full_name", "", "z. B. Pfarrkirche Eidenberg"],
  ["municipality", "", "Gemeinde"],
  ["payer", "", "Kurzname des Zahlers (Standard: wie der Ort)"],
  ["payer_name", "", "voller Name, z. B. Pfarrteilgemeinde Eidenberg"],
  ["parent_payer", "", "größere Pfarre (nur für Auswertungen)"],
  ["fee", "", "Standardbetrag des Orts"],
  ["time", "", "üblicher Beginn"],
  ["settlement", "", "Vorgabe für die Dienste: formular (Standard) oder bar"],
  ["note", "", "Notiz"],
];
