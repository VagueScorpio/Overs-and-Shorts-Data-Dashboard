# Test notes: version 1.2

Tested December 22, 2026 on Windows 11 at 125% scaling, with made-up data only.

## By hand, in the real exe

A database first made by version 1.0 (41,586 records, 5 years, 50 attendants, 4 sites) was opened, filtered, sorted and clicked through.

- Every total was unchanged from versions 1.0 and 1.1.
- The four sites added up to the same net, (11,670.25), and the same 19,470 errors as Home.
- Filters by record type and typed dates, the attendant search, sorting, dragging the scroll bar, opening records from a number, and going back all worked.

## Problems found

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | Medium | With "Shorts only" on, overs against shorts read 0.00, as if there were never any overs. | Say "Not shown", and why. |
| 2 | Medium | In a narrow window, the table's scroll bar was off the right edge. Known since 1.1. | Give the bar its own place at the window's edge. |
| 3 | Small | The sort arrow ran over the edge of narrow columns. | Make room for it. |
| 4 | Small | "Attendants" beside "People" in the sidebar was confusing. | Rename People to Names. |

## Automatic tests

Every filter and measure is checked against figures worked out by hand. Attendant, site, day, month and year totals must add up to the whole. The window tests click through each page and compare what they see with the engine's figures.

The speed target is 5 years for 50 attendants filtered in under 1 second. A test fails if filtering and redrawing the page takes longer. Working out every table took 0.02 to 0.1 seconds, in a slower test build.

## Not tested

- The Total overs and Total shorts cards with a real mouse, because the testing tool's own panel covered that part of the screen. The automatic tests click Total shorts, and other cards worked by hand.
- The fixes for problems 1 and 3 in the real exe. They were made after the hand test and are covered by automatic tests or pictures.
- Real-world spreadsheets. Only made-up ones have been used.
- A PC without a graphics card, a freshly installed PC, and running from a USB stick.
