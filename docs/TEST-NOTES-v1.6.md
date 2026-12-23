# Test notes: version 1.6

Tested December 23, 2026 on Windows 11 at 125% scaling, with made-up data and made-up scans only.

## By hand, in the real exe

A copy of a version 1.5 database (41,586 records, 5 years, 50 attendants, 4 sites) was opened in the dark theme.

- It upgraded without a message. Totals, counts, attached files and the theme were kept.
- Four files were attached together: a PDF with one text page and two scanned pages, a crooked JPG, a very faint TIFF with a blank second page, and a 99.6 MB TIFF. The app found the 6 pages without text and offered to read them.
- All 6 were read in under 10 seconds. The upside-down, crooked PDF page came out upright, level and correct. The blank page was reported.
- A box was drawn around a table. All 12 cells were right. One was changed from 98 to 99 to test a correction, and 6 figures were saved for one site.
- The Transactions page then showed 2,127 transactions, 10,401.95 in volume and 0.61 errors per 100. These match the sums worked out by hand.
- Clicking the source of the 99 opened the page with the box on the original 98.
- One figure was taken from the faint page and saved for another site.
- Search found a figure on the scanned pages and said which pages were not checked.
- After closing and reopening the app, everything was still there.
- The app closed cleanly each time and left no extra files. The attached originals were not changed.

## Problems found

All are fixed.

| # | Level | What happened | Fix |
|---|---|---|---|
| 1 | High | After showing a PDF page, the app crashed as it closed. Windows lets go of its PDF parts too early. | The app keeps them until it ends. |
| 2 | High | Half of the figures on a very faint page were missed, and nothing said so. | The app clears up faint pages by itself and says when a page is faint. |
| 3 | Medium | Windows split figures, such as "1 ,204". | The app joins the pieces when it is clear they belong together. |
| 4 | Medium | Changes to a page's text were lost if the app was closed right away. | They are kept, marked as not checked. |
| 5 | Small | A speck beside a figure was read as a bullet. | It is dropped. |
| 6 | Small | At some window sizes, the date box ran off the side. | It moves to the next line. |
| 7 | Small | In the dark theme, the title bar could start white with white text. | It starts dark. |

## Automatic tests

There are 183. They read made-up scans that are turned, crooked, faded, speckled and low in resolution, and compare every cell. Others check damaged files, files with many pages, a PC without a reading language, links back to the page, small windows at 150% scaling, and that databases from every earlier version are upgraded with their records intact.

## Not tested

- Real scans and photos, and handwriting. Expect more mistakes than on made-up pages.
- A PC that has no reading language. The tests only pretend this.
- PDFs protected with a password.
- Languages other than English (United States).
- Windows 10, a PC without a graphics card, a freshly installed PC, and running from a USB stick.

Microsoft's documentation supports the Windows page reader only in apps installed as a Windows package. This app is not one. The reader works here, but a Windows update could change that.
