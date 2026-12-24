# Test notes: version 1.9

Tested December 23, 2026 on Windows 11, with made-up data only. Version 1.9 adds no features. It tests the whole app and fixes what that found.

## Against the plan

| The plan asks for | Result |
|---|---|
| Unit tests on parsing, money and measures against figures worked out by hand | Pass |
| Short months, blanks, zeros, missing columns, duplicate names, threaded comments, corrupt files | Pass |
| Totals agree across attendants, sites and years | Pass |
| Encryption on, off, password change, recovery, wrong password, interrupted, nothing readable on disk | Pass |
| Scans, with turned and poor pages | Pass |
| A bad file gives a clear message, never a crash | Pass |
| 5 years and 50 attendants filter in under 1 second | Pass |
| Runs from a USB stick | Pass on a removable drive, with the version 1.8 exe |
| Runs on a clean Windows PC | Not tested. The exe needs no runtime that Windows lacks |

There are 243 automatic tests. Three are new: damaged spreadsheets, damaged scans and a full drive.

## Trying to break it

| Test | Result |
|---|---|
| 36,000 damaged spreadsheets of every kind | Each one was read in part or refused with a message. None stopped the app |
| About 4,000 damaged PDF, TIFF, BMP, PNG and JPG files | The same |
| A full drive, simulated with a size limit on the database | Nothing changed, the message was clear, and the app went on once there was room |
| The same workbook as .xlsx, .xlsb, .xls and .ods | The same 1,509 cells |
| Workbooks with a password | Refused with a clear message |
| About 475 page changes in a row | No crash. Memory stayed level at about 382 MB |
| No graphics card, simulated with the software drawing of Windows | Every page opened |
| A removable drive | Opened in about 5 seconds. A backup and a restore gave the same totals |
| A search for known security problems in the 533 libraries | None found. Six are marked as no longer maintained, and three of those are not used on Windows |

## The user manual

Small scripts pressed the app's own buttons in the finished exe, step by step, and compared the figures with the manual. They covered chapter 5, tutorials 1 to 4, saving every kind of file, a backup with its own password, a restore, and the password chapter except the automatic lock and making a new recovery key by choice. The passwords were made up for the test.

This closes a gap in the notes for 1.8: typing passwords in the finished exe is now tested.

Every button name in the manual was compared with the text in the app. These checks found nine mistakes in the first draft of the manual, such as a wrong yearly figure and a missing step. All are corrected.

## Problems found in the app

All are fixed, except the last.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | A damaged .xlsb file could hold up an import for 18 seconds. | The app reads one cell at a time. The worst case is now under 3 seconds. |
| 2 | Small | On a full drive, the message came from the database and did not say what to do. | It says to free some space and try again. |
| 3 | Small | With the USB stick pulled out, the message was a bare Windows error. | It says to plug it back in and start the app again. |
| 4 | Small | While a screen reader or similar program reads the window, memory grows slowly. | Not fixed. It comes from the library that draws the window. Closing the app clears it. |

## Not tested

- Windows 10, and a newly installed PC.
- Real spreadsheets and real scans.
- A real power cut, or a USB stick pulled out while saving. Both were simulated.
- Printing on paper.
- Opening saved files in LibreOffice, Google Docs or older versions of Office.
