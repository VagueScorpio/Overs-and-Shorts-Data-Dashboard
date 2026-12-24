//! Reads made-up scans with the reader built into Windows. These need at least
//! one Windows reading language on the PC.

use osd_scan::synthetic::{Page, make_bmp, make_pdf, make_tiff, spoil};
use osd_scan::{Area, Grid, Pages, Picture, Recipe, languages, lines, read, tidy_and_read, upright};
use std::io::Cursor;
use std::sync::LazyLock;

const TABLE: [[&str; 4]; 7] = [
    ["Date", "Attendant", "Transactions", "Sales"],
    ["3/14/2024", "Aster Testwell", "412", "1,250.75"],
    ["3/15/2024", "Birch Samplefield", "98", "310.00"],
    ["3/16/2024", "Cedar Mockridge", "1,204", "8,841.20"],
    ["3/17/2024", "Dune Fakenham", "7", "22.50"],
    ["3/18/2024", "Ember Demoson", "305", "990.05"],
    ["3/19/2024", "Fern Placeholt", "560", "1,777.60"],
];
const CELLS: usize = 28;

/// The table as a page at 300 dots an inch.
static PAGE: LazyLock<Picture> = LazyLock::new(|| {
    let mut words = vec![(72.0, 80.0, 18.0, "Daily counts for the demo site")];
    for (r, row) in TABLE.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            words.push(([72.0, 170.0, 330.0, 450.0][c], 130.0 + r as f32 * 26.0, 12.0, *text));
        }
    }
    Pages::open("a.pdf", &make_pdf(&[Page::Text(&words)])).unwrap().page(0).unwrap()
});

fn tongue() -> String {
    languages().first().expect("these tests need a Windows reading language").tag.clone()
}

/// How many of the table's cells were read exactly.
fn right(p: &Picture) -> usize {
    let g = Grid::of(&read(p, &tongue()).unwrap(), p);
    let all: Vec<&str> = g.rows.iter().flatten().map(|c| c.text.as_str()).collect();
    TABLE.iter().flatten().filter(|t| all.contains(*t)).count()
}

#[test]
fn a_clean_page_becomes_a_table() {
    let p = &*PAGE;
    assert_eq!((p.width, p.height), (2550, 3300));
    let words = read(p, &tongue()).unwrap();
    let text = lines(&words);
    assert!(text.starts_with("Daily counts for the demo site\n"), "{text}");
    assert!(text.contains("3/16/2024 Cedar Mockridge 1,204 8,841.20"), "one line for each row: {text}");
    let g = Grid::of(&words, p);
    assert_eq!((g.rows.len(), g.columns()), (8, 4));
    for (r, row) in TABLE.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            let cell = &g.rows[r + 1][c];
            assert!(cell.text == *text || cell.missed, "{text} was read as {:?}, and nothing says so", cell.text);
        }
    }
    // Where a figure is on the page, which is what a link goes back to.
    let at = g.rows[4][3].area.unwrap();
    assert_eq!(lines(&read(&p.cut(&at), &tongue()).unwrap()).replace(' ', ""), "8,841.20");
    let (x, y) = (450.0 / 612.0, 208.0 / 792.0);
    assert!((at.left - x).abs() < 0.01 && at.top < y && (at.bottom - y).abs() < 0.01, "{at:?}");
}

#[test]
fn crooked_pages_are_leveled() {
    for tilt in [-7.0f32, -2.3, 0.0, 1.4, 12.0] {
        let bent = PAGE.tilted(tilt);
        let found = bent.leveling();
        assert!((found + tilt).abs() <= 0.2, "a tilt of {tilt} was measured as {found}");
        assert!(right(&bent.tilted(found)) >= CELLS - 1, "tilt {tilt}");
    }
}

#[test]
fn faded_and_speckled_pages_are_cleared() {
    for (fade, specks, least) in [(0.4, 10, CELLS - 1), (0.7, 20, CELLS - 1), (0.88, 10, CELLS - 2)] {
        let mut bad = spoil(&PAGE, fade, specks);
        bad.sharpen(100);
        assert!(right(&bad) >= least, "faded by {fade}");
    }
    for fade in [0.8, 0.88] {
        let (recipe, words) = tidy_and_read(&spoil(&PAGE, fade, 8), &tongue()).unwrap();
        assert_eq!(recipe.contrast, 100, "it was not readable as it was");
        assert!(lines(&words).contains("Cedar Mockridge") && lines(&words).contains("8,841.20"), "{}", lines(&words));
    }
    // The app warns about faint pages, and only about those.
    let one_word =
        Pages::open("a.pdf", &make_pdf(&[Page::Text(&[(72.0, 90.0, 10.0, "98")])])).unwrap().page(0).unwrap();
    for (page, faint) in [
        (PAGE.clone(), false),
        (spoil(&PAGE, 0.3, 12), false),
        (one_word, false),
        (spoil(&Picture::white(850, 1100), 0.0, 12), false),
        (spoil(&PAGE, 0.7, 12), true),
        (spoil(&PAGE, 0.88, 8), true),
    ] {
        assert_eq!(page.is_faint(), faint);
    }
}

#[test]
fn low_resolution_pages() {
    for (dpi, least) in [(150, CELLS - 1), (100, CELLS - 4)] {
        let small = PAGE.sized(PAGE.width * dpi / 300, PAGE.height * dpi / 300);
        assert!(right(&small) >= least, "{dpi} dots an inch");
    }
}

#[test]
fn pages_on_their_side_or_upside_down() {
    for turns in 0..4 {
        assert_eq!(upright(&PAGE.turned(turns), &tongue()).unwrap(), (4 - turns) % 4, "turned {turns} times");
    }
    let bent = PAGE.turned(3).tilted(2.0);
    let (recipe, words) = tidy_and_read(&bent, &tongue()).unwrap();
    assert_eq!(recipe.turns, 1);
    assert!((recipe.tilt + 2.0).abs() <= 0.2, "{recipe:?}");
    assert!(lines(&words).contains("3/16/2024 Cedar Mockridge 1,204 8,841.20"));
}

#[test]
fn every_kind_of_file_opens() {
    let small = PAGE.cut(&Area { left: 0.1, top: 0.08, right: 0.9, bottom: 0.45 });
    let half = small.sized(small.width / 2, small.height / 2);
    let as_image = |p: &Picture| {
        let rgb = p.dots.as_chunks::<4>().0.iter().flat_map(|d| [d[0], d[1], d[2]]).collect();
        image::RgbImage::from_raw(p.width as u32, p.height as u32, rgb).unwrap()
    };
    let save = |kind| {
        let mut out = Cursor::new(Vec::new());
        as_image(&small).write_to(&mut out, kind).unwrap();
        out.into_inner()
    };
    for (name, bytes) in [
        ("a.PNG", save(image::ImageFormat::Png)),
        ("a.jpg", save(image::ImageFormat::Jpeg)),
        ("a.bmp", make_bmp(&small)),
        ("a.tif", make_tiff(&[&small])),
    ] {
        let pages = Pages::open(name, &bytes).unwrap();
        assert_eq!(pages.count, 1);
        let p = pages.page(0).unwrap();
        assert_eq!((p.width, p.height), (small.width, small.height), "{name}");
        let text = lines(&read(&p, &tongue()).unwrap());
        assert!(text.contains("Fern Placeholt 560"), "{name}: {text}");
    }
    let many = Pages::open("a.tiff", &make_tiff(&[&small, &half])).unwrap();
    assert_eq!((many.count, many.page(1).unwrap().width), (2, half.width));
    let scan = Pages::open("scan.pdf", &make_pdf(&[Page::Scan(&half), Page::Text(&[])])).unwrap();
    assert_eq!(scan.count, 2);
    assert!(lines(&read(&scan.page(0).unwrap(), &tongue()).unwrap()).contains("Fern"));
    assert_eq!(lines(&read(&scan.page(1).unwrap(), &tongue()).unwrap()), "", "a blank page has no text");
}

#[test]
fn damaged_files_say_so() {
    let good = make_tiff(&[&PAGE.sized(200, 260)]);
    for name in ["a.pdf", "a.png", "a.jpg", "a.tif", "a.bmp"] {
        for bytes in [&b""[..], b"\x89PNG", b"%PDF-1.4 nothing", &good[..40]] {
            if let Ok(p) = Pages::open(name, bytes) {
                assert!(p.page(0).is_err(), "{name}");
            }
        }
    }
    let pages = Pages::open("a.tif", &good).unwrap();
    assert!(pages.page(5).unwrap_err().contains("page 6"));
}

#[test]
fn tools_do_what_they_say() {
    let mut p = Picture::white(40, 20);
    p.dots[..4].copy_from_slice(&[0, 0, 0, 255]);
    let right = p.turned(1);
    assert_eq!((right.width, right.height, right.light(19, 0)), (20, 40, 0), "the corner moves to the right");
    assert_eq!(right.turned(3), p);
    let crop = Area { left: 0.5, top: 0.5, right: 1.0, bottom: 1.0 };
    let r = Recipe { crop: Some(crop), ..Recipe::default() };
    assert_eq!((r.apply(&p).width, r.apply(&p).height), (20, 10));
    assert_eq!(Recipe::default().apply(&p), p);
    let inner = crop.inside(&Area { left: 0.0, top: 0.5, right: 0.5, bottom: 1.0 });
    assert_eq!(inner, Area { left: 0.5, top: 0.75, right: 0.75, bottom: 1.0 });
    assert_eq!(Area::between((0.9, 1.4), (0.2, -1.0)), Area { left: 0.2, top: 0.0, right: 0.9, bottom: 1.0 });
    // Nothing breaks on odd sizes.
    for (w, h) in [(1, 1), (1, 50), (50, 1)] {
        let mut p = Picture::white(w, h);
        p.sharpen(100);
        assert_eq!(p.leveling(), 0.0);
        p.tilted(5.0).cut(&Area { left: 0.99, top: 0.99, right: 0.99, bottom: 0.99 }).turned(1);
        assert_eq!(Grid::of(&read(&p, &tongue()).unwrap(), &p), Grid::default());
    }
}

/// Windows does the opening, so this checks that nothing it gives back can
/// stop the app. Set OSD_ROUNDS for a longer run.
#[test]
fn spoiled_files_never_stop_the_app() {
    let rounds = std::env::var("OSD_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(40u64);
    let small = PAGE.sized(300, 380);
    let photo = |format| {
        let rgb = small.dots.chunks(4).flat_map(|d| [d[0], d[1], d[2]]).collect();
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_raw(300, 380, rgb).unwrap().write_to(&mut out, format).unwrap();
        out.into_inner()
    };
    let files = [
        ("a.pdf", make_pdf(&[Page::Text(&[(72.0, 80.0, 18.0, "Daily counts")]), Page::Scan(&small)])),
        ("a.tif", make_tiff(&[&small, &small])),
        ("a.bmp", make_bmp(&small)),
        ("a.png", photo(image::ImageFormat::Png)),
        ("a.jpg", photo(image::ImageFormat::Jpeg)),
    ];
    for (name, good) in files {
        let (mut shown, mut refused) = (0, 0);
        for round in 0..rounds {
            let mut bad = good.clone();
            let mut n = round.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            for _ in 0..=round % 5 {
                n = (n ^ (n >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                // Half of the damage goes in the first bytes, where the sizes are.
                let reach = if n % 2 == 0 { bad.len().min(200) } else { bad.len() };
                let at = (n >> 8) as usize % reach;
                bad[at] = (n >> 40) as u8;
                if n % 11 == 0 {
                    bad.truncate(at.max(1));
                }
            }
            let Ok(pages) = Pages::open(name, &bad) else {
                refused += 1;
                continue;
            };
            for page in 0..pages.count.min(3) {
                shown += u32::from(pages.page(page).is_ok_and(|p| p.dots.len() == p.width * p.height * 4));
            }
        }
        println!("{name}: {rounds} tries, {refused} refused, {shown} pages shown");
    }
}
