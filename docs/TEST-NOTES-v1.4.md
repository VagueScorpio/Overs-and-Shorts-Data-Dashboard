# Test notes: version 1.4

Tested December 22, 2026 on Windows 11 at 125% scaling, with made-up data only.

## By hand, in the real exe

A copy of a version 1.3 database (41,586 records, 5 years, 50 attendants, 4 sites) was opened in the dark theme.

- It upgraded without a message. Totals were unchanged, and the dark theme was remembered.
- With a real mouse, a pivot was sorted by its total. Pointing at a cell showed 119 errors, net (84.07), gross 564.45, and clicking it opened 119 records with the same figures. A bar worked the same way, with 116 errors.
- Those records were saved as a view, and opened again from another page.
- Changing the unusual day rule from 2.0 to 3.0 cut the flags from 1,102 to 932.
- After closing and reopening the app, the rule and the saved view were still there.

## Problems found

The automatic tests and their pictures found these. All are fixed.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | High | In a small or scaled window, the longer list of pages ran under the theme button and hid Imports and Names. | The list scrolls. |
| 2 | Medium | 24 line charts of 5 years took 1.6 seconds to draw. | Charts out of sight are not drawn. It now takes about 0.6 seconds. |
| 3 | Small | The Saved views menu pushed the filter bar onto a second line. | It moved above the list of pages. |
| 4 | Small | A shaded table had no shading when every value was the same. | It is shaded evenly. |
| 5 | Small | The reason for a flag was too long for its column. | The wording is shorter. In a narrow window the longest are still cut short with "…". |

During the mouse test, the Rules button ignored some clicks. The cause was another program's window lying on top of it, not the app. With that window out of the way, the button worked.

## Automatic tests

There are 134. Pivots and flags are checked against figures worked out by hand. Other tests check that saved views survive a restart, and that databases from every earlier version are upgraded with their records intact.

With 5 years of data for 50 attendants, every new page must open or change in under 1 second. The slowest was the 24 line charts, at about 0.6 seconds in a slower test build.

## Not tested

- Comparing saved views, line charts and the weekday flag in the real exe. The automatic tests cover all three. The made-up data has no weekday flags at the standard rules.
- Real-world spreadsheets. Only made-up ones have been used.
- A PC without a graphics card, a freshly installed PC, and running from a USB stick.
