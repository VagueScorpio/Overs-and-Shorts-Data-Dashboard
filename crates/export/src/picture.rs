//! A drawing as simple shapes. It becomes SVG, PNG or part of a PDF page, so
//! all three look the same.

use crate::fonts::Fonts;
use crate::{Result, failed};
use std::fmt::Write;

pub(crate) type Color = [u8; 3];

pub(crate) const fn gray(n: u8) -> Color {
    [n, n, n]
}

pub(crate) const TEXT: Color = gray(0);
/// Text for shorts, the same red as on screen.
pub(crate) const RED: Color = [179, 38, 30];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

pub(crate) enum Shape {
    /// Left, top, width and height.
    Box {
        at: [f32; 4],
        round: f32,
        fill: Color,
    },
    Outline {
        at: [f32; 4],
        round: f32,
        line: Color,
    },
    Line {
        points: Vec<[f32; 2]>,
        width: f32,
        color: Color,
    },
    Dot {
        at: [f32; 2],
        radius: f32,
        color: Color,
        filled: bool,
    },
    /// `at` is on the line the letters stand on.
    Text {
        at: [f32; 2],
        size: f32,
        bold: bool,
        anchor: Anchor,
        color: Color,
        text: String,
    },
}

pub(crate) struct Picture {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<Shape>,
}

/// Text in XML. Letters that XML does not allow are left out.
pub(crate) fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
    out
}

fn hex([r, g, b]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Picture {
    pub fn svg(&self, title: &str) -> String {
        let (w, h) = (self.width, self.height);
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" \
             font-family=\"'Segoe UI', Arial, sans-serif\" role=\"img\">\n<title>{}</title>\n\
             <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\n",
            xml(title)
        );
        for shape in &self.shapes {
            // Writing to a string cannot fail.
            let _ = match shape {
                Shape::Box { at: [x, y, w, h], round, fill } => writeln!(
                    s,
                    "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" rx=\"{round}\" fill=\"{}\"/>",
                    hex(*fill)
                ),
                Shape::Outline { at: [x, y, w, h], round, line } => writeln!(
                    s,
                    "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" rx=\"{round}\" fill=\"none\" stroke=\"{}\"/>",
                    hex(*line)
                ),
                Shape::Line { points, width, color } => {
                    let all: Vec<_> = points.iter().map(|[x, y]| format!("{x:.2},{y:.2}")).collect();
                    writeln!(
                        s,
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{width}\"/>",
                        all.join(" "),
                        hex(*color)
                    )
                }
                Shape::Dot { at: [x, y], radius, color, filled } => {
                    let paint = if *filled { "fill" } else { "fill=\"none\" stroke" };
                    writeln!(s, "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"{radius}\" {paint}=\"{}\"/>", hex(*color))
                }
                Shape::Text { at: [x, y], size, bold, anchor, color, text } => {
                    let anchor = match anchor {
                        Anchor::Start => "start",
                        Anchor::Middle => "middle",
                        Anchor::End => "end",
                    };
                    let weight = if *bold { " font-weight=\"bold\"" } else { "" };
                    writeln!(
                        s,
                        "<text x=\"{x:.2}\" y=\"{y:.2}\" font-size=\"{size}\" text-anchor=\"{anchor}\"{weight} fill=\"{}\">{}</text>",
                        hex(*color),
                        xml(text)
                    )
                }
            };
        }
        s + "</svg>\n"
    }

    /// `scale` is dots for each unit, so 2 is sharp on a scaled screen.
    pub fn png(&self, title: &str, fonts: &Fonts, scale: f32) -> Result<Vec<u8>> {
        use resvg::{tiny_skia, usvg};
        let mut db = usvg::fontdb::Database::new();
        for file in fonts.files() {
            db.load_font_data(file.to_vec());
        }
        // Where Segoe UI is missing, use whatever font the app has.
        let name = db.faces().next().and_then(|f| f.families.first()).map(|f| f.0.clone());
        if let Some(name) = name {
            db.set_sans_serif_family(name);
        }
        let font = usvg::FontdbResolver::new(move || db);
        let resolvers = usvg::Resolvers { font: &font, ..Default::default() };
        let tree = usvg::Tree::from_str(&self.svg(title), &usvg::Options::default(), &resolvers).map_err(failed)?;
        let (w, h) = ((self.width * scale).ceil() as u32, (self.height * scale).ceil() as u32);
        let mut dots = tiny_skia::Pixmap::new(w, h).ok_or_else(|| failed("the picture is too large"))?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut dots.as_mut());
        dots.encode_png().map_err(failed)
    }
}
