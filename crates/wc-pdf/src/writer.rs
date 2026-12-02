//! A minimal PDF writer: pages with content streams, link annotations and outlines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use wc_core::font::Embedded;

pub const PT_PER_MM: f64 = 72.0 / 25.4;

/// A clickable rectangle (in page millimetres, y down) that jumps to another page.
#[derive(Debug, Clone)]
pub struct Link {
    pub min: (f64, f64),
    pub max: (f64, f64),
    pub target_page_id: String,
}

/// One page's drawing, already as PDF operators in points (y up), plus the same drawing as
/// primitives in page millimetres (y down) for the SVG and DXF exports.
#[derive(Debug, Clone, Default)]
pub struct Drawn {
    pub ops: String,
    pub links: Vec<Link>,
    pub prims: Vec<Prim>,
    /// Optional content layers the page draws on.
    pub layers: BTreeSet<Layer>,
    /// A picture drawn under everything else, on the `Scans` layer.
    pub underlay: Option<PageImage>,
    /// Pictures drawn over the page (the project logo). One image used on several pages is
    /// stored in the file once.
    pub pictures: Vec<Placed>,
}

/// A shared picture placed in a rectangle of a page, in millimetres (y down).
#[derive(Debug, Clone)]
pub struct Placed {
    pub image: std::sync::Arc<PageImage>,
    pub min: (f64, f64),
    pub max: (f64, f64),
    /// Already drawn in the page's operators, in the graphics' order (a picture graphic, see
    /// [`Pen::picture`]): its file, and how many of the page's [`Prim`]s were drawn before it,
    /// so a vector export puts it in the same place. Only its resource is added. Otherwise
    /// (`None`) it is drawn over the page.
    pub inline: Option<(String, usize)>,
}

/// A picture ready to embed: JPEG data as stored, or Flate-compressed samples.
#[derive(Debug, Clone, PartialEq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    /// `DeviceGray`, `DeviceRGB` or `DeviceCMYK`.
    pub colour_space: &'static str,
    /// `DCTDecode` or `FlateDecode`.
    pub filter: &'static str,
    /// Extra dictionary entries, such as an inverted `/Decode` for Adobe CMYK JPEGs.
    pub extra: &'static str,
    pub data: Vec<u8>,
    /// Transparency: one Flate-compressed 8-bit alpha sample per pixel, written as the image's
    /// soft mask. `None` for an opaque picture.
    pub alpha: Option<Vec<u8>>,
    /// Where it goes on the page, in millimetres (y down).
    pub min: (f64, f64),
    pub max: (f64, f64),
}

/// Optional content a reader can hide: PDF layers (optional content groups) and DXF layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Free drawings and texts on the sheet: notes, construction lines, imported graphics.
    Drawings,
    /// Wire numbers, potential names and cable cores next to wires.
    WireLabels,
    /// Cross-references between coils and contacts and to other pages.
    CrossReferences,
    /// Scanned sheets under the drawing.
    Scans,
}

impl Layer {
    pub const ALL: [Layer; 4] = [Layer::Drawings, Layer::WireLabels, Layer::CrossReferences, Layer::Scans];

    /// The name a reader shows.
    pub fn title(self) -> &'static str {
        match self {
            Layer::Drawings => "Drawings and notes",
            Layer::WireLabels => "Wire numbers",
            Layer::CrossReferences => "Cross-references",
            Layer::Scans => "Scanned sheets",
        }
    }

    /// The layer name in DXF files.
    pub fn dxf_name(self) -> &'static str {
        match self {
            Layer::Drawings => "DRAWINGS",
            Layer::WireLabels => "WIRE-NUMBERS",
            Layer::CrossReferences => "CROSS-REFERENCES",
            Layer::Scans => "SCANS",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Layer::Drawings => "OC1",
            Layer::WireLabels => "OC2",
            Layer::CrossReferences => "OC3",
            Layer::Scans => "OC4",
        }
    }
}

/// One drawn primitive in page millimetres (y down), with the pen state it was drawn with.
#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    Path {
        points: Vec<(f64, f64)>,
        closed: bool,
        filled: bool,
        ink: Stroke,
        layer: Option<Layer>,
    },
    /// Arc from `start` to `end` degrees, clockwise on the page from +x; a full turn is a circle.
    Arc {
        center: (f64, f64),
        radius: f64,
        start: f64,
        end: f64,
        filled: bool,
        ink: Stroke,
        layer: Option<Layer>,
    },
    /// Text: `at` is the start of the baseline, already shifted for alignment; `anchor` is the
    /// point it was placed at and `align` how it lines up there (0 left, 1 centre, 2 right),
    /// so a format with its own fonts (DXF) can keep it centred or right-aligned.
    Text {
        at: (f64, f64),
        anchor: (f64, f64),
        align: u8,
        height: f64,
        angle: f64,
        text: String,
        ink: Stroke,
        layer: Option<Layer>,
    },
}

/// The sheet of paper a print goes on (File > Page setup, #2075): every page is drawn on a
/// sheet of `size_mm` (width, height), scaled by `scale` (1.0 is full size) or, with `None`,
/// as large as fits, and centred on it. An export without one keeps each page's own size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paper {
    pub size_mm: (f64, f64),
    pub scale: Option<f64>,
}

impl Paper {
    /// The scale and the offset (in the units of the sizes) that put a page of `page` (width,
    /// height) on a sheet of `sheet`: fitted or at the chosen scale, centred. A scale or size
    /// that is not a positive number leaves the page at full size, in the corner.
    pub fn place(&self, page: (f64, f64), sheet: (f64, f64)) -> (f64, f64, f64) {
        let fit = (sheet.0 / page.0).min(sheet.1 / page.1);
        let s = self.scale.unwrap_or(fit);
        if !(s.is_finite() && s > 0.0) {
            return (1.0, 0.0, 0.0);
        }
        let (tx, ty) = ((sheet.0 - page.0 * s) / 2.0, (sheet.1 - page.1 * s) / 2.0);
        if tx.is_finite() && ty.is_finite() {
            (s, tx, ty)
        } else {
            (1.0, 0.0, 0.0)
        }
    }
}

/// Pen colour (0..1 RGB) and line width in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub rgb: (f64, f64, f64),
    pub width: f64,
}

struct PageData {
    size_mm: (f64, f64),
    /// The sheet's own page number (`R1`, `3`, `P1`...), shown in the reader's page box.
    label: String,
    title: String,
    drawn: Drawn,
}

pub struct Doc {
    title: String,
    /// Extra document info entries (`Author`, `Subject`) by key, written after the title.
    info: Vec<(&'static str, String)>,
    pages: Vec<PageData>,
    /// The sheet every page is printed on, if not its own size.
    paper: Option<Paper>,
}

/// Encode text for the WinAnsi Helvetica font as a hex string. Latin-1 characters map directly
/// (covers æ ø å ä ö ü é ...), the euro, curly quotes, ellipsis, dashes and the rest of WinAnsi
/// to their codes; an arrow becomes '>', a tab a space, a Unicode format character (a direction
/// mark, zero-width space, soft hyphen...) nothing, and anything else '?'.
pub fn pdf_text(s: &str) -> String {
    let mut out = String::from("<");
    for c in wc_core::font::drawn_text(s).chars() {
        let _ = write!(out, "{:02X}", winansi_byte(c));
    }
    out.push('>');
    out
}

/// The WinAnsi code Helvetica prints `c` with: an arrow becomes '>' and a character WinAnsi has
/// no code for '?'.
fn winansi_byte(c: char) -> u8 {
    match c {
        '\u{2192}' => b'>',
        _ => wc_core::font::winansi_code(c).unwrap_or(b'?'),
    }
}

/// Encode a PDF text string (bookmark titles, the document title, layer names) as a hex
/// string. Readers decode these as PDFDocEncoding or UTF-16, not as the page font's WinAnsi, so
/// `pdf_text` would turn an en dash into "Œ" there. Printable ASCII is the same in every one of
/// them and is written as is; anything else is written as UTF-16BE with a byte order mark, which
/// holds any character (#726).
pub fn pdf_text_string(s: &str) -> String {
    if s.chars().all(|c| matches!(c, ' '..='~')) {
        return pdf_text(s);
    }
    let mut out = String::from("<FEFF");
    for unit in s.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}

impl Doc {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            info: Vec::new(),
            pages: Vec::new(),
            paper: None,
        }
    }

    /// Print every page on `paper` (see [`Paper`]) instead of its own size.
    pub fn set_paper(&mut self, paper: Option<Paper>) {
        self.paper = paper;
    }

    /// Add a document info entry such as `Author` or `Subject`, shown in the reader's document
    /// properties; a blank value adds nothing.
    pub fn set_info(&mut self, key: &'static str, value: &str) {
        let value = value.trim();
        if !value.is_empty() {
            self.info.push((key, value.to_owned()));
        }
    }

    /// Add a sheet; `label` is its own page number, which the reader shows instead of 1, 2, 3.
    pub fn add_page(&mut self, size_mm: (f64, f64), label: &str, title: &str, drawn: Drawn) {
        self.pages.push(PageData {
            size_mm,
            label: label.to_owned(),
            title: title.to_owned(),
            drawn,
        });
    }

    /// `index` maps page ids to their position in this document, for links.
    pub fn finish(self, index: &BTreeMap<String, usize>) -> Vec<u8> {
        let n = self.pages.len();
        // Object numbers: 1 catalog, 2 pages, 3 font, 4 outlines, 5 info,
        // then per page i: page = 6+3i, content = 7+3i, outline item = 8+3i.
        let page_obj = |i: usize| 6 + 3 * i;
        // Optional content groups (layers) follow the pages, one object each.
        let used: Vec<Layer> = Layer::ALL
            .into_iter()
            .filter(|l| {
                self.pages
                    .iter()
                    .any(|p| p.drawn.layers.contains(l) || (*l == Layer::Scans && p.drawn.underlay.is_some()))
            })
            .collect();
        let ocg_obj = |k: usize| 6 + 3 * n + k;
        let ocg_refs: Vec<String> = (0..used.len()).map(|k| format!("{} 0 R", ocg_obj(k))).collect();
        // Underlay pictures follow the layers, one object per page that has one.
        let mut image_obj: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, p) in self.pages.iter().enumerate() {
            if p.drawn.underlay.is_some() {
                image_obj.insert(i, 6 + 3 * n + used.len() + image_obj.len());
            }
        }
        // Placed pictures follow, one object per distinct image however many pages show it.
        // Pictures are matched by content, so a picture file decoded again for each page that
        // shows it is still stored once.
        let mut shared: Vec<(&PageImage, usize)> = Vec::new();
        let mut objs: Vec<(usize, Vec<u8>)> = Vec::new();
        for p in &self.pages {
            for placed in &p.drawn.pictures {
                let key = &*placed.image;
                if !shared.iter().any(|(k, _)| std::ptr::eq(*k, key) || *k == key) {
                    let obj = 6 + 3 * n + used.len() + image_obj.len() + shared.len();
                    shared.push((key, obj));
                }
            }
        }
        // The embedded fonts for text Helvetica cannot print follow, when any page has some:
        // Inter as /F2, the CJK fonts as /F3 and up.
        let mut next_free = 6 + 3 * n + used.len() + image_obj.len() + shared.len();
        let mut fonts = "/F1 3 0 R".to_owned();
        // Characters beyond U+FFFF print from a font of their own per plane (/F2-2, /F3-2...).
        let cjk = (0..wc_core::font::cjk_font_count()).filter_map(|i| u8::try_from(i).ok().map(Embedded::Cjk));
        for embedded in std::iter::once(Embedded::Inter).chain(cjk) {
            for plane in 0..=wc_core::font::MAX_PLANE {
                let font_obj = next_free;
                if let Some(font) = unicode_font_objects(&self.pages, embedded, plane, font_obj) {
                    next_free += font.len();
                    let _ = write!(fonts, " /{} {font_obj} 0 R", plane_font_resource(embedded, plane));
                    objs.extend(font);
                }
            }
        }
        // Soft masks of transparent pictures come last, numbered as they are needed.
        for p in &self.pages {
            for placed in &p.drawn.pictures {
                let key = &*placed.image;
                if let Some((_, obj)) = shared.iter().find(|(k, _)| std::ptr::eq(*k, key) || *k == key)
                    && !objs.iter().any(|(o, _)| o == obj)
                {
                    objs.extend(image_objects(&placed.image, *obj, &mut next_free));
                }
            }
        }
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", page_obj(i))).collect();
        let oc = if used.is_empty() {
            String::new()
        } else {
            let refs = ocg_refs.join(" ");
            format!(" /OCProperties << /OCGs [{refs}] /D << /Order [{refs}] /ON [{refs}] >> >>")
        };
        // Page labels: the reader's page box shows each sheet's own number (#727). A sheet
        // without a number counts on in decimal from its position.
        let labels = if n == 0 {
            String::new()
        } else {
            let nums: Vec<String> = self
                .pages
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if p.label.is_empty() {
                        format!("{i} << /S /D /St {} >>", i + 1)
                    } else {
                        format!("{i} << /P {} >>", page_label(&p.label))
                    }
                })
                .collect();
            format!(" /PageLabels << /Nums [{}] >>", nums.join(" "))
        };
        // DisplayDocTitle: readers show the project name (the Info /Title), not the file name.
        // A project without a name has no title, so the reader shows the file name rather than
        // an empty title bar (#1628).
        let title = self.title.trim();
        let viewer = if title.is_empty() {
            ""
        } else {
            " /ViewerPreferences << /DisplayDocTitle true >>"
        };
        objs.push((
            1,
            format!("<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R /PageMode /UseOutlines{viewer}{oc}{labels} >>")
                .into_bytes(),
        ));
        for (k, l) in used.iter().enumerate() {
            objs.push((
                ocg_obj(k),
                format!("<< /Type /OCG /Name {} >>", pdf_text_string(l.title())).into_bytes(),
            ));
        }
        let properties = if used.is_empty() {
            String::new()
        } else {
            let entries: Vec<String> = used
                .iter()
                .enumerate()
                .map(|(k, l)| format!("/{} {} 0 R", l.tag(), ocg_obj(k)))
                .collect();
            format!(" /Properties << {} >>", entries.join(" "))
        };
        objs.push((
            2,
            format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes(),
        ));
        objs.push((
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
        ));
        if n > 0 {
            objs.push((
                4,
                format!(
                    "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {n} >>",
                    8,
                    8 + 3 * (n - 1)
                )
                .into_bytes(),
            ));
        } else {
            objs.push((4, b"<< /Type /Outlines /Count 0 >>".to_vec()));
        }
        objs.push((
            5,
            format!(
                "<< {}/Producer (WiringCraft){} >>",
                if title.is_empty() {
                    String::new()
                } else {
                    format!("/Title {} ", pdf_text_string(title))
                },
                self.info
                    .iter()
                    .map(|(k, v)| format!(" /{k} {}", pdf_text_string(v)))
                    .collect::<String>()
            )
            .into_bytes(),
        ));
        for (i, p) in self.pages.iter().enumerate() {
            let (w, h) = (p.size_mm.0 * PT_PER_MM, p.size_mm.1 * PT_PER_MM);
            // On a chosen sheet the page is scaled and moved onto it: its drawing in one
            // transform, its links by hand.
            let (sheet_w, sheet_h, s, tx, ty) = match self.paper {
                Some(paper) => {
                    let sheet = (paper.size_mm.0 * PT_PER_MM, paper.size_mm.1 * PT_PER_MM);
                    let (s, tx, ty) = paper.place((w, h), sheet);
                    (sheet.0, sheet.1, s, tx, ty)
                }
                None => (w, h, 1.0, 0.0, 0.0),
            };
            let annots: Vec<String> = p
                .drawn
                .links
                .iter()
                .filter_map(|l| {
                    let target = index.get(&l.target_page_id)?;
                    let x0 = tx + s * l.min.0 * PT_PER_MM;
                    let x1 = tx + s * l.max.0 * PT_PER_MM;
                    let y0 = ty + s * (h - l.max.1 * PT_PER_MM);
                    let y1 = ty + s * (h - l.min.1 * PT_PER_MM);
                    // A link placed at a position that is not a number (a hand-edited
                    // project) is left out, like the text it covers, instead of a `NaN` rect.
                    // The check is on the points, as a huge finite mm value such as `1e308`
                    // turns into `inf` once converted.
                    if !all_finite(&[(x0, y0), (x1, y1)]) {
                        return None;
                    }
                    Some(format!(
                        "<< /Type /Annot /Subtype /Link /Rect [{x0:.2} {y0:.2} {x1:.2} {y1:.2}] /Border [0 0 0] /Dest [{} 0 R /Fit] >>",
                        page_obj(*target)
                    ))
                })
                .collect();
            let mut ops = String::new();
            let placed_on_paper = self.paper.is_some();
            if placed_on_paper {
                let _ = writeln!(ops, "q {s:.6} 0 0 {s:.6} {tx:.3} {ty:.3} cm");
            }
            let mut xobjects = String::new();
            if let (Some(img), Some(obj)) = (&p.drawn.underlay, image_obj.get(&i)) {
                let (x0, x1) = (img.min.0 * PT_PER_MM, img.max.0 * PT_PER_MM);
                let (y0, y1) = (h - img.max.1 * PT_PER_MM, h - img.min.1 * PT_PER_MM);
                let _ = writeln!(
                    ops,
                    "/OC /{} BDC q {:.3} 0 0 {:.3} {x0:.3} {y0:.3} cm /Im0 Do Q EMC",
                    Layer::Scans.tag(),
                    x1 - x0,
                    y1 - y0
                );
                xobjects = format!("/Im0 {obj} 0 R");
                objs.extend(image_objects(img, *obj, &mut next_free));
            }
            ops.push_str(&p.drawn.ops);
            for (k, placed) in p.drawn.pictures.iter().enumerate() {
                let key = &*placed.image;
                let Some((_, obj)) = shared.iter().find(|(s, _)| std::ptr::eq(*s, key) || *s == key) else {
                    continue;
                };
                let _ = write!(xobjects, " /Pic{k} {obj} 0 R");
                if placed.inline.is_some() {
                    continue;
                }
                let (x0, x1) = (placed.min.0 * PT_PER_MM, placed.max.0 * PT_PER_MM);
                let (y0, y1) = (h - placed.max.1 * PT_PER_MM, h - placed.min.1 * PT_PER_MM);
                let _ = writeln!(
                    ops,
                    "q {:.3} 0 0 {:.3} {x0:.3} {y0:.3} cm /Pic{k} Do Q",
                    x1 - x0,
                    y1 - y0
                );
            }
            if placed_on_paper {
                ops.push_str("\nQ\n");
            }
            let xobjects = if xobjects.is_empty() {
                String::new()
            } else {
                format!(" /XObject << {} >>", xobjects.trim_start())
            };
            objs.push((
                page_obj(i),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {sheet_w:.2} {sheet_h:.2}] /Resources << /Font << {fonts} >>{properties}{xobjects} >> /Contents {} 0 R /Annots [{}] >>",
                    page_obj(i) + 1,
                    annots.join(" ")
                )
                .into_bytes(),
            ));
            let stream = ops.as_bytes();
            let mut content = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
            content.extend_from_slice(stream);
            content.extend_from_slice(b"\nendstream");
            objs.push((page_obj(i) + 1, content));
            let mut item = format!(
                "<< /Title {} /Parent 4 0 R /Dest [{} 0 R /Fit]",
                pdf_text_string(&p.title),
                page_obj(i)
            );
            if i > 0 {
                let _ = write!(item, " /Prev {} 0 R", page_obj(i - 1) + 2);
            }
            if i + 1 < n {
                let _ = write!(item, " /Next {} 0 R", page_obj(i + 1) + 2);
            }
            item.push_str(" >>");
            objs.push((page_obj(i) + 2, item.into_bytes()));
        }
        objs.sort_by_key(|o| o.0);

        let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![0usize; objs.len() + 1];
        for (num, body) in &objs {
            if let Some(slot) = offsets.get_mut(*num) {
                *slot = out.len();
            }
            out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = out.len();
        let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for off in offsets.iter().skip(1) {
            let _ = writeln!(xref, "{off:010} 00000 n ");
        }
        let _ = write!(
            xref,
            "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objs.len() + 1
        );
        out.extend_from_slice(xref.as_bytes());
        out
    }
}

/// The page resource name of an embedded font: `/F2` for Inter, `/F3` for the first CJK font
/// and on up for the next ones.
#[cfg(test)]
pub fn font_resource(font: Embedded) -> &'static str {
    plane_font_resource(font, 0)
}

/// The page resource name of the part of an embedded font that prints the characters of Unicode
/// `plane`: [`font_resource`] for the Basic Multilingual Plane, and that name with `-1` to `-3`
/// after it for the planes beyond U+FFFF, whose characters are coded by their last 16 bits.
pub fn plane_font_resource(font: Embedded, plane: u8) -> &'static str {
    const NAMES: [[&str; 4]; 1 + wc_core::font::MAX_CJK_FONTS] = [
        ["F2", "F2-1", "F2-2", "F2-3"],
        ["F3", "F3-1", "F3-2", "F3-3"],
        ["F4", "F4-1", "F4-2", "F4-3"],
        ["F5", "F5-1", "F5-2", "F5-3"],
        ["F6", "F6-1", "F6-2", "F6-3"],
        ["F7", "F7-1", "F7-2", "F7-3"],
        ["F8", "F8-1", "F8-2", "F8-3"],
        ["F9", "F9-1", "F9-2", "F9-3"],
        ["F10", "F10-1", "F10-2", "F10-3"],
    ];
    let row = match font {
        Embedded::Inter => 0,
        Embedded::Cjk(i) => 1 + usize::from(i),
    };
    NAMES
        .get(row)
        .and_then(|names| names.get(usize::from(plane)))
        .copied()
        .unwrap_or("F2")
}

/// The objects of the embedded `font` (Inter as `/F2`, or a CJK font as `/F3` and up), numbered from
/// `first`: the Type 0 font, its
/// `CIDFontType2`, the font descriptor, the font file (a subset holding the glyphs the pages
/// print), the `ToUnicode` map that lets readers copy and search the text, and the
/// `CIDToGIDMap`. `None` when no
/// page has text of Unicode `plane` that needs it. A character's code (its CID) is the last 16
/// bits of its code point (all of it in the Basic Multilingual Plane), mapped to its glyph by the
/// `CIDToGIDMap`: characters that share a glyph (Ω and the ohm sign) keep their own codes, so
/// each copies as itself, and the `ToUnicode` map gives a character beyond U+FFFF back as its
/// surrogate pair.
fn unicode_font_objects(
    pages: &[PageData],
    embedded: Embedded,
    plane: u8,
    first: usize,
) -> Option<Vec<(usize, Vec<u8>)>> {
    // Code to the character, its glyph id and its width (per 1000 em).
    let mut glyphs: BTreeMap<u16, (char, u16, f64)> = BTreeMap::new();
    for page in pages {
        for prim in &page.drawn.prims {
            let Prim::Text { text, .. } = prim else {
                continue;
            };
            for c in text.chars() {
                if let Some(g) = wc_core::font::unicode_glyph(c)
                    && g.font == embedded
                    && u32::from(c) >> 16 == u32::from(plane)
                {
                    glyphs.entry(plane_code(c)).or_insert((c, g.id, g.width));
                }
            }
        }
    }
    if glyphs.is_empty() {
        return None;
    }
    let (font, base_name): (&[u8], &str) = match embedded {
        Embedded::Inter => (wc_core::font::UNICODE_FONT, "Inter-Regular"),
        Embedded::Cjk(i) => {
            let cjk = wc_core::font::cjk_font_at(usize::from(i))?;
            (&cjk.data, &cjk.name)
        }
    };
    let ids: BTreeSet<u16> = glyphs.values().map(|&(_, id, _)| id).collect();
    // The subset of the bundled font always reads, and the CJK font was chosen for having
    // TrueType outlines; were one ever not to, the whole font goes in.
    let file = crate::subset::subset(font, &ids).unwrap_or_else(|| font.to_vec());
    // A subset's name starts with a tag of six capitals that tells it apart from other subsets
    // of the same font, here from the glyphs it holds.
    let mut hash: u32 = 0x811c_9dc5;
    for id in &ids {
        for b in id.to_be_bytes() {
            hash = (hash ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    let tag: String = (0..6)
        .map(|k| char::from(b'A' + u8::try_from((hash >> (5 * k)) % 26).unwrap_or(0)))
        .collect();
    let name = format!("{tag}+{base_name}");
    let m = crate::subset::metrics(font).unwrap_or(crate::subset::Metrics {
        bbox: [-750.0, -250.0, 1250.0, 1000.0],
        ascent: 970.0,
        descent: -240.0,
        cap_height: 727.0,
    });
    let widths: String = glyphs
        .iter()
        .map(|(code, (_, _, w))| format!(" {code} [{w:.0}]"))
        .collect();
    // Two bytes per code up to the highest one: the glyph id, 0 (no glyph) for unused codes.
    let top = glyphs.keys().next_back().map_or(0, |&c| usize::from(c));
    let mut cid_to_gid = vec![0u8; 2 * (top + 1)];
    for (&code, &(_, id, _)) in &glyphs {
        let at = 2 * usize::from(code);
        if let Some(slot) = cid_to_gid.get_mut(at..at + 2) {
            slot.copy_from_slice(&id.to_be_bytes());
        }
    }
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<(&u16, &(char, u16, f64))> = glyphs.iter().collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for (id, (c, _, _)) in chunk {
            let units: String = c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(cmap, "<{id:04X}> <{units}>");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
    let [x0, y0, x1, y1] = m.bbox;
    Some(vec![
        (
            first,
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
                first + 1,
                first + 4
            )
            .into_bytes(),
        ),
        (
            first + 1,
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /W [{} ] /CIDToGIDMap {} 0 R >>",
                first + 2,
                widths,
                first + 5
            )
            .into_bytes(),
        ),
        (
            first + 2,
            format!(
                "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [{x0:.0} {y0:.0} {x1:.0} {y1:.0}] /ItalicAngle 0 /Ascent {:.0} /Descent {:.0} /CapHeight {:.0} /StemV 80 /FontFile2 {} 0 R >>",
                m.ascent,
                m.descent,
                m.cap_height,
                first + 3
            )
            .into_bytes(),
        ),
        (
            first + 3,
            stream(
                format!("<< /Length1 {} /Filter /FlateDecode", file.len()),
                &miniz_oxide::deflate::compress_to_vec_zlib(&file, 6),
            ),
        ),
        (first + 4, stream("<<".to_owned(), cmap.as_bytes())),
        (
            first + 5,
            stream(
                "<< /Filter /FlateDecode".to_owned(),
                &miniz_oxide::deflate::compress_to_vec_zlib(&cid_to_gid, 6),
            ),
        ),
    ])
}

/// `c`'s code in the embedded font that prints its plane: the last 16 bits of its code point.
fn plane_code(c: char) -> u16 {
    u16::try_from(u32::from(c) & 0xFFFF).unwrap_or(0)
}

/// A stream object: `dict` (an open dictionary, without its `>>`) with the length of `data`
/// added, then `data` between `stream` and `endstream`.
fn stream(dict: String, data: &[u8]) -> Vec<u8> {
    let mut body = format!("{dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(b"\nendstream");
    body
}

/// The image XObject holding `img`'s samples as object `obj`, and its soft mask (numbered from
/// `next_free`, which moves past it) when the picture is transparent.
fn image_objects(img: &PageImage, obj: usize, next_free: &mut usize) -> Vec<(usize, Vec<u8>)> {
    let mut out = Vec::new();
    let mut smask = String::new();
    if let Some(alpha) = &img.alpha {
        let m = *next_free;
        *next_free += 1;
        smask = format!(" /SMask {m} 0 R");
        out.push((
            m,
            stream(
                format!(
                    "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
                    img.width, img.height
                ),
                alpha,
            ),
        ));
    }
    out.push((
        obj,
        stream(
            format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{} /BitsPerComponent 8 /Filter /{}{}{smask}",
                img.width, img.height, img.colour_space, img.filter, img.extra
            ),
            &img.data,
        ),
    ));
    out
}

/// Builds a content stream in page millimetres (y down), converting to PDF points (y up).
pub struct Pen {
    pub ops: String,
    pub prims: Vec<Prim>,
    pub layers: BTreeSet<Layer>,
    /// Pictures drawn so far (see [`Pen::picture`]), in the order of their `/Pic` names.
    pub pictures: Vec<Placed>,
    layer: Option<Layer>,
    ink: Stroke,
    page_h: f64,
}

impl Pen {
    pub fn new(page_h_mm: f64) -> Self {
        Self {
            ops: String::new(),
            prims: Vec::new(),
            layers: BTreeSet::new(),
            pictures: Vec::new(),
            layer: None,
            ink: Stroke {
                rgb: (0.0, 0.0, 0.0),
                width: 0.25,
            },
            page_h: page_h_mm,
        }
    }

    fn p(&self, x: f64, y: f64) -> (f64, f64) {
        (x * PT_PER_MM, (self.page_h - y) * PT_PER_MM)
    }

    pub fn width(&mut self, mm: f64) {
        let _ = writeln!(self.ops, "{:.3} w", mm * PT_PER_MM);
        self.ink.width = mm;
    }

    pub fn colour(&mut self, r: f64, g: f64, b: f64) {
        let _ = writeln!(self.ops, "{r:.3} {g:.3} {b:.3} RG {r:.3} {g:.3} {b:.3} rg");
        self.ink.rgb = (r, g, b);
    }

    pub fn polyline(&mut self, pts: &[(f64, f64)], closed: bool) {
        let Some(first) = pts.first().filter(|_| all_finite(pts)) else {
            return;
        };
        self.path(pts.to_vec(), closed, false);
        let (x, y) = self.p(first.0, first.1);
        let _ = writeln!(self.ops, "{x:.2} {y:.2} m");
        for q in &pts[1..] {
            let (x, y) = self.p(q.0, q.1);
            let _ = writeln!(self.ops, "{x:.2} {y:.2} l");
        }
        self.ops.push_str(if closed { "s\n" } else { "S\n" });
    }

    /// A closed outline filled with the pen colour.
    pub fn polygon_filled(&mut self, pts: &[(f64, f64)]) {
        let Some(first) = pts.first().filter(|_| all_finite(pts)) else {
            return;
        };
        self.path(pts.to_vec(), true, true);
        let (x, y) = self.p(first.0, first.1);
        let _ = writeln!(self.ops, "{x:.2} {y:.2} m");
        for q in &pts[1..] {
            let (x, y) = self.p(q.0, q.1);
            let _ = writeln!(self.ops, "{x:.2} {y:.2} l");
        }
        self.ops.push_str("h f\n");
    }

    pub fn line(&mut self, a: (f64, f64), b: (f64, f64)) {
        self.polyline(&[a, b], false);
    }

    /// The picture of `file` stretched over the rectangle from `min` to `max` (page
    /// millimetres, y down), drawn here among the other operators. A rectangle that is not
    /// finite or has no area draws nothing.
    pub fn picture(&mut self, file: &str, image: std::sync::Arc<PageImage>, min: (f64, f64), max: (f64, f64)) {
        let (a, b) = (self.p(min.0, max.1), self.p(max.0, min.1));
        if !all_finite(&[a, b]) || b.0 - a.0 <= 0.0 || b.1 - a.1 <= 0.0 {
            return;
        }
        let k = self.pictures.len();
        let _ = writeln!(
            self.ops,
            "q {:.3} 0 0 {:.3} {:.3} {:.3} cm /Pic{k} Do Q",
            b.0 - a.0,
            b.1 - a.1,
            a.0,
            a.1
        );
        self.pictures.push(Placed {
            image,
            min,
            max,
            inline: Some((file.to_owned(), self.prims.len())),
        });
    }

    /// A closed outline filled with the paper's white and no outline, hiding what was drawn
    /// under it (a DWG WIPEOUT). The pen colour stays as it was.
    pub fn mask(&mut self, pts: &[(f64, f64)]) {
        let (r, g, b) = self.ink.rgb;
        self.colour(1.0, 1.0, 1.0);
        self.polygon_filled(pts);
        self.colour(r, g, b);
    }

    fn path(&mut self, points: Vec<(f64, f64)>, closed: bool, filled: bool) {
        self.prims.push(Prim::Path {
            points,
            closed,
            filled,
            ink: self.ink,
            layer: self.layer,
        });
    }

    /// Draw what follows on an optional layer, until [`Pen::end_layer`]. Layers do not nest.
    pub fn begin_layer(&mut self, layer: Layer) {
        if self.layer.is_some() {
            self.end_layer();
        }
        let _ = writeln!(self.ops, "/OC /{} BDC", layer.tag());
        self.layers.insert(layer);
        self.layer = Some(layer);
    }

    pub fn end_layer(&mut self) {
        if self.layer.take().is_some() {
            self.ops.push_str("EMC\n");
        }
    }

    fn corners(min: (f64, f64), max: (f64, f64)) -> Vec<(f64, f64)> {
        vec![min, (max.0, min.1), max, (min.0, max.1)]
    }

    pub fn rect(&mut self, min: (f64, f64), max: (f64, f64)) {
        if !all_finite(&[min, max]) {
            return;
        }
        self.path(Self::corners(min, max), true, false);
        let (x, y) = self.p(min.0, max.1);
        let _ = writeln!(
            self.ops,
            "{x:.2} {y:.2} {:.2} {:.2} re S",
            (max.0 - min.0) * PT_PER_MM,
            (max.1 - min.1) * PT_PER_MM
        );
    }

    pub fn fill_rect(&mut self, min: (f64, f64), max: (f64, f64)) {
        if !all_finite(&[min, max]) {
            return;
        }
        self.path(Self::corners(min, max), true, true);
        let (x, y) = self.p(min.0, max.1);
        let _ = writeln!(
            self.ops,
            "{x:.2} {y:.2} {:.2} {:.2} re f",
            (max.0 - min.0) * PT_PER_MM,
            (max.1 - min.1) * PT_PER_MM
        );
    }

    /// Arc from `start` to `end` degrees, angles measured clockwise on the page from +x.
    pub fn arc(&mut self, c: (f64, f64), r: f64, start: f64, end: f64, filled: bool) {
        if !all_finite(&[c, (r, start), (end, 0.0)]) {
            return;
        }
        // A negative radius puts every point on the far side of the centre: the same circle, the
        // arc turned half round. Stored as such, so the SVG and DXF, which need a radius of at
        // least 0, draw what the PDF does.
        // The sweep comes from the angles as given: turned first, a tiny arc could round to a full
        // turn (0° and 1e-14° both become 180°).
        let mut sweep = end - start;
        if sweep <= 0.0 {
            sweep += 360.0;
        }
        let (r, start) = if r < 0.0 { (-r, start + 180.0) } else { (r, start) };
        self.prims.push(Prim::Arc {
            center: c,
            radius: r,
            start,
            end: start + sweep,
            filled,
            ink: self.ink,
            layer: self.layer,
        });
        // A negative sweep (an arc stored past a full turn) is drawn backwards, as long as it is.
        // A sweep of a full turn or more looks the same as one turn, which is all that is drawn:
        // angles stored far out (1e9° to 0°) cost no more than a circle.
        let drawn = sweep.clamp(-360.0, 360.0);
        let segs = ((drawn.abs() / 90.0).ceil() as usize).max(1);
        let step = drawn / segs as f64;
        let k = 4.0 / 3.0 * (step.to_radians() / 4.0).tan();
        let at = |deg: f64| {
            let t = deg.to_radians();
            (c.0 + r * t.cos(), c.1 + r * t.sin())
        };
        let d = |deg: f64| {
            let t = deg.to_radians();
            (-r * t.sin(), r * t.cos())
        };
        let s0 = at(start);
        let (x, y) = self.p(s0.0, s0.1);
        let _ = writeln!(self.ops, "{x:.2} {y:.2} m");
        for i in 0..segs {
            let a0 = start + step * i as f64;
            let a1 = a0 + step;
            let (p0, p3) = (at(a0), at(a1));
            let (d0, d1) = (d(a0), d(a1));
            let c1 = self.p(p0.0 + k * d0.0, p0.1 + k * d0.1);
            let c2 = self.p(p3.0 - k * d1.0, p3.1 - k * d1.1);
            let e = self.p(p3.0, p3.1);
            let _ = writeln!(
                self.ops,
                "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c",
                c1.0, c1.1, c2.0, c2.1, e.0, e.1
            );
        }
        self.ops.push_str(if filled { "f\n" } else { "S\n" });
    }

    pub fn circle(&mut self, c: (f64, f64), r: f64, filled: bool) {
        self.arc(c, r, 0.0, 360.0, filled);
    }

    /// Text with its baseline at `at`. `align`: 0 left, 1 centre, 2 right.
    pub fn text(&mut self, at: (f64, f64), height_mm: f64, align: u8, s: &str) {
        self.text_at_angle(at, height_mm, align, 0.0, s);
    }

    /// Text turned by `angle` degrees counter-clockwise around its anchor. Text whose height is
    /// not above zero is left out, as the editor shows none: a negative font size would print
    /// it upside down in the PDF and as an invalid size in the SVG and DXF.
    /// A tab is drawn as a space and Unicode format characters are left out
    /// ([`wc_core::font::drawn_text`]), so they never print as `?`.
    pub fn text_at_angle(&mut self, at: (f64, f64), height_mm: f64, align: u8, angle: f64, s: &str) {
        let s = &*wc_core::font::drawn_text(s);
        if s.is_empty() || !all_finite(&[at, (height_mm, 0.0)]) || height_mm <= 0.0 {
            return;
        }
        let size = height_mm * PT_PER_MM / 0.72; // cap height to font size
        let w = text_width_mm(s, height_mm);
        let shift = match align {
            1 => -w / 2.0,
            2 => -w,
            _ => 0.0,
        };
        let angle = if angle.is_finite() { angle } else { 0.0 };
        let (sin, cos) = angle.to_radians().sin_cos();
        self.prims.push(Prim::Text {
            at: (at.0 + shift * cos, at.1 - shift * sin),
            anchor: at,
            align: if matches!(align, 1 | 2) { align } else { 0 },
            height: height_mm,
            angle,
            text: s.to_owned(),
            ink: self.ink,
            layer: self.layer,
        });
        if angle == 0.0 {
            let (px, py) = self.p(at.0 + shift, at.1);
            self.ops.push_str(&shown(s, size, &format!("{px:.2} {py:.2} Td")));
            return;
        }
        // The page's y runs down and the PDF's up, so a counter-clockwise turn on paper is a
        // counter-clockwise turn in PDF space too; the alignment shift runs along the text.
        let (px, py) = self.p(at.0 + shift * cos, at.1 - shift * sin);
        let place = format!("{cos:.5} {sin:.5} {:.5} {cos:.5} {px:.2} {py:.2} Tm", -sin);
        self.ops.push_str(&shown(s, size, &place));
    }
}

/// `s` split into runs for the page's fonts: `/F1` (Helvetica, WinAnsi codes as [`pdf_text`]
/// writes them), and for the characters WinAnsi has no code for, `/F2` (the embedded Inter) or
/// `/F3` and up (the embedded CJK fonts), with two-byte codes; a character beyond U+FFFF from the
/// font's part for its plane ([`plane_font_resource`]). Each run is a hex string.
pub fn text_runs(s: &str) -> Vec<(&'static str, String)> {
    let mut runs: Vec<(&'static str, String)> = Vec::new();
    for c in s.chars() {
        let glyph = wc_core::font::unicode_glyph(c);
        let plane = u8::try_from(u32::from(c) >> 16).unwrap_or(0);
        let font = glyph.map_or("F1", |g| plane_font_resource(g.font, plane));
        if runs.last().is_none_or(|(f, _)| *f != font) {
            runs.push((font, String::new()));
        }
        let Some((_, hex)) = runs.last_mut() else {
            continue;
        };
        match glyph {
            // The character's code point (its last 16 bits beyond U+FFFF) is its code in the
            // embedded font (see `unicode_font_objects`), so two characters sharing a glyph
            // still copy apart.
            Some(_) => {
                let _ = write!(hex, "{:04X}", plane_code(c));
            }
            None => {
                let _ = write!(hex, "{:02X}", winansi_byte(c));
            }
        }
    }
    runs
}

/// The text object that shows `s` at font size `size`, placed by `place` (a `Td` or `Tm`):
/// one `Tj` per font run, each starting where the one before it ended.
fn shown(s: &str, size: f64, place: &str) -> String {
    let mut out = String::from("BT");
    for (i, (font, hex)) in text_runs(s).iter().enumerate() {
        let _ = write!(out, " /{font} {size:.2} Tf");
        if i == 0 {
            let _ = write!(out, " {place}");
        }
        let _ = write!(out, " <{hex}> Tj");
    }
    out.push_str(" ET\n");
    out
}

pub use wc_core::font::text_width_mm;

/// Whether every number is finite, with room to spare. `nan` and `inf` are valid TOML numbers,
/// so a hand-edited project can hold them; a shape with one is left out rather than written as
/// `NaN` or `inf`, which PDF readers refuse (and the SVG and DXF would draw at the page corner).
/// A huge finite value such as `1e308` is left out too, as it overflows to `inf` once turned
/// into points (or into a width from two corners).
fn all_finite(pts: &[(f64, f64)]) -> bool {
    /// Far beyond any page, and far from where `f64` arithmetic overflows.
    const LIMIT: f64 = 1e300;
    pts.iter().all(|(x, y)| x.abs() < LIMIT && y.abs() < LIMIT)
}

/// A page label prefix as a PDF text string: printable ASCII as a literal string with `(`, `)`
/// and `\` escaped, anything else as UTF-16BE hex with a byte order mark.
fn page_label(s: &str) -> String {
    if s.chars().all(|c| matches!(c, ' '..='~')) {
        let mut out = String::from("(");
        for c in s.chars() {
            if matches!(c, '(' | ')' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push(')');
        return out;
    }
    let mut out = String::from("<FEFF");
    for unit in s.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// Parse the trailer, check `startxref` lands on the table and that every entry points at
    /// its own `N 0 obj` header. Returns the object count (the table's size minus entry 0).
    fn check_xref(pdf: &[u8]) -> usize {
        assert!(pdf.starts_with(b"%PDF-1.7\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let Some(sx) = pdf.windows(10).rposition(|w| w == b"startxref\n") else {
            unreachable!("no startxref")
        };
        let Some(tail) = pdf.get(sx + 10..).and_then(|t| std::str::from_utf8(t).ok()) else {
            unreachable!("startxref tail is not text")
        };
        let Some(start) = tail.lines().next().and_then(|l| l.parse::<usize>().ok()) else {
            unreachable!("startxref offset: {tail}")
        };
        let Some(table) = pdf.get(start..).and_then(|t| std::str::from_utf8(t).ok()) else {
            unreachable!("xref at {start} is not text")
        };
        let mut lines = table.lines();
        assert_eq!(lines.next(), Some("xref"));
        let Some(size) = lines
            .next()
            .and_then(|l| l.strip_prefix("0 "))
            .and_then(|l| l.parse::<usize>().ok())
        else {
            unreachable!("xref subsection header")
        };
        assert_eq!(lines.next(), Some("0000000000 65535 f "));
        for num in 1..size {
            let Some(line) = lines.next() else {
                unreachable!("xref ends before object {num}")
            };
            assert_eq!(line.len(), 19, "fixed-width entry: {line:?}");
            let Some(off) = line.strip_suffix(" 00000 n ").and_then(|o| o.parse::<usize>().ok()) else {
                unreachable!("entry {num}: {line:?}")
            };
            let header = format!("{num} 0 obj\n");
            assert!(
                pdf.get(off..).is_some_and(|b| b.starts_with(header.as_bytes())),
                "object {num} at {off}"
            );
        }
        assert_eq!(lines.next(), Some("trailer"));
        assert_eq!(
            lines.next(),
            Some(format!("<< /Size {size} /Root 1 0 R /Info 5 0 R >>").as_str())
        );
        // Object headers appear exactly once each, so no object is written twice.
        for num in 1..size {
            let header = format!("\n{num} 0 obj\n");
            let text = String::from_utf8_lossy(pdf);
            assert_eq!(text.matches(&header).count(), 1, "object {num} written once");
        }
        size - 1
    }

    /// The body of object `num`, between `N 0 obj` and `endobj`, as lossy text.
    fn object(pdf: &[u8], num: usize) -> String {
        let header = format!("\n{num} 0 obj\n");
        let Some(at) = find(pdf, header.as_bytes()) else {
            unreachable!("no object {num}")
        };
        let rest = pdf.get(at + header.len()..).unwrap_or_default();
        let end = find(rest, b"\nendobj\n").unwrap_or(rest.len());
        String::from_utf8_lossy(rest.get(..end).unwrap_or_default()).into_owned()
    }

    fn image(alpha: Option<Vec<u8>>) -> PageImage {
        PageImage {
            width: 2,
            height: 1,
            colour_space: "DeviceRGB",
            filter: "FlateDecode",
            extra: "",
            data: vec![1, 2, 3, 4, 5, 6],
            alpha,
            min: (0.0, 0.0),
            max: (10.0, 5.0),
        }
    }

    #[test]
    fn empty_document_is_well_formed() {
        let pdf = Doc::new("Empty").finish(&BTreeMap::new());
        assert_eq!(check_xref(&pdf), 5, "catalog, pages, font, outlines, info");
        assert_eq!(object(&pdf, 2), "<< /Type /Pages /Kids [] /Count 0 >>");
        assert_eq!(object(&pdf, 4), "<< /Type /Outlines /Count 0 >>");
        let catalog = object(&pdf, 1);
        assert!(!catalog.contains("/PageLabels"), "{catalog}");
        assert!(!catalog.contains("/OCProperties"), "{catalog}");
    }

    #[test]
    fn pages_outline_chain_and_content_lengths() {
        let mut doc = Doc::new("Three");
        for (k, ops) in ["0 0 m 1 1 l S\n", "", "BT (\u{e6}\u{f8}) Tj ET\n"].iter().enumerate() {
            let drawn = Drawn {
                ops: (*ops).to_owned(),
                ..Drawn::default()
            };
            doc.add_page((297.0, 210.0), &format!("{}", k + 1), &format!("Sheet {k}"), drawn);
        }
        let pdf = doc.finish(&BTreeMap::new());
        assert_eq!(check_xref(&pdf), 5 + 3 * 3);
        assert_eq!(
            object(&pdf, 2),
            "<< /Type /Pages /Kids [6 0 R 9 0 R 12 0 R] /Count 3 >>"
        );
        assert_eq!(
            object(&pdf, 4),
            "<< /Type /Outlines /First 8 0 R /Last 14 0 R /Count 3 >>"
        );
        let first = object(&pdf, 8);
        assert!(!first.contains("/Prev") && first.contains("/Next 11 0 R"), "{first}");
        let mid = object(&pdf, 11);
        assert!(mid.contains("/Prev 8 0 R /Next 14 0 R"), "{mid}");
        assert!(mid.contains("/Dest [9 0 R /Fit]"), "{mid}");
        let last = object(&pdf, 14);
        assert!(last.contains("/Prev 11 0 R") && !last.contains("/Next"), "{last}");
        // A4 landscape in points, and each content stream's /Length counts its bytes (the
        // non-ASCII letters are two UTF-8 bytes each).
        assert!(object(&pdf, 6).contains("/MediaBox [0 0 841.89 595.28]"));
        for (num, ops) in [(7, "0 0 m 1 1 l S\n"), (10, ""), (13, "BT (\u{e6}\u{f8}) Tj ET\n")] {
            let body = object(&pdf, num);
            let expected = format!("<< /Length {} >>\nstream\n{ops}\nendstream", ops.len());
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn links_flip_y_and_drop_unknown_targets() {
        let mut doc = Doc::new("Links");
        let drawn = Drawn {
            links: vec![
                Link {
                    min: (10.0, 20.0),
                    max: (30.0, 40.0),
                    target_page_id: "b".to_owned(),
                },
                Link {
                    min: (0.0, 0.0),
                    max: (1.0, 1.0),
                    target_page_id: "gone".to_owned(),
                },
            ],
            ..Drawn::default()
        };
        doc.add_page((100.0, 100.0), "", "A", drawn);
        doc.add_page((100.0, 100.0), "", "B", Drawn::default());
        let index = BTreeMap::from([("a".to_owned(), 0), ("b".to_owned(), 1)]);
        let pdf = doc.finish(&index);
        check_xref(&pdf);
        let page = object(&pdf, 6);
        assert_eq!(page.matches("/Subtype /Link").count(), 1, "{page}");
        let (x0, x1) = (10.0 * PT_PER_MM, 30.0 * PT_PER_MM);
        let (y0, y1) = (60.0 * PT_PER_MM, 80.0 * PT_PER_MM);
        let rect = format!("/Rect [{x0:.2} {y0:.2} {x1:.2} {y1:.2}]");
        assert!(page.contains(&rect), "{rect} in {page}");
        assert!(page.contains("/Dest [9 0 R /Fit]"), "{page}");
        assert!(object(&pdf, 9).contains("/Annots []"));
        // Unnumbered sheets count on in decimal from their position.
        let catalog = object(&pdf, 1);
        assert!(
            catalog.contains("/PageLabels << /Nums [0 << /S /D /St 1 >> 1 << /S /D /St 2 >>] >>"),
            "{catalog}"
        );
    }

    #[test]
    fn page_label_escapes_literal_strings() {
        assert_eq!(page_label("R1"), "(R1)");
        assert_eq!(page_label(""), "()");
        assert_eq!(page_label(r"a(b)\c"), r"(a\(b\)\\c)");
        assert_eq!(page_label("\u{c5}1"), "<FEFF00C50031>");
        // A tab is not printable ASCII, so it goes as UTF-16 rather than raw in a literal.
        assert_eq!(page_label("a\tb"), "<FEFF006100090062>");
    }

    #[test]
    fn pdf_text_maps_winansi_and_falls_back() {
        assert_eq!(pdf_text(""), "<>");
        assert_eq!(pdf_text("A("), "<4128>");
        assert_eq!(
            pdf_text("\u{e9}\u{20ac}"),
            "<E980>",
            "e-acute is Latin-1, the euro WinAnsi 0x80"
        );
        assert_eq!(pdf_text("a\u{2192}b"), "<613E62>", "an arrow becomes '>'");
        assert_eq!(pdf_text("\u{65e5}"), "<3F>", "outside WinAnsi becomes '?'");
    }

    #[test]
    fn a_tab_prints_as_a_space_and_format_characters_not_at_all() {
        // #2026: neither may come out as '?'.
        assert_eq!(pdf_text("a\tb"), "<612062>");
        assert_eq!(pdf_text("\u{200e}K\u{200b}1\u{feff}\u{2060}\u{202e}\u{ad}"), "<4B31>");
        // The pen draws, measures and records the text as printed.
        let mut pen = Pen::new(100.0);
        pen.text((10.0, 10.0), 2.5, 2, "\u{200e}a\tb\u{200f}");
        pen.text((10.0, 20.0), 2.5, 0, "\u{feff}\u{200b}");
        let texts: Vec<&str> = pen
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["a b"], "a text of format characters only draws nothing");
        assert!(pen.ops.contains("<612062> Tj"), "{}", pen.ops);
        assert!(!pen.ops.contains("3F"), "{}", pen.ops);
        let Some(Prim::Text { at, .. }) = pen.prims.first() else {
            unreachable!("{:?}", pen.prims.len())
        };
        assert!((at.0 - (10.0 - text_width_mm("a b", 2.5))).abs() < 1e-9, "{at:?}");
    }

    #[test]
    fn pdf_text_string_writes_surrogate_pairs() {
        assert_eq!(pdf_text_string(""), "<>");
        assert_eq!(
            pdf_text_string("(x)"),
            "<287829>",
            "ASCII parentheses need no escape in hex"
        );
        assert_eq!(pdf_text_string("\u{1F600}"), "<FEFFD83DDE00>");
        assert_eq!(
            pdf_text_string("a\nb"),
            "<FEFF0061000A0062>",
            "a newline is not printable"
        );
    }

    #[test]
    fn info_entries_are_trimmed_and_blanks_skipped() {
        let mut doc = Doc::new("T");
        doc.set_info("Author", "  Kari  ");
        doc.set_info("Subject", "   ");
        doc.set_info("Keywords", "");
        let pdf = doc.finish(&BTreeMap::new());
        check_xref(&pdf);
        assert_eq!(
            object(&pdf, 5),
            format!("<< /Title <54> /Producer (WiringCraft) /Author {} >>", pdf_text("Kari"))
        );
    }

    #[test]
    fn shared_picture_is_stored_once_with_one_soft_mask() {
        let logo = Arc::new(image(Some(vec![9, 9])));
        let mut doc = Doc::new("Pics");
        for _ in 0..2 {
            let drawn = Drawn {
                pictures: vec![
                    Placed {
                        image: Arc::clone(&logo),
                        min: (0.0, 0.0),
                        max: (10.0, 10.0),
                        inline: None,
                    },
                    Placed {
                        image: Arc::clone(&logo),
                        min: (20.0, 0.0),
                        max: (30.0, 10.0),
                        inline: None,
                    },
                ],
                ..Drawn::default()
            };
            doc.add_page((100.0, 100.0), "", "P", drawn);
        }
        let pdf = doc.finish(&BTreeMap::new());
        // 5 fixed + 2 pages x 3, then the image (12) and its soft mask (13).
        assert_eq!(check_xref(&pdf), 13);
        let img = object(&pdf, 12);
        assert!(
            img.contains("/ColorSpace /DeviceRGB") && img.contains("/SMask 13 0 R"),
            "{img}"
        );
        assert!(img.contains("/Length 6 >>"), "{img}");
        let mask = object(&pdf, 13);
        assert!(
            mask.contains("/ColorSpace /DeviceGray") && mask.contains("/Length 2 >>"),
            "{mask}"
        );
        for page in [6, 9] {
            let body = object(&pdf, page);
            assert!(body.contains("/XObject << /Pic0 12 0 R /Pic1 12 0 R >>"), "{body}");
        }
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Subtype /Image").count(), 2, "one image and one mask");
    }

    #[test]
    fn underlay_turns_on_scans_layer_and_numbers_after_it() {
        let mut doc = Doc::new("Scan");
        let drawn = Drawn {
            underlay: Some(image(None)),
            ..Drawn::default()
        };
        doc.add_page((100.0, 100.0), "S1", "Scan", drawn);
        doc.add_page((100.0, 100.0), "S2", "Plain", Drawn::default());
        let pdf = doc.finish(&BTreeMap::new());
        // 5 fixed + 2 pages x 3, one layer (12), one underlay image (13), no mask.
        assert_eq!(check_xref(&pdf), 13);
        assert_eq!(
            object(&pdf, 12),
            format!("<< /Type /OCG /Name {} >>", pdf_text_string(Layer::Scans.title()))
        );
        let catalog = object(&pdf, 1);
        assert!(catalog.contains("/OCProperties << /OCGs [12 0 R]"), "{catalog}");
        assert!(catalog.contains("/Nums [0 << /P (S1) >> 1 << /P (S2) >>]"), "{catalog}");
        let first = object(&pdf, 6);
        assert!(first.contains("/XObject << /Im0 13 0 R >>"), "{first}");
        assert!(!object(&pdf, 9).contains("/XObject"));
        assert!(object(&pdf, 7).contains("/Im0 Do Q EMC"));
        assert!(!object(&pdf, 13).contains("/SMask"));
    }
}
