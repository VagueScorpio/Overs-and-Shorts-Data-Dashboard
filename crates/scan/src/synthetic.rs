//! Made-up pages for tests and for trying the reader. Windows draws the text,
//! then it is spoiled the way a scanner would.

use crate::picture::Picture;
use std::io::Write;

fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        places.push(out.len());
        let _ = writeln!(out, "{} 0 obj", i + 1);
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let start = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for p in places {
        let _ = writeln!(out, "{p:010} 00000 n ");
    }
    let _ = write!(out, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1);
    out
}

fn with_stream(head: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {head} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// What goes on one page of a made-up PDF.
pub enum Page<'a> {
    /// Real text: points from the left and top, the size, and the words.
    Text(&'a [(f32, f32, f32, &'a str)]),
    /// Only a picture, like a scan.
    Scan(&'a Picture),
}

/// A PDF with these pages.
pub fn make_pdf(pages: &[Page<'_>]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 4 + i * 3)).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    for (i, page) in pages.iter().enumerate() {
        let (content, image) = (5 + i * 3, 6 + i * 3);
        // A scan keeps its shape. Text pages are letter size.
        let tall = match page {
            Page::Scan(p) => 612 * p.height / p.width,
            Page::Text(_) => 792,
        };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 {tall}] /Contents {content} 0 R \
                 /Resources << /Font << /F1 3 0 R >> /XObject << /I1 {image} 0 R >> >> >>"
            )
            .into_bytes(),
        );
        let (drawing, picture) = match page {
            Page::Text(words) => {
                let mut text = String::new();
                for (x, y, size, words) in *words {
                    let safe = words.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
                    text += &format!("BT /F1 {size} Tf {x} {} Td ({safe}) Tj ET\n", 792.0 - y);
                }
                (text, Picture::white(1, 1))
            }
            Page::Scan(p) => (format!("q 612 0 0 {tall} 0 0 cm /I1 Do Q"), (*p).clone()),
        };
        objects.push(with_stream("", drawing.as_bytes()));
        let gray: Vec<u8> = (0..picture.height)
            .flat_map(|y| (0..picture.width).map(move |x| (x, y)))
            .map(|(x, y)| picture.light(x, y))
            .collect();
        let head = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8",
            picture.width, picture.height
        );
        objects.push(with_stream(&head, &gray));
    }
    pdf(&objects)
}

/// A gray TIFF with one or more pages.
pub fn make_tiff(pages: &[&Picture]) -> Vec<u8> {
    let mut out = b"II*\0\0\0\0\0".to_vec();
    let mut link = 4;
    for p in pages {
        let data = out.len() as u32;
        (0..p.height).for_each(|y| (0..p.width).for_each(|x| out.push(p.light(x, y))));
        if out.len() % 2 == 1 {
            out.push(0);
        }
        let table = out.len() as u32;
        out[link..link + 4].copy_from_slice(&table.to_le_bytes());
        let (w, h) = (p.width as u32, p.height as u32);
        // Width, height, bits, no compression, black is 0, start, gray, rows, length.
        let tags = [(256, w), (257, h), (258, 8), (259, 1), (262, 1), (273, data), (277, 1), (278, h), (279, w * h)];
        out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        for (tag, value) in tags {
            out.extend_from_slice(&(tag as u16).to_le_bytes());
            out.extend_from_slice(&4u16.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        link = out.len();
        out.extend_from_slice(&[0; 4]);
    }
    out
}

/// A color BMP.
pub fn make_bmp(p: &Picture) -> Vec<u8> {
    let row = (p.width * 3).div_ceil(4) * 4;
    let mut out = b"BM".to_vec();
    for n in [54 + (row * p.height) as u32, 0, 54, 40, p.width as u32, p.height as u32] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, 24, 0]);
    out.extend_from_slice(&[0; 24]);
    for y in (0..p.height).rev() {
        let line = &p.dots[y * p.width * 4..(y + 1) * p.width * 4];
        let start = out.len();
        line.as_chunks::<4>().0.iter().for_each(|d| out.extend_from_slice(&[d[2], d[1], d[0]]));
        out.resize(start + row, 0);
    }
    out
}

/// Fades the ink, grays the paper and adds specks, always the same way.
pub fn spoil(p: &Picture, fade: f32, specks: u8) -> Picture {
    let mut out = p.clone();
    let mut seed = 0x2545_F491_u32;
    for d in out.dots.as_chunks_mut::<4>().0 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let speck = (seed % (u32::from(specks) * 2 + 1)) as f32 - f32::from(specks);
        for v in &mut d[..3] {
            *v = (225.0 - (255.0 - f32::from(*v)) * (1.0 - fade) + speck).clamp(0.0, 255.0) as u8;
        }
    }
    out
}
