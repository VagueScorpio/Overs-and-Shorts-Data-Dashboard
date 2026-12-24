# Overs and Shorts Data Dashboard

A portable Windows app for cash over/short records. Think of it as a filing cabinet with a set of lenses: data goes in once, and you look at it through whichever lens you need.

It runs offline from a single exe, needs no installer or admin rights, and sends nothing anywhere.

## Where it stands

Version 1.9 is complete: every planned feature is in. It adds a full test pass and a user manual, a Word file on the [releases page](../../releases). Version 1.9.1 fixes four things that hands-on testing found, first of all the automatic lock.

Upgrading from 1.5 or earlier? Copy your `data` folder first. Older versions cannot open a database that 1.6 or later has updated.

| Version | Adds |
|---|---|
| 1.0 | Database, sample data, home page, data table |
| 1.1 | Import wizard, profiles, validation, rollback |
| 1.2 | Filters, attendant and site views |
| 1.3 | Charts, calendar, patterns, compare |
| 1.4 | Pivot builder, saved views, flags |
| 1.5 | Notes, attendant info, transactions, custom fields, documents |
| 1.6 | Scanned page reader |
| 1.7 | Optional encryption |
| 1.8 | Exports, Legend, shareable reports, backup |
| 1.9 | Full test pass, user manual |
| 1.9.1 | A stricter automatic lock, and three smaller fixes |

## Using it

Put the exe in a folder you can write to and open it. Everything it saves goes in a `data` folder beside it. To move to another PC, copy the exe and that folder together.

### Importing

1. Choose **Import spreadsheets…**, or drop files on the window.
2. Show the app where things are by clicking on the preview. Save that as a profile and you only do it once.
3. Read what the checks found, see what will change, then import.

Your original files are never changed. Every import can be undone on the Imports page. Notes, comments and red numbers can be read only from xlsx and xlsm files.

### Reading scanned pages

1. On the **Documents** page, attach a scanned PDF or a picture.
2. Choose **Read the pages**, then **Check the pages…**.
3. Compare the text with the page picture, correct it, and save it.
4. To use a figure or a table, draw a box around it and say what it holds.

The PC can misread a page, and handwriting and poor scans may read badly. Nothing it reads counts until you save it. Every figure you take links back to its spot on the page.

This uses the page reader built into Windows 10 and later. If your PC has no language for it, the app explains how to add one. Microsoft supports this reader only in installed apps. It works in this portable one, but a Windows update could change that.

### Locking your data with a password

This is your choice, and it is off until you turn it on. Open **Settings**, choose **Protect my data with a password**, and keep the recovery key somewhere away from the PC. It is like putting the filing cabinet in a safe.

- Everything the app stores is then encrypted: records, original files, documents, scans, page text, notes, layouts and settings.
- Press **Lock now** when you walk away. The app also locks itself after 10 minutes without use. You can change that time.
- If you forget the password, the recovery key opens your data once and lets you choose a new one.
- **If you lose both the password and the recovery key, nobody can open your data again.**
- Always copy or move the whole `data` folder. The two `.key` files in it are needed to open the database.
- Copies of the folder made before you turned this on can still be read. So can files you save out of the app.

### Saving files

- **Export**, above the list of pages, saves the page on screen. Tables become Excel or CSV files, with every row. Charts become PNG or SVG files. The whole page becomes a PDF, Word or Markdown file.
- **Reports** puts a whole report together, for everyone, a site or an attendant. You tick what goes in.
- Every PDF, Word and Markdown file comes with a second file, the **Legend**. Figures carry a marker such as [A1]. The Legend says what each one means, how it was worked out and where it came from. It is like the key on a map.
- **Report to share with one attendant** shows that person their own figures beside the site average. It has no other names and no flags. If fewer than three other people have figures at the site, the average is left out, because it would give theirs away.
- Comments and notes stay out of a shared report unless you tick them. The app leaves out any that hold the name of someone else it knows. It cannot spot a nickname, so read them first.

Files you save can be read by anyone who has them, even when the app's own data is encrypted.

### Backing up

In **Settings**, **Back up everything** saves one zip with all your data. **Restore a backup** puts it back, here or on another PC. The app shows what is in the backup first, and saves a copy of what it replaces in the `backups` folder inside `data`.

If your data is encrypted, so is the backup, and it opens with the password or recovery key you had when you made it. If not, you can give the backup a password of its own. **There is no recovery key for that one.**

### Looking around

The filter bar on top applies to every page except Documents, Own fields, Imports, Names and Settings. Click an attendant or site to see more, and click a number to open the records behind it. Click a heading to sort.

- **Trends** shows change over time, by day, week, month or year.
- **Calendar** shows one square for each day.
- **Patterns** shows weekdays and parts of the month.
- **Distribution** shows how big the errors are.
- **Compare** puts attendants, sites, periods or saved views side by side.
- **Pivot builder** lets you pick the rows, columns and measure, then see them as a table or charts.
- **Flags** lists days, months and weekdays that are worth a look. A flag is not a conclusion, and you can change the rules.
- **Data table** lists every record. Click a date to add a note, type in figures or attach a file.
- **Notes** lists and searches your notes and the comments from your spreadsheets.
- **Transactions** holds how many were handled, so errors can be shown per 100. Days without a count are left out, not guessed.
- **Documents** keeps copies of files and searches their text. Figures can be read from a spreadsheet or CSV, and taken back.
- **Reports** makes a report to print or send.
- **Own fields** lets you add facts of your own, then filter and group by them.

**Saved views**, above the list of pages, keeps what is on screen under a name you choose.

Click any bar, square or box to open its records.

Streaks count calendar days. The files cannot show days off, so those count as clean.

To try it with made-up workbooks, run `cargo run --release -p osd-engine --example write_samples -- <folder>`.

If the folder is read-only, the app says so and asks for another one.

Unless you turn encryption on, anyone who can open the `data` folder can read it.

## Building it

You need Windows, [Rust](https://rustup.rs) 1.95 or later, the Visual Studio C++ build tools, and [Strawberry Perl](https://strawberryperl.com), which the encryption library's build uses. People who only run the app need none of these.

Put Strawberry Perl ahead of any other Perl, then build:

```powershell
$env:PATH = "C:\Strawberry\perl\bin;$env:PATH"
cargo test --workspace
cargo build --release
```

The first build takes several minutes because it compiles OpenSSL. Later builds reuse it.

## How it is laid out

| Folder | Job |
|---|---|
| `crates/engine` | Money, records, measures, sample data. No screens and no disk access. |
| `crates/import` | Reads spreadsheets, layout profiles, checks and the text in documents. |
| `crates/scan` | Page pictures: cleans them up and reads them with Windows. |
| `crates/export` | Turns tables, charts and reports into files. |
| `crates/storage` | The database, held in one file, its encryption and its backups. |
| `crates/app` | The window. It shows what the engine works out. |

## Privacy

Never add real work or employee data to this repo. `.gitignore` blocks spreadsheets, documents and databases. The one exception is `tests/fixtures/synthetic/`, for made-up data only.

## License

[MIT](LICENSE). The app is built with other people's open-source work. [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) lists it, with the license texts. After you change a library, run `perl tools/notices.pl` to bring that file up to date.
