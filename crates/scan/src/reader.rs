//! The parts of Windows that open pictures and PDF pages and read text.

use crate::grid::rows;
use crate::picture::{Area, Picture, Recipe};
use crate::synthetic::{Page, make_pdf};
use std::sync::Once;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Globalization::Language as WindowsLanguage;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
    ExifOrientationMode, SoftwareBitmap,
};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::Streams::InMemoryRandomAccessStream;
use windows::core::{HSTRING, Result};

/// The longest side a page is kept at. A letter page at 300 dots an inch fits.
const LONGEST: u32 = 4000;

/// A language Windows can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// Such as `en-US`.
    pub tag: String,
    pub name: String,
}

/// A word and where it is on the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub area: Area,
    /// Words with the same number were read as one line.
    pub line: usize,
}

enum Kind {
    Pdf(PdfDocument),
    Pictures(BitmapDecoder),
}

/// An opened PDF or picture file.
pub struct Pages {
    kind: Kind,
    pub count: u32,
}

/// Languages that can be read on this PC, the user's own first.
pub fn languages() -> Vec<Language> {
    let find = || -> Result<Vec<Language>> {
        let of =
            |l: WindowsLanguage| Ok(Language { tag: l.LanguageTag()?.to_string(), name: l.DisplayName()?.to_string() });
        let mut all = OcrEngine::AvailableRecognizerLanguages()?.into_iter().map(of).collect::<Result<Vec<_>>>()?;
        if let Ok(own) = OcrEngine::TryCreateFromUserProfileLanguages().and_then(|e| of(e.RecognizerLanguage()?)) {
            all.sort_by_key(|l| l.tag != own.tag);
        }
        Ok(all)
    };
    find().unwrap_or_default()
}

fn stream(bytes: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let s = InMemoryRandomAccessStream::new()?;
    s.WriteAsync(&CryptographicBuffer::CreateFromByteArray(bytes)?)?.join()?;
    s.Seek(0)?;
    Ok(s)
}

fn picture(decoder: &BitmapDecoder, frame: u32) -> Result<Picture> {
    let frame = decoder.GetFrameAsync(frame)?.join()?;
    let (w, h) = (frame.PixelWidth()?, frame.PixelHeight()?);
    let longest = w.max(h).max(1);
    let transform = BitmapTransform::new()?;
    let (mut wide, mut high) = (frame.OrientedPixelWidth()?, frame.OrientedPixelHeight()?);
    if longest > LONGEST {
        let fit = |n: u32| (u64::from(n) * u64::from(LONGEST) / u64::from(longest)).max(1) as u32;
        transform.SetScaledWidth(fit(w))?;
        transform.SetScaledHeight(fit(h))?;
        transform.SetInterpolationMode(windows::Graphics::Imaging::BitmapInterpolationMode::Fant)?;
        (wide, high) = (fit(wide), fit(high));
    }
    let data = frame
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let mut dots = data.DetachPixelData()?.to_vec();
    // See-through parts become white paper.
    for d in dots.as_chunks_mut::<4>().0 {
        let a = u32::from(d[3]);
        if a < 255 {
            (0..3).for_each(|i| d[i] = ((u32::from(d[i]) * a + 255 * (255 - a)) / 255) as u8);
            d[3] = 255;
        }
    }
    dots.resize(wide as usize * high as usize * 4, 255);
    Ok(Picture { width: wide as usize, height: high as usize, dots })
}

/// Keeps one blank PDF open until the app ends. When the last drawn PDF closes,
/// Windows lets go of its drawing parts too early and the app crashes on exit.
fn keep_pdf_parts() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let keep = || -> Result<()> {
            let blank = make_pdf(&[Page::Text(&[])]);
            let pdf = PdfDocument::LoadFromStreamAsync(&stream(&blank)?)?.join()?;
            pdf.GetPage(0)?.RenderToStreamAsync(&InMemoryRandomAccessStream::new()?)?.join()?;
            std::mem::forget(pdf);
            Ok(())
        };
        let _ = keep();
    });
}

impl Pages {
    pub fn open(name: &str, bytes: &[u8]) -> std::result::Result<Pages, String> {
        let is_pdf = name.to_ascii_lowercase().ends_with(".pdf");
        let open = || -> Result<Pages> {
            let s = stream(bytes)?;
            if is_pdf {
                keep_pdf_parts();
                let pdf = PdfDocument::LoadFromStreamAsync(&s)?.join()?;
                Ok(Pages { count: pdf.PageCount()?, kind: Kind::Pdf(pdf) })
            } else {
                let decoder = BitmapDecoder::CreateAsync(&s)?.join()?;
                Ok(Pages { count: decoder.FrameCount()?, kind: Kind::Pictures(decoder) })
            }
        };
        open().map_err(|e| {
            // Windows gives this code when a PDF wants a password.
            if is_pdf && e.code().0 as u32 == 0x8007_052B {
                return "This PDF is protected with a password, so its pages cannot be shown.".to_owned();
            }
            let what = if is_pdf { "PDF" } else { "picture" };
            format!("Windows could not open this {what}. It may be damaged. ({:#010X})", e.code().0)
        })
    }

    /// One page, counted from 0.
    pub fn page(&self, index: u32) -> std::result::Result<Picture, String> {
        let show = || match &self.kind {
            Kind::Pictures(decoder) => picture(decoder, index),
            Kind::Pdf(pdf) => {
                let page = pdf.GetPage(index)?;
                let size = page.Size()?;
                let options = PdfPageRenderOptions::new()?;
                // Sizes are in 1/96 inch. This is 300 dots an inch, or less for posters.
                let scale = (300.0 / 96.0f32).min(LONGEST as f32 / size.Width.max(size.Height).max(1.0));
                options.SetDestinationWidth((size.Width * scale).round().max(1.0) as u32)?;
                options.SetDestinationHeight((size.Height * scale).round().max(1.0) as u32)?;
                options.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
                options.SetIsIgnoringHighContrast(true)?;
                let s = InMemoryRandomAccessStream::new()?;
                page.RenderWithOptionsToStreamAsync(&s, &options)?.join()?;
                s.Seek(0)?;
                picture(&BitmapDecoder::CreateAsync(&s)?.join()?, 0)
            }
        };
        show().map_err(|e| format!("Windows could not show page {}. ({:#010X})", index + 1, e.code().0))
    }
}

/// White space around the picture. Text that touches the edge reads badly.
const MARGIN: usize = 40;

/// The words on a picture, in the order Windows read them.
pub fn read(picture: &Picture, language: &str) -> std::result::Result<Vec<Word>, String> {
    let read = || -> Result<Vec<Word>> {
        let most = OcrEngine::MaxImageDimension()? as usize;
        let room = most.saturating_sub(MARGIN * 2).max(1);
        // Small pictures are enlarged, because small print reads badly.
        let longest = picture.width.max(picture.height).max(1);
        let scale = (2400.0 / longest as f64).clamp(1.0, 3.0).min(room as f64 / longest as f64);
        let (w, h) = ((picture.width as f64 * scale) as usize, (picture.height as f64 * scale) as usize);
        let sized = if scale == 1.0 { picture.clone() } else { picture.sized(w, h) };
        let mut sheet = Picture::white(sized.width + MARGIN * 2, sized.height + MARGIN * 2);
        for y in 0..sized.height {
            let to = ((y + MARGIN) * sheet.width + MARGIN) * 4;
            let from = y * sized.width * 4;
            sheet.dots[to..to + sized.width * 4].copy_from_slice(&sized.dots[from..from + sized.width * 4]);
        }
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &CryptographicBuffer::CreateFromByteArray(&sheet.dots)?,
            BitmapPixelFormat::Rgba8,
            sheet.width as i32,
            sheet.height as i32,
        )?;
        let gray = SoftwareBitmap::Convert(&bitmap, BitmapPixelFormat::Gray8)?;
        let engine = OcrEngine::TryCreateFromLanguage(&WindowsLanguage::CreateLanguage(&HSTRING::from(language))?)?;
        let result = engine.RecognizeAsync(&gray)?.join()?;
        let mut words = Vec::new();
        for (line, l) in result.Lines()?.into_iter().enumerate() {
            for word in l.Words()? {
                let r = word.BoundingRect()?;
                let x = |v: f32| (v - MARGIN as f32) / sized.width as f32;
                let y = |v: f32| (v - MARGIN as f32) / sized.height as f32;
                let area = Area::between((x(r.X), y(r.Y)), (x(r.X + r.Width), y(r.Y + r.Height)));
                words.push(Word { text: word.Text()?.to_string(), area, line });
            }
        }
        drop_specks(&mut words);
        join_figures(&mut words, sized.width as f32 / sized.height as f32);
        Ok(words)
    };
    read().map_err(|e| format!("Windows could not read this page. ({:#010X})", e.code().0))
}

/// Windows takes some specks for bullets. No figure has one, so one that touches a
/// figure is dropped.
fn drop_specks(words: &mut [Word]) {
    for w in words {
        let bare = w.text.trim_matches(['▪', '•', '■', '●', '□']);
        if bare.len() < w.text.len() && bare.starts_with(|c: char| c.is_ascii_digit()) {
            w.text = bare.to_owned();
        }
    }
}

/// Windows often reads `1,250.75` as `1` and `,250.75`, or `3/14/2024` as `3/1`
/// and `4/2024`. Such pieces nearly touch, and real spaces are wider than that.
fn join_figures(words: &mut Vec<Word>, shape: f32) {
    /// The widest gap inside a figure, against the height of its digits. Measured on
    /// made-up pages, split figures reach 0.38 and real spaces beside a comma or
    /// point start at 0.42.
    const TOUCHING: f32 = 0.40;
    let is_mark = |c: char| matches!(c, ',' | '.' | '/');
    let is_date = |t: &str| {
        let parts: Vec<&str> = t.split('/').collect();
        parts.len() == 3 && parts.iter().zip([2, 2, 4]).all(|(p, most)| (1..=most).contains(&p.len()))
    };
    let mut i = 1;
    while i < words.len() {
        let (a, b) = (&words[i - 1], &words[i]);
        let figures = [a, b].iter().all(|w| w.text.chars().all(|c| c.is_ascii_digit() || is_mark(c)));
        let joined = format!("{}{}", a.text, b.text);
        let marked = a.text.ends_with(is_mark) != b.text.starts_with(is_mark);
        let tall = (a.area.bottom - a.area.top).max(b.area.bottom - b.area.top);
        // Both sizes are fractions of the page, which is taller than it is wide.
        let near = (b.area.left - a.area.right) * shape < tall * TOUCHING;
        if a.line == b.line && figures && near && !is_date(&a.text) && (marked || is_date(&joined)) {
            words[i - 1].text = joined;
            words[i - 1].area = words[i - 1].area.joined(&words[i].area);
            words.remove(i);
        } else {
            i += 1;
        }
    }
}

/// How much of this looks like real words and figures. Sideways text comes back
/// as scraps, and upside down text as odd marks.
fn sense(words: &[Word]) -> usize {
    let sound =
        |w: &&Word| w.text.chars().count() > 2 && w.text.chars().all(|c| c.is_alphanumeric() || ",./-:$".contains(c));
    words.iter().filter(sound).map(|w| w.text.chars().count()).sum()
}

/// A page with this much sense is surely not on its side.
const PLENTY: usize = 40;

/// The quarter turns that make the page read best, or 0 if nothing reads well.
pub fn upright(picture: &Picture, language: &str) -> std::result::Result<u8, String> {
    let longest = picture.width.max(picture.height).max(1);
    let small = if longest > 1800 {
        picture.sized(picture.width * 1800 / longest, picture.height * 1800 / longest)
    } else {
        picture.clone()
    };
    let (mut most, mut best) = (0, 0);
    for turns in [0, 2, 1, 3] {
        let found = sense(&read(&small.turned(turns), language)?);
        // A close call keeps the page as it is.
        if found > most + most / 5 {
            (most, best) = (found, turns);
        }
        if turns == 2 && most >= PLENTY {
            break;
        }
    }
    Ok(best)
}

/// Turns, levels and if need be clears up a page by itself, then reads it.
pub fn tidy_and_read(page: &Picture, language: &str) -> std::result::Result<(Recipe, Vec<Word>), String> {
    let turns = upright(page, language)?;
    let turned = page.turned(turns);
    let recipe = Recipe { turns, tilt: turned.leveling(), ..Recipe::default() };
    let words = read(&Recipe { turns: 0, ..recipe }.apply(&turned), language)?;
    // Half of a faint page can look like plenty.
    if sense(&words) < PLENTY || page.is_faint() {
        let clear = Recipe { contrast: 100, ..Recipe::default() }.apply(page);
        let turns = upright(&clear, language)?;
        let clear = Recipe { turns, tilt: clear.turned(turns).leveling(), contrast: 100, crop: None };
        let again = read(&clear.apply(page), language)?;
        if sense(&again) > sense(&words) {
            return Ok((clear, again));
        }
    }
    Ok((recipe, words))
}

/// The words as text, one line for each row on the page. Windows gives a table
/// column by column, which is hard to compare with the page.
pub fn lines(words: &[Word]) -> String {
    let row = |r: Vec<&Word>| r.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    rows(words).into_iter().map(row).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(pieces: &[(&str, f32)]) -> String {
        let mut at = 0.0;
        let mut words = Vec::new();
        for (text, gap) in pieces {
            let left = at + gap * 0.01;
            at = left + text.len() as f32 * 0.005;
            let area = Area { left, top: 0.5, right: at, bottom: 0.51 };
            words.push(Word { text: (*text).to_owned(), area, line: 0 });
        }
        drop_specks(&mut words);
        join_figures(&mut words, 1.0);
        words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn split_figures_are_put_back_and_others_are_left_alone() {
        assert_eq!(joined(&[("1", 0.0), (",250.75", 0.25)]), "1,250.75");
        assert_eq!(joined(&[("1", 0.0), (",", 0.2), ("204", 0.2), ("98", 0.9)]), "1,204|98");
        assert_eq!(joined(&[("3/1", 0.0), ("4/2024", 0.25)]), "3/14/2024");
        assert_eq!(joined(&[("412", 0.0), ("98", 0.25)]), "412|98", "two counts are never made into one");
        assert_eq!(joined(&[("5,", 0.0), ("10", 0.42)]), "5,|10", "a real space");
        assert_eq!(joined(&[("7/11/2024", 0.0), (".75", 0.3)]), "7/11/2024|.75", "the date is complete");
        assert_eq!(joined(&[("\u{25AA}1", 0.0), (",204", 0.3)]), "1,204");
        assert_eq!(joined(&[("\u{2022}Lane", 0.0)]), "\u{2022}Lane", "only figures");
        assert_eq!(joined(&[("Lane", 0.0), (".5", 0.1)]), "Lane|.5");
    }
}
