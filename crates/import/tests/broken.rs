//! Damages files in many ways and reads them. The app must always answer, with
//! an error or with what is left, and never stop or hang.
//!
//! For a longer run: set OSD_ROUNDS to the number of tries for each file, and
//! OSD_MORE_FILES to a folder with other files to damage.

use osd_engine::synthetic::{Plan, generate};
use osd_import::{Book, Choices, Profile, TableMap, find_text, guess_heading, read, read_table};
use rust_xlsxwriter::{Note, Workbook};
use std::io::{Cursor, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Changes, cuts, repeats or swaps a few pieces.
fn spoil(bytes: &mut Vec<u8>, dice: &mut Dice) {
    for _ in 0..=dice.below(6) {
        if bytes.is_empty() {
            return;
        }
        let at = dice.below(bytes.len());
        let len = dice.below(40).min(bytes.len() - at);
        match dice.below(7) {
            0 => bytes[at] = dice.below(256) as u8,
            1 => bytes[at] ^= 1 << dice.below(8),
            2 => bytes.truncate(at),
            3 => drop(bytes.drain(at..at + len)),
            4 => {
                let piece = bytes[at..at + len].to_vec();
                (0..=dice.below(30)).for_each(|_| drop(bytes.splice(at..at, piece.iter().copied())));
            }
            5 => bytes[at..at + len].fill([0, 0xFF, b'9', b'<'][dice.below(4)]),
            _ => {
                let from = dice.below(bytes.len() - len);
                bytes.copy_within(from..from + len, at);
            }
        }
    }
}

/// The same for one part inside a zip, which its checksum would otherwise catch.
fn spoil_inside(bytes: &[u8], dice: &mut Dice) -> Vec<u8> {
    let mut old = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let pick = dice.below(old.len());
    let mut new = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..old.len() {
        let mut part = old.by_index(i).unwrap();
        let mut body = Vec::new();
        part.read_to_end(&mut body).unwrap();
        if i == pick {
            spoil(&mut body, dice);
        }
        new.start_file(part.name().unwrap(), SimpleFileOptions::default()).unwrap();
        new.write_all(&body).unwrap();
    }
    new.finish().unwrap().into_inner()
}

fn files() -> Vec<(String, Vec<u8>)> {
    let sample = generate(Plan { attendants: 2, sites: 1, ..Plan::SMALL }, |_| true).unwrap().files.remove(0).bytes;
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet.write(0, 0, "Date").unwrap().write(1, 0, "3/14/2024").unwrap().write(1, 1, -2.5).unwrap();
    sheet.write_formula(2, 1, "=B2*2").unwrap().insert_note(1, 1, &Note::new("counted twice")).unwrap();
    let small = book.save_to_buffer().unwrap();
    let mut word = ZipWriter::new(Cursor::new(Vec::new()));
    word.start_file("word/document.xml", SimpleFileOptions::default()).unwrap();
    word.write_all(b"<w:document><w:body><w:p><w:r><w:t>Tom &amp; Jan&#8217;s</w:t></w:r></w:p></w:body></w:document>")
        .unwrap();
    let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] \
        /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources \
        << /Font << /F1 5 0 R >> >> >>\nendobj\n4 0 obj\n<< /Length 39 >>\nstream\nBT /F1 12 Tf 72 720 Td (Late) Tj ET  \
        \nendstream\nendobj\n5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\ntrailer\n<< /Size 6 \
        /Root 1 0 R >>\n%%EOF\n";
    let mut all = vec![
        ("sample.xlsx".to_owned(), sample),
        ("small.xlsx".to_owned(), small),
        ("letter.docx".to_owned(), word.finish().unwrap().into_inner()),
        ("letter.pdf".to_owned(), pdf.to_vec()),
        ("table.csv".to_owned(), b"Date,Ann,\"Bo, B\"\n3/14/2024,-2.50,(1.00)\n3/15/2024,\"1,204\",0\n".to_vec()),
    ];
    if let Some(folder) = std::env::var_os("OSD_MORE_FILES") {
        for f in std::fs::read_dir(folder).unwrap() {
            let path = f.unwrap().path();
            all.push((path.file_name().unwrap().to_str().unwrap().to_owned(), std::fs::read(path).unwrap()));
        }
    }
    all
}

/// Everything the app does with a file before the user sees it.
fn use_file(name: &str, bytes: Vec<u8>) -> bool {
    let _ = find_text(name, &bytes);
    let Ok(book) = Book::read(name, bytes, || true) else { return false };
    let books = [book];
    let _ = read(&books, &Profile::example(), &Choices::default());
    for tab in &books[0].tabs {
        let map = TableMap { heading: guess_heading(tab), ..TableMap::default() };
        let _ = read_table(tab, &map, &[]);
    }
    true
}

#[test]
fn damaged_files_never_stop_the_app() {
    let rounds = std::env::var("OSD_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(60);
    std::panic::set_hook(Box::new(|_| ()));
    let wrong: Vec<String> = std::thread::scope(|s| {
        let tries: Vec<_> = files()
            .into_iter()
            .map(|(name, good)| {
                s.spawn(move || {
                    let (mut wrong, mut slowest, mut opened) = (Vec::new(), Duration::ZERO, 0);
                    for round in 0..rounds {
                        let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (round + 1));
                        let mut bad = good.clone();
                        if good.starts_with(b"PK") && round % 4 != 0 {
                            bad = spoil_inside(&good, &mut dice);
                        } else {
                            spoil(&mut bad, &mut dice);
                        }
                        let start = Instant::now();
                        match catch_unwind(AssertUnwindSafe(|| use_file(&name, bad))) {
                            Ok(ok) => opened += u32::from(ok),
                            Err(_) => wrong.push(format!("{name}, round {round}: stopped")),
                        }
                        let took = start.elapsed();
                        slowest = slowest.max(took);
                        if took > Duration::from_secs(20) {
                            wrong.push(format!("{name}, round {round}: took {took:?}"));
                        }
                    }
                    println!("{name}: {rounds} tries, {opened} still opened, slowest {slowest:?}");
                    wrong
                })
            })
            .collect();
        tries.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}
