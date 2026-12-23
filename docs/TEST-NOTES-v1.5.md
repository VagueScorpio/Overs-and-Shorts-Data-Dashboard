# Test notes: version 1.5

Tested December 23, 2026 on Windows 11 at 125% scaling, with made-up data only.

## By hand, in the real exe

A copy of a version 1.4 database (41,586 records, 5 years, 50 attendants, 4 sites) was opened in the dark theme.

- It upgraded without a message. Totals, the theme and the changed flag rule were kept.
- A Word file and a PDF, both made by Word, were attached through the file window. The PDF's text was complete, and one search found both files.
- 412 transactions were typed in for one site day, with the Word file named as the source. The app showed 1.21 errors per 100, which is right for 5 errors. Clicking the rate opened those 5 records.
- After closing and reopening the app, the count was still there.
- A note was pasted into one record's details and saved.
- An attendant's hire date and status were saved. An own field, "Usual shift", was made, filled in and used as a filter. Home then showed the same 525 errors as that attendant's page.
- The app left no extra files in its folder, and the attached originals were not changed.

## Problems found

All are fixed.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | High | Copy and paste did nothing, in this and every earlier version. Clipboard support was not switched on in the window library. | It is on. |
| 2 | Medium | With an attendant filter on, Home counted every site day as if it belonged to that attendant. | Site days are left out there. |
| 3 | Small | The form for typing in figures asked for a site when only the day was missing. | It says what is missing. |
| 4 | Small | With counts but no dollar volume, the Transactions page said "0.00 in volume". | It says nothing about volume. |
| 5 | Small | The heading row box had no name for screen readers. | It has one. |
| 6 | Small | A chart of rates said stripes mean "no records" when they mean "no counts". | The wording is right. |

## Automatic tests

There are 163. Rates are checked against figures worked out by hand, and every rate must open exactly the errors it counted. Other tests check notes, info, own fields, attached files, reading a table and taking it back, and that databases from every earlier version are upgraded with their records intact.

With 5 years of data for 50 attendants and 83,172 added figures, checking and saving those figures took about 2 seconds. Filtering, grouping and opening each page took under 1 second, and saving a note took 1.5 seconds, all in a slower test build.

## Not tested

- Reading a table of counts, linking a document and saving a copy in the real exe. The automatic tests cover all three.
- Files dragged from File Explorer onto the Documents page.
- Real-world spreadsheets, and PDFs from programs other than Word.
- A PC without a graphics card, a freshly installed PC, and running from a USB stick.
