# Test notes: version 1.3

Tested December 22, 2026 on Windows 11 at 125% scaling, with made-up data only.

## By hand, in the real exe

A database first made by version 1.0 (41,586 records, 5 years, 50 attendants, 4 sites) was opened in the dark theme.

- Totals were unchanged from earlier versions.
- With a real mouse, pointing at a calendar square and a trend bar showed figures that matched the records a click then opened: 16 errors, net 13.33, and 14 errors, net (56.52).
- Scrolling back through the day chart, the Patterns page, the Distribution page and comparing two attendants all worked.

## Problems found

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | In a small window, the table under the trend chart had no room. | The page scrolls, and the table keeps its space. |
| 2 | Medium | Pages shared one scroll position, so Compare could open partly scrolled down. | Each page keeps its own place. |
| 3 | Medium | The Tab key could move to something out of sight. | Pages scroll to follow it. |
| 4 | Small | The calendar's color key was cut off in a narrow window. | It wraps to the next line. |
| 5 | Small | The last two dates under the day chart overlapped. | One is left out when they would touch. |

## Automatic tests

There are 116. Trends, patterns, box plots, histograms and changes are checked against figures worked out by hand. However the data is cut, the pieces must add up to the whole, and a bar's filter must open exactly the records it counts.

The window tests read each chart by keyboard, open its records and compare them with the engine's figures. One also uses mouse events on a trend bar. With 5 years of data for 50 attendants, each chart page must open in under 1 second. The slowest took about 0.25 seconds, in a slower test build.

## Not tested

- Comparing periods and using charts by keyboard in the real exe. The automatic tests cover both.
- The fix for problem 2 in the real exe. It was made after the mouse test, and has its own automatic test.
- Chart colors with a color-blindness checker. They come from a published set that was checked, and the direction of a bar or its pop-up says the same thing.
- Real-world spreadsheets. Only made-up ones have been used.
- A PC without a graphics card, a freshly installed PC, and running from a USB stick.
