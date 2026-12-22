# Hands-on test notes: version 1.0

Tested December 22, 2026 on Windows 11 at 125% scaling, by driving the real exe with made-up data (5 years, 50 attendants, 4 sites).

## Problems found

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Serious | "Remove sample data" emptied the screen, but names and comments could still be read inside the database file. | Wipe removed data and shrink the file. |
| 2 | Serious | Two copies of the app could use one data folder. One kept showing figures the other had removed. | Let only one copy use a data folder. |
| 3 | Medium | The window could open with its bottom edge below the screen, hiding the theme button. | Open centered. |
| 4 | Medium | Starting in dark mode left the title and window buttons white on white. | Set the title bar color again once the window is showing. |
| 5 | Medium | A theme picked during a load was lost if the app was closed before the load ended. | Save it on closing. |
| 6 | Medium | Home, End, Page Up, Page Down and the arrow keys did nothing in the data table. | Add them. |
| 7 | Medium | At the smallest window size, the Amount column was out of view. | Raise the smallest width. |
| 8 | Medium | The folder picker opened in Documents, which often syncs to OneDrive. Employee data could be copied to the cloud unnoticed. | Open it beside the app, and warn when the data folder is inside OneDrive. |
| 9 | Small | Removing data showed 0% the whole time, with a Cancel button that did nothing. | Show a plain "working" sign with no Cancel. |
| 10 | Small | Cancelling a load gave no confirmation. | Say that nothing was loaded. |
| 11 | Small | The table's scroll bar was almost invisible. | Use a solid scroll bar. |
| 12 | Small | Shorts and overs did not line up at the decimal point. | Line them up. |
| 13 | Small | The damaged-file message led with passwords, which this version does not have. | Reword it. |
| 14 | Small | The progress bar was drawn too low for one frame, then jumped up. | Give it a fixed height. |

## Worked as intended

- Opened in about half a second from a clean folder, and from a folder with spaces and accents in its name.
- Loaded 41,586 records in about a second. Totals agreed with each other.
- Cancelling a load, or closing the app during one, left no partial data.
- Scrolling, the scroll bar, column resizing, hover tips, both themes, and Tab and Space.
- A read-only folder, a damaged database and a database from a newer version each gave a clear message. The damaged file was not changed.
- Used no processor time when idle, and about 310 MB of memory.

## Not tested by hand, or left for later

- Picking a folder in the folder picker. It opens and cancels correctly.
- In a narrow window, the up-and-down scroll bar sits past the right edge until you scroll sideways. The mouse wheel and keys still work. To be fixed with the full data table in version 1.2.
- A PC with no graphics card, a clean PC, and running from a USB stick.
