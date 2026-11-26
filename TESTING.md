# Things to try – version 1.1

Please note anything that is wrong, confusing or badly worded. For errors, copy the terminal output.
You've tried parts already – sections J and K are new in 0.9. **First reinstall once** (new libraries): `uv tool install --editable --reinstall .`

## A. Setup (once per device)

1. In this folder: `uv tool install --editable .`, then `dienstwerk --version` should print `dienstwerk 0.4.0 (Schema 3)` or newer.
2. First device: `dienstwerk init ~/Sync/Dienstwerk --new --device-name laptop` (use your real Syncthing folder).
3. Second device: wait until Syncthing has delivered the folder, install as in step 1, then
   `dienstwerk init ~/Sync/Dienstwerk --device-name desktop`.
4. Optional: add `.dienstwerk.sqlite.tmp` to Syncthing's ignore patterns (the file only exists for milliseconds).

## B. Importing paper records (web UI – new; the command line works the same way)

5. Copy a handful of paper records into a CSV, following `CSV_IMPORT_GUIDE.md`. Empty templates are on the
   *Import* page (or use `csv-templates/` and delete the example rows).
6. `dienstwerk serve` → *Import* → choose `services.csv` (+ `venues.csv`) → *Prüfen*. Are the messages
   understandable? Is the format overview on the page enough to work from?
7. Break a row on purpose (date `31.02.2025`, a number used twice). You should see errors with line numbers,
   no "Jetzt importieren" button, and nothing saved.
8. Fix it, check again, then *Jetzt importieren*. The service list shows the records; `dienstwerk doctor` is clean.
9. If your paper has Osternacht and Ostersonntag on the same date, the check should warn and suggest Saturday.

## C. Web UI basics

10. `dienstwerk serve`. The browser opens; the list shows the imported records with correct totals.
11. **Quick entry**: choose a venue. Fee, start time and payer fill in by themselves. "Speichern & nächster"
    keeps date and venue.
12. **Daily limit**: enter *Ostersonntag 10:00* and then *Osternacht 05:30* on the same date.
    - The dialog should recommend moving the Osternacht to Saturday. Try it.
    - Try again with "Trotzdem … lassen". The fee should drop to 10 € with a "weniger Geld" warning.
    - Also try it the other way round (Osternacht first, then Ostersonntag).
13. **Live warnings**: start entering a duplicate (same day, venue, time). A yellow hint should appear before saving.
14. **Editing**: change fields; try changing the number to an existing one (should be refused); delete a
    service → "Rückgängig"; restore it from the Papierkorb.
15. **Orte & Zahler**: fill in full names (e.g. "Pfarrteilgemeinde …") and a parent parish. Change a venue's
    payer once without and once with "auch die offenen Dienste umstellen".
16. **Übersicht**: years, venues, payers; hover over the monthly bars; yearly-limit bars. If a day is over
    the limit, try the two fix buttons there.
17. **Einstellungen**: click "„Organist:in“ einsetzen", save, and check that it shows up on the other device after syncing.
18. Dates should appear as `24.11.2026` if your browser language is German. Does it?

## D. Syncing between two devices

19. Change something on device 1. On device 2, `dienstwerk status`, or switch back to the browser tab: the
    page should reload by itself and show the change.
20. **Offline conflict**: pause Syncthing on one device. On both devices, add a new service (they'll get the same
    number) and edit the same service differently. Resume Syncthing and open the app on both.
    - Expected: nothing lost, one service renumbered, a notice under "Sync" (acknowledge it).
    - No `*.sync-conflict*` files should be left in the data folder (they're moved to `history/merged/`).
21. **Folder unreachable**: rename the data folder temporarily. The app shows a banner, keeps your edits
    locally, and transfers them once the folder is back.

## E. Personal data (new)

22. *Einstellungen → Persönliche Daten*: enter your name, social security number, birth date, address, IBAN.
    - Mistype one IBAN digit: saving should be refused. Mistype a social security number digit: you get a warning only.
    - The file is `~/.config/dienstwerk/profile.toml`. Check that it's **not** in the synced folder.
23. On the second device the data is missing until you enter it there too (or copy the file). That's intended.

## F. Request forms (new) – the most important part to check

24. *Anforderungen → Neue Anforderung erstellen*: all open services are pre-ticked, grouped by payer and month.
    Untick a few; filter by payer/year.
25. Choose *Vorschau*. One form per payer × month, with the day grid and file names like
    `Muster_Eidenberg_2026_Jul.xlsx`. Are the names what you want?
26. *Formulare erzeugen*, then download one and **open it in Excel and in LibreOffice**:
    - Name, social security number, birth date, address, month, year, day amounts, total.
    - Tätigkeit (only if set), "Überweisung" + IBAN, the confirmation checkbox, date, your name as signature.
    - The logo is there. Sheet protection still works. **Would you hand it in like this?**
27. Repeat once with *Zahlungsart: bar*. "Betrag bar erhalten am" should be ticked, and no IBAN shown.
28. The new requests are *Entwurf*. The services show "Entwurf" in the list and are not offered for a new form
    (unless you tick "Notfall").
29. Open a request → *Als eingereicht markieren* (date). The services now show the request date. Try
    *zurücknehmen* and *Verwerfen* on a test request: the services become offen again.
30. Delete a generated file from `requests/` and use *Datei neu erzeugen* on that request.
31. Put two services on one day in the same month (e.g. Christmette 24.12. 23:00 dated 25.12.) and select both:
    the preview should block and offer "auf den Vortag verschieben" / "Betrag kürzen", then return you to
    the selection.
32. *Nur als angefordert markieren*: for a form you filled out by hand. It creates a request without a file.

## G. Payments (new)

33. *Zahlungen → Zahlung erfassen*: services with a submitted request are listed by request. Ticking a
    request ticks all its services; the sum shows below.
34. Leave *Betrag* empty → it uses the sum. Enter a different amount once → you should get an "Achtung" note,
    and the payment list shows the difference.
35. From a submitted request, *Zahlung erfassen* pre-ticks its services.
36. In the service list, *bezahlt ✓* marks one service as paid today; *Rückgängig* undoes it.
37. Edit a payment: change the date or reference, remove one service (it becomes unpaid again), delete the payment.
38. Check that the Übersicht totals (bezahlt / angefordert / offen) match what you expect.

## H. Cash without the form (new)

39. New service with *Abrechnung: bar, ohne Formular* on a day that already has a form service (e.g. a wedding
    on Ostersonntag): it saves without the daily-limit dialog, and the list shows a "bar" marker.
40. Enter Ostersonntag + Osternacht (both "über Formular"): the dialog now also offers *"Bar, ohne Formular"*.
41. Under *Orte & Zahler*, set a church to "bar, ohne Formular". New services there pre-select it.
42. *Neue Anforderung* doesn't list cash services. *Zahlung erfassen* lists them right away under "Bar, ohne Formular".
    *bezahlt ✓* records them as cash.
43. Übersicht: the yearly-limit bar ignores cash services. The "Summe" tile and the year table show the cash part separately.
44. CSV import with a column `abrechnung` (`formular` / `bar`), also as a church default in `venues.csv`.
45. Is the wording clear enough to tell *"bar, ohne Formular"* (no limit) apart from *Zahlungsart bar* on the form
    (a form amount paid out in cash, which still counts)?

## I. Correcting payments afterwards (new)

46. Open a payment → *Dienste hinzufügen*: unpaid services appear grouped by request (filter by payer/year).
    Tick one or a whole request → *hinzufügen*. The amount stays as entered; if it no longer matches, a warning
    appears with *Betrag auf Summe setzen*. Try that button.
47. Tick *auch Dienste aus anderen Zahlungen*: services of other payments appear in a yellow group "wird hierher
    verschoben". Move one; the message names the payment it came from.
48. Move the only service of another payment: you're told that payment is now empty, with a link to open and
    delete it.
49. Check that the payer shown in the payment list switches to "mehrere" when services of two payers are combined.

## J. Check-outs (new)

50. *Check-outs* → *Check-out erstellen*: the first one contains everything. Open the PDF: is the printout what you
    want to archive? (Services, totals, requests, payments, places/payers, QR pages at the end.)
51. Print it (or at least the QR page). Mark a service as paid, then create another check-out: it contains only that
    service ("geändert"). Creating one with no changes says "nichts geändert".
52. *Vollständigen Check-out erstellen*; *Rekonstruktion*: tick an older check-out and rebuild it.
53. From a check-out's page: *Anforderung aus diesen Diensten* pre-selects its services.

## K. Restoring from check-outs (new) – please try the paper route at least once

54. *Import → Aus Check-out wiederherstellen*, upload a check-out **PDF**. Everything should be "nothing to restore".
55. Delete a service (or a payment), then upload the PDF again: the missing item is listed under "wird ergänzt";
    edits you made after the check-out appear as *Abweichungen* and are kept unless you choose "Auch Abweichungen
    übernehmen".
56. **From paper:** photograph or scan the printed QR page(s) with your phone/scanner and upload the images (or a
    scanned PDF). Alternatively scan the codes with a phone QR app and paste the texts.
57. Restore the same check-out twice: the second time there's nothing to do.

## L. Desktop launcher (new)

58. `dienstwerk launcher install`, then start "Dienstwerk" from the application menu: the browser opens.
    Clicking it again opens the browser on the running instance. *Beenden* stops it.
59. Rename the data folder temporarily and start from the menu: you should get a notification instead of nothing.

## M. New in 1.1

60. **Dates/times:** every date field shows `TT.MM.JJJJ`, every time `HH:MM` (24 h) – also in your browser. Try the
    calendar button, and shorthand: "6.1." (→ this year), "6.1.25", "930", "18".
61. **Quarterly form:** select services from an *ended* quarter → the preview offers a *Quartalsformular*
    (`…_2026_Q3.xlsx`); with more than 8 days → `…_Q3_Teil1.xlsx`, `…_Teil2.xlsx`, dates in chronological order.
    Open a generated file in Excel/LibreOffice: is it what you'd hand in?
62. Services of the *running* quarter still get monthly forms; "Formular: Monatsformular/Quartalsformular" overrides.
63. **Reminder banner:** an ended quarter with unsubmitted official services shows a notice (first 2 weeks) or the red
    "Überfällig" banner; its link pre-selects that quarter. After marking the forms "eingereicht" the banner disappears.
64. **Countdown** on the Übersicht: days until the quarter ends and the submission date.
65. **Limits:** *Einstellungen → Tageslimit und Jahresgrenze gelten … pro Zahler / für alle zusammen.* Two €20
    services of different payers on one day: no warning per payer, a warning "für alle zusammen".

## N. Rename to Dienstwerk

On this device the switch is already done (command, menu entry, settings, data folder). Please check:

66. The menu entry is now called **Dienstwerk** (the old "Dienstbuch" entry is gone) and starts the program as usual.
    The page title, footer and printouts say "Dienstwerk".
67. Your personal data (*Einstellungen → Persönliche Daten*) and all services are still there.
68. **Restoring an old check-out:** an existing check-out PDF or printout (made as "Dienstbuch") can still be read
    under *Import → Aus Check-out wiederherstellen* (the preview should report nothing to restore).
69. **On every other device:** `uv tool uninstall dienstbuch`, then `uv tool install --editable .` in the repository
    folder and `dienstwerk launcher install`. Settings move over by themselves. If you use Syncthing ignore
    patterns there, change `.dienstbuch.sqlite.tmp` to `.dienstwerk.sqlite.tmp`.

## O. Form rules (new in 1.2)

70. **Not too early:** enter a service dated today. Under *Anforderungen → Neu* it appears under **Noch nicht
    anforderbar** with "Monatsformular erst ab 01.…" and can't be ticked. Same for "Formular: Quartalsformular"
    with a service of the running quarter.
71. **One monthly form keeps the quarter monthly:** take a venue with services in two ended months of the running
    (or a test) quarter. Request one month with "Formular: Monatsformular". Once the quarter has ended, the other
    months of that quarter are offered as monthly forms (automatisch), not as a quarterly form; forcing
    "Quartalsformular" lists them under *Noch nicht anforderbar* with "Überschneidung bei …".
72. **No second form for the same period:** a forgotten service of a month/quarter that already has a form appears
    with "Überschneidung …". With *Notfall* ticked it can be requested anyway; the preview shows a warning, and
    afterwards the overview shows **Überschneidende Anforderungen** until one of the two is voided.
73. Other venues of the same payer are not affected by these locks.
74. `dienstwerk doctor` lists overlaps as warnings (on your current data: none).

## P. Two-day form (new in 1.2)

75. *Anforderungen → Neu*, "Formular: **2-Tage-Formular**", select a few services of one month (ended days only):
    the preview shows one form per two services in date order, each with its number (2T01, 2T02 …) and a file name
    like `Muster_Eidenberg_12.06.2026_2T01.xlsx` (two dates joined with "+").
76. Open a generated file in Excel/LibreOffice: date(s), amount(s), total, personal data, ticked boxes – is it what
    you'd hand in?
77. Afterwards, the other services of that month appear as 2-Tage-Formular under "automatisch", and the rest of the
    quarter as Monatsformular.
78. Two services on the same day → two rows with the same date (and the file name has only one date).
79. A check-out made afterwards restores the two-day request with its number (*Import → Aus Check-out*).

## Q. File names per form type (new in 1.2)

80. *Einstellungen → Anforderungsformular* shows three file-name fields (Monats-, Quartals-, 2-Tage-Formular), each
    with its placeholders and an example built from your name.
81. Change one (e.g. the quarterly one to `{payer_short}_{year}_{quarter}{part}.xlsx`), save, and generate a form of
    that type: the file is named accordingly. An unknown placeholder (e.g. `{seq}` in the quarterly field) is refused
    with a message; an empty field means the standard pattern.

## R. Closing the browser ends Dienstwerk (new in 1.2)

82. Start Dienstwerk from the menu, then close the browser window (or all Dienstwerk tabs). After about 10 seconds
    the program has ended: starting it again from the menu opens a fresh instance (no "läuft bereits" in a terminal,
    `pgrep -af "dienstwerk serve"` shows nothing once closed).
83. With two Dienstwerk tabs open, closing one keeps the program running; clicking through pages never ends it.
84. Leave a Dienstwerk tab in the background for 10 minutes (other tabs in front): the program keeps running.
85. Starting from the menu while it runs just opens another tab of the running program.
