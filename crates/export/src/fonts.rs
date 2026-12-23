//! Measures and splits text for pictures and PDF.

use crate::{Result, failed};
use std::sync::Arc;
use ttf_parser::Face;

/// Font files. The app reads them from Windows.
#[derive(Clone)]
pub struct Fonts {
    /// Regular, bold, and any to fall back to for other letters.
    files: Vec<Arc<Vec<u8>>>,
}

pub(crate) const REGULAR: usize = 0;
pub(crate) const BOLD: usize = 1;

impl Fonts {
    pub fn new(regular: Vec<u8>, bold: Vec<u8>, others: Vec<Vec<u8>>) -> Fonts {
        Fonts { files: [regular, bold].into_iter().chain(others).map(Arc::new).collect() }
    }

    pub(crate) fn files(&self) -> &[Arc<Vec<u8>>] {
        &self.files
    }

    pub(crate) fn ruler(&self) -> Result<Ruler<'_>> {
        let faces = self.files.iter().map(|f| Face::parse(f, 0).map_err(failed)).collect::<Result<_>>()?;
        Ok(Ruler { faces })
    }
}

pub(crate) struct Ruler<'a> {
    faces: Vec<Face<'a>>,
}

impl Ruler<'_> {
    /// Which font has this letter. The first one if none has.
    fn font(&self, c: char, bold: bool) -> usize {
        let first = if bold { BOLD } else { REGULAR };
        let others = 2..self.faces.len();
        std::iter::once(first).chain(others).find(|i| self.faces[*i].glyph_index(c).is_some()).unwrap_or(first)
    }

    fn letter(&self, c: char, bold: bool) -> f32 {
        let face = &self.faces[self.font(c, bold)];
        let id = face.glyph_index(c).unwrap_or_default();
        f32::from(face.glyph_hor_advance(id).unwrap_or(0)) / f32::from(face.units_per_em())
    }

    pub fn width(&self, text: &str, size: f32, bold: bool) -> f32 {
        text.chars().map(|c| self.letter(c, bold)).sum::<f32>() * size
    }

    /// Pieces that each need one font.
    pub fn runs<'t>(&self, text: &'t str, bold: bool) -> Vec<(usize, &'t str)> {
        let mut out: Vec<(usize, usize, usize)> = Vec::new();
        for (i, c) in text.char_indices() {
            let (font, end) = (self.font(c, bold), i + c.len_utf8());
            match out.last_mut() {
                Some(last) if last.0 == font => last.2 = end,
                _ => out.push((font, i, end)),
            }
        }
        out.into_iter().map(|(font, from, to)| (font, &text[from..to])).collect()
    }

    /// Lines no wider than `width`. A word that is too long is split.
    pub fn wrap(&self, text: &str, size: f32, bold: bool, width: f32) -> Vec<String> {
        let mut out = Vec::new();
        for paragraph in text.lines() {
            let (mut line, mut used) = (String::new(), 0.0);
            for word in paragraph.split_inclusive(' ') {
                let wide = self.width(word.trim_end(), size, bold);
                if used + wide > width && !line.is_empty() {
                    out.push(std::mem::take(&mut line).trim_end().to_owned());
                    used = 0.0;
                }
                if wide <= width {
                    line += word;
                    used += self.width(word, size, bold);
                    continue;
                }
                for c in word.chars() {
                    let one = self.letter(c, bold) * size;
                    if used + one > width && !line.is_empty() {
                        out.push(std::mem::take(&mut line));
                        used = 0.0;
                    }
                    line.push(c);
                    used += one;
                }
            }
            out.push(line.trim_end().to_owned());
        }
        if out.is_empty() {
            out.push(String::new());
        }
        out
    }
}
