//! Reports as Word files. A .docx is a zip of a few XML files.

use crate::columns::{fit, wish};
use crate::fonts::{Fonts, Ruler};
use crate::model::{Part, Report, Table, as_table, marked, some_rows};
use crate::picture::xml;
use crate::{Progress, Result, failed, report};
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::write::SimpleFileOptions;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006";
/// Points for a table's text.
const CELL: f32 = 8.5;

const STYLES: &str = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Segoe UI" w:hAnsi="Segoe UI" w:cs="Segoe UI" w:eastAsia="Segoe UI"/><w:sz w:val="20"/><w:szCs w:val="20"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="80"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="120"/></w:pPr><w:rPr><w:b/><w:sz w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="28"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="60"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="23"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Cell"><w:name w:val="Table text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="20" w:after="20"/></w:pPr><w:rPr><w:sz w:val="17"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Footer"><w:name w:val="footer"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="16"/><w:color w:val="464646"/></w:rPr></w:style>"#;

struct Doc<'a> {
    body: String,
    pictures: Vec<Vec<u8>>,
    ruler: &'a Ruler<'a>,
    /// Points between the edges.
    room: f32,
}

/// One run of text, with its line breaks.
fn run(text: &str, look: &str) -> String {
    let look = if look.is_empty() { String::new() } else { format!("<w:rPr>{look}</w:rPr>") };
    let lines: Vec<_> = text.lines().map(|l| format!("<w:t xml:space=\"preserve\">{}</w:t>", xml(l))).collect();
    format!("<w:r>{look}{}</w:r>", lines.join("<w:br/>"))
}

impl Doc<'_> {
    fn words(&mut self, style: &str, text: &str) {
        let _ = writeln!(self.body, "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>{}</w:p>", run(text, ""));
    }

    fn table(&mut self, t: &Table, tick: &mut dyn FnMut(usize) -> Result<()>) -> Result<()> {
        let (rows, cut) = some_rows(t);
        if !t.title.is_empty() {
            self.words("Heading2", &t.title);
        }
        if rows.is_empty() {
            self.words("Normal", "Nothing here.");
            return Ok(());
        }
        for (n, piece) in fit(self.ruler, t, rows, CELL, self.room).iter().enumerate() {
            if n > 0 {
                self.words("Normal", "More columns of the same table:");
            }
            // Word counts in twentieths of a point.
            let widths: Vec<u32> = piece.widths.iter().map(|w| (w * 20.0) as u32).collect();
            let b = &mut self.body;
            let _ = write!(
                b,
                "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblBorders><w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"BEBEBE\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"E2E2E2\"/></w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"80\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>",
                widths.iter().sum::<u32>()
            );
            widths.iter().for_each(|w| {
                let _ = write!(b, "<w:gridCol w:w=\"{w}\"/>");
            });
            *b += "</w:tblGrid><w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>";
            let cell = |b: &mut String, w: u32, shade: &str, number: bool, text: &str, look: &str| {
                let side = if number { "<w:jc w:val=\"right\"/>" } else { "" };
                let _ = write!(
                    b,
                    "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{shade}</w:tcPr><w:p><w:pPr><w:pStyle w:val=\"Cell\"/>{side}</w:pPr>{}</w:p></w:tc>",
                    run(text, look)
                );
            };
            const GRAY: &str = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"E2E2E2\"/>";
            for (c, w) in piece.cols.iter().zip(&widths) {
                cell(b, *w, GRAY, t.cols[*c].number, &t.cols[*c].title(), "<w:b/>");
            }
            *b += "</w:tr>\n";
            for (r, row) in rows.iter().enumerate() {
                if r.is_multiple_of(100) {
                    tick(if n == 0 { r } else { rows.len() })?;
                }
                *b += "<w:tr><w:trPr><w:cantSplit/></w:trPr>";
                for (c, w) in piece.cols.iter().zip(&widths) {
                    let look = if row[*c].is_short() { "<w:color w:val=\"B3261E\"/>" } else { "" };
                    cell(b, *w, "", t.cols[*c].number, &row[*c].text(), look);
                }
                *b += "</w:tr>\n";
            }
            // Word joins two tables that touch.
            *b += "</w:tbl><w:p/>\n";
        }
        if let Some(cut) = cut {
            self.words("Normal", &cut);
        }
        Ok(())
    }

    fn picture(&mut self, name: &str, size: [f32; 2], png: Vec<u8>) {
        self.pictures.push(png);
        let n = self.pictures.len();
        // Drawings are measured in 12,700ths of a point.
        let by = (self.room / size[0]).min(1.0).min(560.0 / size[1]).min(self.room * 0.75 / size[1]);
        let [w, h] = size.map(|s| (s * by * 12_700.0) as i64);
        let name = xml(name);
        let _ = writeln!(
            self.body,
            "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w}\" cy=\"{h}\"/><wp:docPr id=\"{n}\" name=\"Chart {n}\" descr=\"{name}\"/><a:graphic xmlns:a=\"{DRAWING}/main\"><a:graphicData uri=\"{DRAWING}/picture\"><pic:pic xmlns:pic=\"{DRAWING}/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"chart{n}.png\" descr=\"{name}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"chart{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
        );
    }
}

pub fn docx(r: &Report, fonts: &Fonts, progress: Progress<'_>) -> Result<Vec<u8>> {
    let ruler = fonts.ruler()?;
    let wide = r.tables().any(|t| wish(&ruler, t, some_rows(t).0, CELL) > 532.0);
    let (width, height) = if wide { (792, 612) } else { (612, 792) };
    let mut d = Doc { body: String::new(), pictures: Vec::new(), ruler: &ruler, room: width as f32 - 80.0 };
    d.words("Title", &r.title);
    for line in r.opening() {
        d.words("Normal", &line);
    }
    let all: usize = r.tables().map(|t| some_rows(t).0.len()).sum::<usize>() + r.parts.len() + 1;
    let mut done = 0;
    for part in &r.parts {
        let mut tick = |rows: usize| report(progress, done + rows, all);
        tick(0)?;
        match part {
            Part::Heading(h) => d.words("Heading1", h),
            Part::Text(t) => d.words("Normal", t),
            Part::Figures(title, all) => d.table(&as_table(title, all), &mut tick)?,
            Part::Table(t) => {
                d.table(t, &mut tick)?;
                done += some_rows(t).0.len();
            }
            Part::Chart(c) => {
                d.words("Heading2", &marked(&c.title, &c.mark));
                let p = c.picture(&ruler, false);
                d.picture(&c.title, [p.width, p.height], p.png(&c.title, fonts, 2.0)?);
            }
        }
        done += 1;
    }
    pack(r, &d, width * 20, height * 20)
}

fn pack(r: &Report, d: &Doc<'_>, width: u32, height: u32) -> Result<Vec<u8>> {
    let turn = if width > height { " w:orient=\"landscape\"" } else { "" };
    let document = format!(
        "{HEAD}<w:document xmlns:w=\"{MAIN}\" xmlns:r=\"{OFFICE}/relationships\" xmlns:wp=\"{DRAWING}/wordprocessingDrawing\"><w:body>\n{}<w:sectPr><w:footerReference w:type=\"default\" r:id=\"footer\"/><w:pgSz w:w=\"{width}\" w:h=\"{height}\"{turn}/><w:pgMar w:top=\"800\" w:right=\"800\" w:bottom=\"900\" w:left=\"800\" w:header=\"400\" w:footer=\"440\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        d.body
    );
    let field = |name: &str| {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {name} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    };
    let footer = format!(
        "{HEAD}<w:ftr xmlns:w=\"{MAIN}\"><w:p><w:pPr><w:pStyle w:val=\"Footer\"/></w:pPr>{}{}{}{}</w:p></w:ftr>",
        run(&format!("{}   Page ", r.title), ""),
        field("PAGE"),
        run(" of ", ""),
        field("NUMPAGES")
    );
    let mut links = format!(
        "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"styles\" Type=\"{OFFICE}/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"footer\" Type=\"{OFFICE}/relationships/footer\" Target=\"footer1.xml\"/>"
    );
    for n in 1..=d.pictures.len() {
        let _ = write!(
            links,
            "<Relationship Id=\"chart{n}\" Type=\"{OFFICE}/relationships/image\" Target=\"media/chart{n}.png\"/>"
        );
    }
    links += "</Relationships>";
    const WORD: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let types = format!(
        "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/word/document.xml\" ContentType=\"{WORD}.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"{WORD}.styles+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"{WORD}.footer+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>"
    );
    let top = format!(
        "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"doc\" Type=\"{OFFICE}/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"core\" Type=\"{PACKAGE}/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>"
    );
    let core = format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>Overs and Shorts Data Dashboard</dc:creator></cp:coreProperties>",
        xml(&r.title)
    );
    let styles = format!("{HEAD}<w:styles xmlns:w=\"{MAIN}\">{STYLES}</w:styles>");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let files = [
        ("[Content_Types].xml", types),
        ("_rels/.rels", top),
        ("docProps/core.xml", core),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", links),
        ("word/styles.xml", styles),
        ("word/footer1.xml", footer),
    ];
    let mut put = |name: &str, bytes: &[u8]| -> Result<()> {
        out.start_file(name, SimpleFileOptions::default()).map_err(failed)?;
        out.write_all(bytes).map_err(failed)
    };
    for (name, text) in &files {
        put(name, text.as_bytes())?;
    }
    for (i, png) in d.pictures.iter().enumerate() {
        put(&format!("word/media/chart{}.png", i + 1), png)?;
    }
    Ok(out.finish().map_err(failed)?.into_inner())
}
