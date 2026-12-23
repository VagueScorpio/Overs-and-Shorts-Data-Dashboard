# Test notes: version 1.8

Tested December 23, 2026 on Windows 11 at 125% scaling, with made-up data only.

## In the real exe

A copy of a version 1.6 database was used: 41,586 records, 50 attendants, 4 sites and 5 attached files, 124 MB in all. A small script pressed the app's own buttons and answered the real Windows file dialogs.

| Step | Time |
|---|---|
| All 41,586 records to Excel | 0.6 seconds |
| The same to CSV | 0.3 seconds |
| The first 5,000 to PDF, with the Legend | 2.1 seconds |
| The first 5,000 to Word, with the Legend | 0.4 seconds |
| A full report on everyone to PDF, 96 pages | 1.6 seconds |
| A full backup, 45 MB | 3.4 seconds |
| Restoring it, with a safety copy first | 4.9 seconds |

- Excel opened the file and added up the amounts itself. Its total was (11,670.25), the same as Net on the Home page.
- Word opened the reports without a repair message, and their pages looked right.
- After the restore, Home showed the same totals.
- The saved PDF and Word files hold no Windows user name.

## A report to share

The test data had comments and notes that name other people, in capitals, in small letters and by first name only. The report, its Legend and the saved files were searched for every part of every other name. None were found, with comments on or off, and with file names on or off.

## Problems found

All are fixed.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | Some columns had no explanation in the Legend. | They have one now, and a test checks every page for gaps. |
| 2 | Medium | The Windows dialog can open in a OneDrive folder, and nothing said that a file saved there may go to the cloud. | The app says so after saving. |
| 3 | Small | In the Legend, the heading "Marker" was cut into "Marke" and "r". | Headings break only between words. |
| 4 | Small | The heading "Every record" was printed twice in a row. | It is printed once. |

## Automatic tests

There are 240. The new ones cover saving every page, the filter carrying over, the Legend matching its markers, cancelling, names that are already taken, the data folder being off limits, shared reports, backups with and without a password, wrong passwords, files that are not backups, and small windows at 150% scaling. A restore was also killed at 28 moments. Each time the data opened complete.

## Not tested

- Typing a backup password by hand in the finished exe. The automatic tests type it through the same window code.
- Opening the files in LibreOffice, Google Docs or older versions of Office.
- Printing on paper.
- A full disk, a real power cut, and a USB stick pulled out while saving.
- Windows 10, a PC without a graphics card, a freshly installed PC, and running from a USB stick.
