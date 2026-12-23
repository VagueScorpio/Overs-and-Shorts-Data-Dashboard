# Test notes: version 1.7

Tested December 23, 2026 on Windows 11 at 125% scaling, with made-up data only.

## In the real exe

A copy of a version 1.6 database was used: 41,586 records, 50 attendants, 4 sites and 5 attached files, 124 MB in all.

- It opened with the same totals, and Home said that it was not encrypted.
- Once that database was encrypted, the exe showed the lock screen with the cursor in the password box, and nothing from the data.
- Names, sites, file text and the marks of a normal database were searched for in every file in the folder. None were found.

The tool used for hand testing may not type into password boxes. So passwords were not typed by hand in the finished exe. The automatic tests type them through the same window code.

## Measured with the release code on the same database

| Step | Time |
|---|---|
| Encrypting, with the full comparison | 3.6 seconds |
| Turning encryption off | 2.9 seconds |
| Checking the password | 0.1 seconds |
| Opening the locked database and loading everything | 0.13 seconds |

A small test program opened the app's window, unlocked it and minimized it. It locked itself after the set time while still minimized.

## Pulling the plug

A separate process did the converting and was killed at 28 moments, 14 each way. Every time the data opened complete, on one side or the other, with no extra files. After encrypting, no readable data was left.

## Problems found

All are fixed.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | After cancelling, the app could show a database error in place of "Cancelled". Nothing was lost. | The app notes the cancel itself. |
| 2 | Medium | After a wrong password, the cursor left the password box. | It stays, so you can type again at once. |
| 3 | Small | At 150% scaling, text on the Settings page ran off the side. | It wraps. |
| 4 | Small | "Lock now" was shown twice on the Settings page. | It is shown once, at the bottom left. |
| 5 | Small | The choices on the Settings page did not look like buttons. | They do now. |

## Automatic tests

There are 204. The new ones cover turning encryption on and off, changing the password, the recovery key, wrong passwords, a cut at every step, cancelling, damaged or missing key files, a file that another program is using, locking by itself, and small windows at 150% scaling.

## Not tested

- Typing a password by hand in the finished exe.
- A real power cut, and a USB stick pulled out while converting. Killing the process is close to this, but not the same.
- Databases larger than 124 MB, and a disk that is full.
- Windows 10, a PC without a graphics card, a freshly installed PC, and running from a USB stick.
- The encryption has not been checked by an outside security expert.
