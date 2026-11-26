# CSV import guide — transcribing paper records

This guide explains how to copy your paper records into CSV files that `dienstwerk` can import.
Ready-to-fill templates are in [`csv-templates/`](csv-templates/).

You need up to two files:

| File | Required? | Content |
|---|---|---|
| `services.csv` | yes | one row per service (job) |
| `venues.csv` | recommended | one row per venue (church): who pays, default fee, default time |

---

## 1. General format rules

- **Encoding:** UTF-8 (umlauts like ä, ö, ü must survive).
- **First row = column headers** (exact names below; upper/lower case doesn't matter; English *or* German names).
- **Separator:** semicolon `;` (recommended) or comma `,`. The importer detects which one you used.
  Use the semicolon if you write amounts with a decimal comma (`20,00`).
- **Text containing the separator or a line break** must be wrapped in double quotes:
  `"Hochzeit; Organist krank, vertreten"`. A literal `"` inside quotes is written as `""`.
- **Empty cell = no value.** Column order doesn't matter, and optional columns can be left out entirely.

### Value formats

| Kind       | Accepted                                                              | Examples                               |
| ---------- | --------------------------------------------------------------------- | -------------------------------------- |
| Date       | `DD.MM.YYYY`, `D.M.YYYY`, `YYYY-MM-DD` (always a 4-digit year)        | `06.01.2025`, `6.1.2025`, `2025-01-06` |
| Time       | `HH:MM`, `H:MM`, `H.MM` (24-hour clock)                               | `09:30`, `9:30`, `9.30`, `18:00`       |
| Amount (€) | whole euros or with cents, decimal comma or point, optional `€`, `,-` | `20`, `20,00`, `20.00`, `20,-`, `€ 25` |
| Yes        | `ja`, `yes`, `x`, `1`                                                 |                                        |
| No         | empty, `nein`, `no`, `0`                                              |                                        |

---

## 2. `venues.csv`

| Column         | German alias  | Required | Meaning                                                                                       |
| -------------- | ------------- | -------- | --------------------------------------------------------------------------------------------- |
| `venue`        | `ort`         | **yes**  | Venue name **exactly as you will write it in `services.csv`**, e.g. `Eidenberg`               |
| `full_name`    | `bezeichnung` | no       | e.g. `Pfarrkirche Eidenberg`                                                                  |
| `municipality` | `gemeinde`    | no       | e.g. `Eidenberg`                                                                              |
| `payer`        | `zahler`      | no       | Short name of the entity that pays (appears in form file names). **Default: same as `venue`** |
| `payer_name`   | `zahler_name` | no       | Full name of the payer, e.g. `Pfarrteilgemeinde Eidenberg`                                    |
| `parent_payer` | `pfarre`      | no       | The larger parish the payer belongs to (for reports only)                                     |
| `fee`          | `betrag`      | no       | Default fee for this venue. Default: €20                                                      |
| `time`         | `beginn`      | no       | Usual start time (used to pre-fill new entries)                                               |
| `settlement`   | `abrechnung`  | no       | Default for this venue's services: `formular` (default) or `bar` (cash, no form – see §3)     |
| `note`         | `notiz`       | no       | Free text                                                                                     |

If you leave out `venues.csv`, every venue name in `services.csv` becomes its own venue and payer
(run the import with `--auto-venues`). You can tidy this up later in the app.

---

## 3. `services.csv`

| Column           | German alias       | Required | Meaning                                                                                                 |
| ---------------- | ------------------ | -------- | ------------------------------------------------------------------------------------------------------- |
| `nr`             | `nr`               | **yes**  | Your running number from paper. Must be unique. Gaps are allowed                                        |
| `date`           | `datum`            | **yes**  | Date of the service                                                                                     |
| `time`           | `beginn`           | no       | Start time                                                                                              |
| `venue`          | `ort`              | **yes**  | Venue name, matching `venues.csv`                                                                       |
| `fee`            | `betrag`           | no       | Fee for this service. **Empty = venue default (normally €20).** Write `0` for unpaid services           |
| `payer`          | `zahler`           | no       | Only if *this* service was paid by someone other than the venue's usual payer                           |
| `settlement`     | `abrechnung`       | no       | `formular` = through the Freiwilligenpauschale form; `bar` = paid in cash **without** the form. Empty = venue default |
| `requested`      | `angefordert`      | no       | Was pay requested? Empty/`nein` = no; `ja`/`x` = yes, date unknown; **a date** = requested on that date |
| `request_group`  | `anforderung`      | no       | Optional label to split services into separate requests (see §4)                                        |
| `paid_on`        | `bezahlt_am`       | no       | Empty = not paid; `ja`/`x` = paid, date unknown; **a date** = paid on that date                         |
| `payment_method` | `zahlungsart`      | no       | `bank` / `überweisung` / `transfer`, or `bar` / `cash`. Empty = unknown                                 |
| `payment_ref`    | `zahlungsreferenz` | no       | Bank reference / Verwendungszweck, if you know it                                                       |
| `payment_group`  | `zahlung`          | no       | Optional label to force services into the same payment (see §4)                                         |
| `note`           | `notiz`            | no       | Free text                                                                                               |

Rules:

- **Fee 0** → the service counts as settled ("paid, no pay date"). `requested`/`paid_on` are ignored.
- **Paid but `requested` empty** is fine. The service simply shows as paid.
- Requests rebuilt from the import are recorded as **monthly** forms (one per payer and month). The CSV can't say
  that a form was quarterly; that only matters for display. Forms you generate in the app pick the quarterly
  form automatically.
- **At most €30 per day** (legal limit). If two services on one day add up to more, e.g. Osternacht and
  Ostersonntag, the import warns you and suggests dating the night service on the previous day (Saturday).
  Otherwise only €30 are paid for that day.
- **`bar` (cash without the form)** services don't count towards the €30/day or €1,000/year limit, and never
  appear on a request form. `requested` is ignored for them; `paid_on` works as usual.
  (Not the same as `payment_method = bar`, which only says *how* a payment arrived, e.g. a form amount paid out in cash.)
  Example: a mass through the form plus a €50 wedding paid in cash by the couple on the same day gives no warning:
  ```csv
  nr;date;time;venue;fee;abrechnung;angefordert;bezahlt_am;zahlungsart;notiz
  41;14.06.2025;10:00;Eidenberg;;;12.07.2025;01.08.2025;bank;Messe
  42;14.06.2025;14:00;Eidenberg;50;bar;;14.06.2025;bar;Hochzeit
  ```
  Cash services without the form are never merged with form services into one payment.

---

## 4. How requests and payments are reconstructed

On paper you probably noted only *that* and *when* something was requested and paid. The importer turns
that back into requests and bulk payments:

- **Requests:** services with the same **payer + month of service + `requested` value + `request_group`**
  form one request (one form per payer and month, like the real process).
- **Payments:** services with the same **payer + `paid_on` + `payment_method` + `payment_ref`** form one
  payment. Its amount is the sum of their fees.

The grouping columns fix cases where the automatic result would be wrong:

- **`request_group` can only split.** Two forms for the same payer and month, handed in on the same day →
  give their services different labels (e.g. `1`, `2`). A request can never span several payers or months.
- **`payment_group` defines the payment completely.** All services with the same label form one payment,
  even across payers (one transfer covering two payers' services). Two separate transfers from the same
  payer on the same day → different labels (e.g. `A`, `B`). Services in one `payment_group` must have the same
  `paid_on`, and must not have contradicting `payment_method` / `payment_ref` values.
- Labels are arbitrary text and only matter within the file.

Payments with an unknown date (`x`) for the same payer are merged into one payment unless you separate
them with `payment_group`. All of this can be corrected in the app afterwards.

---

## 5. Example

`services.csv`:

```csv
nr;date;time;venue;fee;requested;paid_on;payment_method;payment_ref;note
1;06.01.2025;09:30;Eidenberg;;12.02.2025;03.03.2025;bank;;Hl. Drei Könige
2;19.01.2025;8:45;Musterort;;12.02.2025;03.03.2025;bank;;
3;02.02.2025;10:00;Musterort;0;;;;;"Probe; unbezahlt"
4;16.03.2025;09:30;Eidenberg;25;x;;;;Firmung
5;20.04.2025;05:30;Eidenberg;;;;;;Osternacht
```

Result:
- Nr. 1 → request *Eidenberg / Jan 2025* (submitted 12.02.2025); nr. 2 → request *Musterort / Jan 2025*.
- Nr. 1 and 2 have the same paid date and method but **different payers**, so they become two payments of
  €20 each. If it was really one transfer, give both `payment_group` = `P1`.
- Nr. 3 is settled (€0). Nr. 4 is requested (date unknown), not yet paid. Nr. 5 is open.

---

## 6. Working with LibreOffice Calc

1. Open the template from `csv-templates/` (choose separator **semicolon**, character set **UTF-8**).
2. Before typing, select the `date`, `time`, `requested` and `paid_on` columns →
   *Format → Cells → Text*. This stops Calc from reformatting dates and times.
3. Type your records.
4. *File → Save As…* → file type **Text CSV (.csv)** → *Keep current format* → in the dialog:
   character set **Unicode (UTF-8)**, field delimiter **`;`**, string delimiter **`"`**,
   tick **"Save cell content as shown"**.

## 7. Importing

**In the web UI** (`dienstwerk serve` → *Import*): choose the file(s) and click *Prüfen*. You get every
error, warning and note with its line number, and nothing is saved yet. If there are no errors, *Jetzt
importieren* imports everything (all or nothing; a backup is made first). Empty templates can be downloaded
on the same page.

**On the command line**, the same in two steps:

```
dienstwerk import services.csv --venues venues.csv --dry-run   # check only
dienstwerk import services.csv --venues venues.csv             # import
```
