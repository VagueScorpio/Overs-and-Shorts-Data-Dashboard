# Test notes: version 1.1

Tested December 22, 2026 on Windows 11 at 125% scaling, with made-up data only.

## By hand, in the real exe

Three workbooks (3 years, 4 sites, 50 attendants) were picked in the file window, laid out by clicking, dragging and typing, checked, imported, viewed and undone.

- All 25,619 figures and 997 of 997 comments came in, and every total agreed. The import took about a second.
- Data made by the published version 1.0 (41,586 records) opened in version 1.1 with every total unchanged.
- After the undo, no attendant name was left in the database file.

## Problems found

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Serious | With the daily rows set too short, the missing days showed up only as thousands of separate warnings. On a sheet with no totals or notes, there would have been no warning at all. | Say which dated rows were missed, at the top of the list. |
| 2 | Serious | An attendant added in a column outside the layout was skipped without a word. | Point out any named column that has figures but is not in the layout. |
| 3 | Medium | On the Check step, problems were listed below a long table of tabs. | List problems first. |
| 4 | Medium | The app started the Vulkan and OpenGL graphics drivers as well as DirectX, though it needs only one. | Start DirectX 12 only. Windows has a software version for a PC with no graphics card. |
| 5 | Medium | File windows opened in the corner of the screen and could get lost behind the app. | Tie them to the app window. |
| 6 | Medium | Three drop-down lists had no name for screen readers. | Name them. |
| 7 | Medium | Row and column headings in the preview were dark text on dark colors. | Use lighter colors. |
| 8 | Small | In a small window, the tab list ran off the right edge. | Shrink it to fit. |
| 9 | Small | "You can undo it here" stayed on screen on other pages. | Clear messages when the page changes. |
| 10 | Small | After saving a profile, the list still said "Choose a layout". | Show the profile's name. |

## Automatic tests

They cover the whole import path: reading, checking, comparing, cancelling partway, importing, importing again, and undoing. Sample workbooks must read back exactly as they were written, cell by cell.

The window tests crashed twice in all, once while testing version 1.0. Crash records show both happened inside AMD's graphics drivers (OpenGL once, DirectX once) while several test windows were starting them at the same moment. The tests now share one graphics device, and the app starts only DirectX 12. The crash was rare, so clean runs since then are a good sign, not proof.

## Not tested

- Dragging files from File Explorer with a real mouse. The automatic tests hand the app dropped files directly.
- Real-world spreadsheets. Only made-up ones have been used.
- A PC without a graphics card, a freshly installed PC, and running from a USB stick.
