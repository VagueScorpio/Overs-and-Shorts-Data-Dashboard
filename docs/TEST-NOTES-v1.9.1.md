# Test notes: version 1.9.1

Tested December 23, 2026 on Windows 11, with made-up data only. Version 1.9 was used by hand from an empty folder. This version fixes the four things that found.

## Problems found in 1.9

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | The automatic lock could miss its time. The app was still open after almost 11 minutes, with the lock set to 10. It counted focus changes and the smallest mouse shake as use. | Only typing, clicks, scrolling and real mouse travel over the window count. |
| 2 | Small | **Save profile** was grey, and the reason showed only when you pointed at it. | The reason is written under the button. |
| 3 | Small | With an import half done, other pages said only "Nothing here yet". | They say an import is waiting, with a button to go back to it. |
| 4 | Small | Every column of a table had to be set by hand, even with matching headings. | Columns whose heading is exactly the name of a choice are filled in, for you to check. |

## The lock, 1.9 beside 1.9.1

Both finished exes ran side by side with encryption on and the lock at 10 minutes. Every 5 seconds each window got a one-pixel mouse shake, and every 30 seconds a change of focus.

| Time | 1.9 | 1.9.1 |
|---|---|---|
| 9 minutes 41 seconds | Open, no warning | "The app locks in 24 seconds" |
| 10 minutes 11 seconds | Open | Locked |
| 10 minutes 41 seconds | Still open | Locked. The password opened it, with the same totals |

What set off the first miss in 1.9 was not recorded, so this shows a cause that fits, not proof of that one case.

## Also checked

- All 246 automatic tests pass. Three are new: two for the lock and one for the headings.
- Fixes 2, 3 and 4 were tried in the finished exe.
- In 1.9, by hand: importing a workbook, a table with a bad cell and an unknown name, an own field in the pivot builder, reading a tilted scan, a wrong password, and a second copy on the same data. All worked.

## Not tested

- The other choices for the automatic lock, in the finished exe. Only 10 minutes was.
- Windows 10, a newly installed PC, real spreadsheets and scans, and printing.
