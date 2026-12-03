//! Page layout: frame, column grid, title block, symbols, wires and cross-references.

use std::collections::{BTreeMap, BTreeSet};

use wc_core::geom::{Align, Point, Shape};
use wc_core::symbol::SymbolRole;
use wc_core::{DeviceTag, Endpoint, Page, PageSize, Project, Symbol};

use crate::Options;
use crate::writer::{Drawn, Layer, Link, Pen, text_width_mm};

pub use wc_core::project::FRAME_COLUMNS;
pub(crate) const MARGIN: f64 = wc_core::project::FRAME_MARGIN;
pub(crate) const HEADER: f64 = 6.0;
#[cfg(test)]
const TITLE_H: f64 = wc_core::template::TITLE_HEIGHT;

/// The column (1-based) a point falls into with the built-in column count; a project's own
/// count is [`Project::column_of`].
pub fn column_of(size: PageSize, x: f64) -> usize {
    size.column_of(x)
}

/// A pin's position on the page.
pub use wc_core::pin_position;

/// One appearance of a tagged symbol.
#[derive(Debug, Clone)]
pub struct Appearance {
    pub page_id: String,
    /// The page's position in the project's page order.
    pub page_index: usize,
    pub page_number: String,
    pub column: usize,
    /// The reference row, 1 for `A`.
    pub row: usize,
    /// The pins, for contact listings such as `13-14`.
    pub pins: Vec<String>,
    /// The placed symbol's id on its page.
    pub item: String,
}

impl Appearance {
    /// Where it sits in reading order: page, then column, then row.
    pub fn position(&self) -> (usize, usize, usize) {
        (self.page_index, self.column, self.row)
    }

    /// `page/column.row`, such as `3/2.B`. Blanks around a stored page number are left out, as
    /// wire numbering leaves them out.
    pub fn location(&self) -> String {
        format!(
            "{}/{}.{}",
            self.page_number.trim(),
            self.column,
            wc_core::project::row_letter(self.row)
        )
    }
}

#[derive(Debug, Default)]
pub struct CrossRefs {
    pub mains: BTreeMap<DeviceTag, Vec<Appearance>>,
    pub auxes: BTreeMap<DeviceTag, Vec<Appearance>>,
    /// Standalone devices by tag, such as a breaker or motor protection breaker: a contact
    /// with no coil of its tag points to one of these instead (#1467).
    pub standalones: BTreeMap<DeviceTag, Vec<Appearance>>,
    /// Interruption points on schematic pages, by tag.
    pub links: BTreeMap<DeviceTag, Vec<Appearance>>,
    /// Interruption points repeated on overview pages (line diagrams), by tag. They link
    /// nothing in the schematic, so only a point on an overview page lists them.
    pub overview_links: BTreeMap<DeviceTag, Vec<Appearance>>,
}

/// A cross-reference text next to a symbol, pointing at another page.
#[derive(Debug, Clone, PartialEq)]
pub struct XrefMark {
    /// Baseline anchor in page mm.
    pub at: Point,
    pub align: Align,
    pub text: String,
    /// The page the reference points to (the first one when it lists several).
    pub target_page_id: String,
}

pub use wc_core::xref::HEIGHT as XREF_HEIGHT;

pub use wc_core::tag::tag_lines;

/// Cross-reference texts for a page: a coil (or a breaker with aux contacts) lists its contacts
/// with their pins and locations, a contact points back to it, an interruption point lists where the wire continues.
/// Problems (a contact without a coil, an interruption point without a partner) go to `warnings`.
pub fn xref_marks(
    page: &Page,
    symbols: &BTreeMap<String, Symbol>,
    xref: &CrossRefs,
    warnings: &mut Vec<String>,
) -> Vec<XrefMark> {
    let mut out = Vec::new();
    for s in &page.symbols {
        let (Some(tag), Some(sym)) = (&s.tag, symbols.get(&s.symbol)) else {
            continue;
        };
        let placed: Vec<Shape> = sym
            .graphics
            .iter()
            .map(|g| g.placed(s.at, s.rotation, s.mirror))
            .collect();
        let below = placed.iter().map(|g| g.bounds().1.y).fold(s.at.y, f64::max);
        let right = placed.iter().map(|g| g.bounds().1.x).fold(s.at.x, f64::max);
        let (tag_align, tag_at) = tag_lines(s, sym, tag);
        match sym.role {
            // A breaker or MPCB lists its aux contacts as a coil does, unless a coil of its
            // tag lists them already (#1467).
            SymbolRole::Main | SymbolRole::Standalone
                if sym.role == SymbolRole::Main || !xref.mains.contains_key(tag) =>
            {
                for (i, a) in xref.auxes.get(tag).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                    out.push(XrefMark {
                        at: wc_core::xref::contact_line_at(s.at, below, i),
                        align: Align::Left,
                        text: wc_core::xref::contact_text(&a.pins, &a.location()),
                        target_page_id: a.page_id.clone(),
                    });
                }
            }
            SymbolRole::Auxiliary => match xref
                .mains
                .get(tag)
                .or_else(|| xref.standalones.get(tag))
                .and_then(|m| m.first())
            {
                Some(main) => out.push(XrefMark {
                    at: tag_at.last().map_or(s.at, |(at, _)| *at + Point::new(0.0, 3.0)),
                    align: tag_align,
                    text: format!("> {}", main.location()),
                    target_page_id: main.page_id.clone(),
                }),
                None => warnings.push(format!("page {}: contact {tag} has no coil", page.number)),
            },
            SymbolRole::Interruption => {
                // A point on a schematic page continues only on schematic pages; one on an
                // overview page may have its partner anywhere (as the project check counts).
                let repeats = xref.overview_links.get(tag).filter(|_| page.overview);
                let mut others: Vec<&Appearance> = xref
                    .links
                    .get(tag)
                    .into_iter()
                    .chain(repeats)
                    .flatten()
                    .filter(|a| !(a.page_id == page.id && a.item == s.id))
                    .collect();
                others.sort_by_key(|a| a.position());
                match others.first() {
                    Some(first) => out.push(XrefMark {
                        at: Point::new(right + 1.5, s.at.y + 0.7 + (below - s.at.y) / 2.0),
                        align: Align::Left,
                        text: others.iter().map(|a| a.location()).collect::<Vec<_>>().join(" "),
                        target_page_id: first.page_id.clone(),
                    }),
                    None => warnings.push(format!("page {}: interruption point {tag} has no partner", page.number)),
                }
            }
            _ => {}
        }
    }
    out
}

impl CrossRefs {
    pub fn build(project: &Project, symbols: &BTreeMap<String, Symbol>) -> Self {
        let mut x = CrossRefs::default();
        for (page_index, page) in project.pages.iter().enumerate() {
            for s in &page.symbols {
                let (Some(tag), Some(sym)) = (&s.tag, symbols.get(&s.symbol)) else {
                    continue;
                };
                let a = Appearance {
                    page_id: page.id.clone(),
                    page_index,
                    page_number: page.number.clone(),
                    column: project.column_of(page, s.at.x),
                    row: page.size.row_of(s.at.y),
                    pins: sym.pins.iter().map(|p| p.name.clone()).collect(),
                    item: s.id.clone(),
                };
                match sym.role {
                    SymbolRole::Main => x.mains.entry(tag.clone()).or_default().push(a),
                    SymbolRole::Standalone => x.standalones.entry(tag.clone()).or_default().push(a),
                    // A contact repeated on an overview page (line diagram) is not listed
                    // under its coil again: the schematic page draws it in detail (#1076).
                    SymbolRole::Auxiliary if !page.overview => x.auxes.entry(tag.clone()).or_default().push(a),
                    SymbolRole::Interruption if page.overview => {
                        x.overview_links.entry(tag.clone()).or_default().push(a)
                    }
                    SymbolRole::Interruption => x.links.entry(tag.clone()).or_default().push(a),
                    _ => {}
                }
            }
        }
        // Every list reads in page order, then by column and row within a page, not in the
        // order the symbols were placed (#1331).
        for list in x
            .auxes
            .values_mut()
            .chain(x.links.values_mut())
            .chain(x.overview_links.values_mut())
        {
            list.sort_by_key(Appearance::position);
        }
        // A contact points to its coil's first drawing: the detailed one on a schematic page,
        // not a repeat on an overview page (line diagram) that may come first in page order.
        let overview: BTreeSet<&str> = project
            .pages
            .iter()
            .filter(|p| p.overview)
            .map(|p| p.id.as_str())
            .collect();
        for list in x.mains.values_mut() {
            list.sort_by_key(|a| (overview.contains(a.page_id.as_str()), a.position()));
        }
        // The same for a breaker: its contacts point to its schematic drawing (#1467).
        for list in x.standalones.values_mut() {
            list.sort_by_key(|a| overview.contains(a.page_id.as_str()));
        }
        x
    }
}

fn tuple(p: Point) -> (f64, f64) {
    (p.x, p.y)
}

pub(crate) fn draw_shape(pen: &mut Pen, s: &Shape) {
    match s {
        Shape::Line { a, b } => pen.line(tuple(*a), tuple(*b)),
        Shape::Polyline { points, closed, filled } => {
            let pts: Vec<(f64, f64)> = points.iter().map(|p| tuple(*p)).collect();
            if *filled {
                pen.polygon_filled(&pts);
            } else {
                pen.polyline(&pts, *closed);
            }
        }
        Shape::Mask { points, .. } => {
            let pts: Vec<(f64, f64)> = points.iter().map(|p| tuple(*p)).collect();
            pen.mask(&pts);
        }
        // A picture needs its file: `draw_page` places the pictures among a page's graphics.
        Shape::Picture { .. } => {}
        Shape::Rect { min, max } => pen.rect(tuple(*min), tuple(*max)),
        Shape::Circle { center, radius, filled } => pen.circle(tuple(*center), *radius, *filled),
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => pen.arc(tuple(*center), *radius, *start, *end, false),
        Shape::Text {
            at,
            text,
            height,
            align,
            angle,
        } => {
            let a = match align {
                Align::Left => 0,
                Align::Center => 1,
                Align::Right => 2,
            };
            pen.text_at_angle(tuple(*at), *height, a, *angle, text);
        }
        Shape::Dimension { .. } => {
            for part in s.dimension_parts().unwrap_or_default() {
                draw_shape(pen, &part);
            }
        }
    }
}

/// How a frame mark is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// Heavy outline.
    Thick,
    /// Normal lines and values.
    Thin,
    /// Small grey field labels.
    Label,
}

/// One line or text of the page frame and title block.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameMark {
    pub shape: Shape,
    pub ink: Ink,
}

/// The page frame: border, numbered column strip and title block, filled from the project's
/// title-block fields. The editor and the PDF both draw this list, so they always match.
/// `date` is shown when the project has no `date` field of its own.
/// The text height for `t` so it is at most `room` millimetres wide: `height` when it fits,
/// smaller when it does not. Long texts are drawn smaller so they stay inside their box; text is
/// never wrapped.
fn fit_height(t: &str, height: f64, room: f64) -> f64 {
    let w = text_width_mm(t, height);
    if w > room && room > 0.0 {
        height * room / w
    } else {
        height
    }
}

use wc_core::template::{self, PAD};

/// Collinear segments `(at, from, to)` with overlapping or touching pieces joined, sorted by
/// `at` then `from`.
fn merge_segments(mut segs: Vec<(f64, f64, f64)>) -> Vec<(f64, f64, f64)> {
    const EPS: f64 = 1e-6;
    for s in &mut segs {
        if s.1 > s.2 {
            (s.1, s.2) = (s.2, s.1);
        }
    }
    segs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for s in segs {
        if let Some(last) = out.last_mut()
            && (last.0 - s.0).abs() < EPS
            && s.1 <= last.2 + EPS
        {
            last.2 = last.2.max(s.2);
        } else {
            out.push(s);
        }
    }
    out
}

/// The value of title-block field `key` on sheet `index` of `total`: the page's own fields
/// (its revision, date, ...) win over the project's, and a blank date is `date`.
fn title_value(project: &Project, page: &Page, index: usize, total: usize, date: &str, key: &str) -> String {
    match key {
        template::PROJECT_NAME => project.meta.name.clone(),
        template::PAGE_TITLE => page.title.clone(),
        template::PAGE_NUMBER => page.number.clone(),
        template::SHEET => format!("{} / {}", index + 1, total),
        "date" if page.title_field(&project.meta, "date").trim().is_empty() => date.to_owned(),
        k => page.title_field(&project.meta, k).to_owned(),
    }
}

pub fn frame_marks(project: &Project, page: &Page, index: usize, total: usize, date: &str) -> Vec<FrameMark> {
    let (w, h) = page.size.mm();
    let (x0, y0, x1, y1) = (MARGIN, MARGIN, w - MARGIN, h - MARGIN);
    let mut out = Vec::new();
    let line = |a: (f64, f64), b: (f64, f64), ink: Ink, out: &mut Vec<FrameMark>| {
        out.push(FrameMark {
            shape: Shape::Line {
                a: Point::new(a.0, a.1),
                b: Point::new(b.0, b.1),
            },
            ink,
        });
    };
    let text = |at: (f64, f64), height: f64, align: Align, t: &str, ink: Ink, out: &mut Vec<FrameMark>| {
        if !t.is_empty() {
            out.push(FrameMark {
                shape: Shape::Text {
                    at: Point::new(at.0, at.1),
                    text: t.to_owned(),
                    height,
                    align,
                    angle: 0.0,
                },
                ink,
            });
        }
    };
    out.push(FrameMark {
        shape: Shape::Rect {
            min: Point::new(x0, y0),
            max: Point::new(x1, y1),
        },
        ink: Ink::Thick,
    });
    // Column strip along the top.
    line((x0, y0 + HEADER), (x1, y0 + HEADER), Ink::Thin, &mut out);
    let template = project.template_for(page);
    let columns = template.column_count();
    let col_w = (x1 - x0) / columns as f64;
    for c in 0..columns {
        let cx = x0 + col_w * c as f64;
        if c > 0 {
            line((cx, y0), (cx, y0 + HEADER), Ink::Thin, &mut out);
        }
        text(
            (cx + col_w / 2.0, y0 + HEADER - 1.8),
            2.5,
            Align::Center,
            &(c + 1).to_string(),
            Ink::Thin,
            &mut out,
        );
    }
    // Row letters down both sides, in the margin outside the frame, so nothing inside moves.
    let rows = page.size.frame_rows();
    let row_h = (y1 - y0) / rows as f64;
    for r in 0..rows {
        let ry = y0 + row_h * r as f64;
        if r > 0 {
            line((x0 - 3.0, ry), (x0, ry), Ink::Thin, &mut out);
            line((x1, ry), (x1 + 3.0, ry), Ink::Thin, &mut out);
        }
        let letter = wc_core::project::row_letter(r + 1).to_string();
        let cy = ry + row_h / 2.0 + 0.9;
        text(
            (x0 - MARGIN / 2.0, cy),
            2.5,
            Align::Center,
            &letter,
            Ink::Thin,
            &mut out,
        );
        text(
            (x1 + MARGIN / 2.0, cy),
            2.5,
            Align::Center,
            &letter,
            Ink::Thin,
            &mut out,
        );
    }
    // Title block: a full-width band at the bottom, divided into the template's boxes.
    let band = template.band_height();
    let ty = y1 - band;
    line((x0, ty), (x1, ty), Ink::Thick, &mut out);
    let boxes = template.boxes_on(x0, x1, band);
    // Box sides, less those on the band's outline, with overlapping pieces drawn once.
    let mut across: Vec<(f64, f64, f64)> = Vec::new();
    let mut down: Vec<(f64, f64, f64)> = Vec::new();
    for (_, (l, t, r, b)) in &boxes {
        for y in [*t, *b] {
            if y > 1e-6 && y < band - 1e-6 {
                across.push((ty + y, *l, *r));
            }
        }
        for x in [*l, *r] {
            if x > x0 + 1e-6 && x < x1 - 1e-6 {
                down.push((x, ty + t, ty + b));
            }
        }
    }
    for (x, a, b) in merge_segments(down) {
        line((x, a), (x, b), Ink::Thin, &mut out);
    }
    for (y, a, b) in merge_segments(across) {
        line((a, y), (b, y), Ink::Thin, &mut out);
    }
    let value = |key: &str| title_value(project, page, index, total, date, key);
    for (b, (l, t, r, bottom)) in &boxes {
        let top = ty + t;
        let bottom = ty + bottom;
        // A box shorter than its layout (a low band) has the whole layout squeezed into it:
        // every baseline and text height scaled alike, so texts keep apart as they are at full
        // height instead of piling up on the box's foot.
        let deepest = b
            .texts
            .iter()
            .map(|bt| bt.y)
            .chain(b.logo.then_some(LOGO_BASELINE))
            .fold(LABEL_BASELINE, f64::max);
        let squeeze = ((bottom - top - BELOW_BASELINE) / deepest).clamp(0.0, 1.0);
        // Labels and values never reach past their box: they shrink to fit, and a box too narrow
        // for any text shows none.
        let label_room = r - l - 2.0 * PAD;
        if label_room > 0.0
            && let Some((y, h)) = fit_in_box(
                top,
                bottom,
                top + LABEL_BASELINE * squeeze,
                fit_height(&b.label, 1.8, label_room) * squeeze,
            )
        {
            text((l + PAD, y), h, Align::Left, &b.label, Ink::Label, &mut out);
        }
        // Each value is shrunk to the width of its box (less padding), so a long one never runs
        // into the next box or over the frame.
        for bt in &b.texts {
            let shown: Vec<String> = bt.values.iter().map(|k| value(k)).filter(|v| !v.is_empty()).collect();
            let shown = shown.join("  \u{b7}  ");
            let (x, room) = match bt.align {
                Align::Left => (l + bt.inset, r - l - bt.inset - PAD),
                Align::Right => (r - bt.inset, r - l - bt.inset - PAD),
                Align::Center => ((l + r) / 2.0, r - l - 2.0 * PAD),
            };
            if room <= 0.0 {
                continue;
            }
            let Some((y, h)) = fit_in_box(
                top,
                bottom,
                top + bt.y * squeeze,
                fit_height(&shown, bt.size, room) * squeeze,
            ) else {
                continue;
            };
            text((x, y), h, bt.align, &shown, Ink::Thin, &mut out);
        }
        // The project's logo takes a logo box when it has one (see `title_logo_box`).
        if b.logo
            && project.meta.logo.is_none()
            && let Some((y, h)) = fit_in_box(
                top,
                bottom,
                top + LOGO_BASELINE * squeeze,
                fit_height("WiringCraft", 2.0, r - l - 2.0 * PAD) * squeeze,
            )
        {
            text(((l + r) / 2.0, y), h, Align::Center, "WiringCraft", Ink::Thin, &mut out);
        }
    }
    if page.cover {
        cover_marks(project, (x0, y0 + HEADER, x1, ty), date, &mut out);
    }
    out
}

/// Room kept between a title-block text's baseline and the bottom of its box, for descenders.
const BELOW_BASELINE: f64 = 0.8;
/// A title-block box's label baseline, below the box's top.
const LABEL_BASELINE: f64 = 3.0;
/// The baseline of "WiringCraft" in a logo box of a project without a logo, below its top.
const LOGO_BASELINE: f64 = 9.5;

/// Where text of height `h` with its baseline at `y` goes in a title-block box from `top` to
/// `bottom`: moved up to stay inside it, and shrunk when the box is too short for it.
/// `None` when no text fits.
fn fit_in_box(top: f64, bottom: f64, y: f64, h: f64) -> Option<(f64, f64)> {
    let y = y.min(bottom - BELOW_BASELINE);
    let h = h.min(y - top);
    (h > 0.5).then_some((y, h))
}

/// The title block's logo box on `page` (top-left and bottom-right, in millimetres): the
/// page template's first logo box, less 1 mm all round, where pages without a logo show
/// "WiringCraft". `None` when the template has no logo box.
pub fn title_logo_box(project: &Project, page: &Page) -> Option<(Point, Point)> {
    title_logo_boxes(project, page).into_iter().next()
}

/// Every logo box of the page template on `page`, as [`title_logo_box`], in template order.
pub fn title_logo_boxes(project: &Project, page: &Page) -> Vec<(Point, Point)> {
    let (w, h) = page.size.mm();
    let (x0, x1, y1) = (MARGIN, w - MARGIN, h - MARGIN);
    let template = project.template_for(page);
    let band = template.band_height();
    let ty = y1 - band;
    template
        .boxes_on(x0, x1, band)
        .into_iter()
        .filter(|(b, _)| b.logo)
        .map(|(_, (l, t, r, b))| {
            // 1 mm of padding, less in a box narrowed below 4 mm, so the logo keeps an area.
            let (ix, iy) = (((r - l) / 4.0).min(1.0), ((b - t) / 4.0).min(1.0));
            (Point::new(l + ix, ty + t + iy), Point::new(r - ix, ty + b - iy))
        })
        .filter(|(a, b)| a.x < b.x && a.y < b.y)
        .collect()
}

/// Where the cover page shows the logo until the user moves it: centred above the project's
/// name.
pub fn cover_logo_default(project: &Project, page: &Page) -> (Point, Point) {
    let (w, h) = page.size.mm();
    let band = project.template_for(page).band_height();
    let (x0, y0, x1, ty) = (MARGIN, MARGIN + HEADER, w - MARGIN, h - MARGIN - band);
    let cx = (x0 + x1) / 2.0;
    let name_y = cover_name_y(cover_rows(project, "").len(), default_cover_logo(project), y0, ty);
    let top = y0 + COVER_LOGO_TOP;
    let bottom = (name_y - COVER_LOGO_TO_NAME).max(top + COVER_LOGO_MIN);
    let half = 45.0_f64.min((x1 - x0) / 2.0 - 5.0);
    (Point::new(cx - half, top), Point::new(cx + half, bottom))
}

/// The logo's box on the cover page: where the user put it, or its default place. `None`
/// when `page` is not the cover or the project has no logo.
pub fn cover_logo_box(project: &Project, page: &Page) -> Option<(Point, Point)> {
    let logo = project.meta.logo.as_ref()?;
    if !page.cover {
        return None;
    }
    Some(match placed_cover_box(logo) {
        Some((a, b)) => (
            Point::new(a.x.min(b.x), a.y.min(b.y)),
            Point::new(a.x.max(b.x), a.y.max(b.y)),
        ),
        None => cover_logo_default(project, page),
    })
}

/// The cover box the user put the logo in, unless a corner is not a number (`nan` or `inf`
/// typed into `project.toml`): such a box is drawn nowhere, so the logo takes its default place
/// instead of writing `NaN` into the page (#1183).
fn placed_cover_box(logo: &wc_core::Logo) -> Option<(Point, Point)> {
    logo.cover
        .filter(|(a, b)| [a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()))
}

/// Every box the project's logo is drawn in on `page`: the title block's, and on the cover
/// page also its place there. Empty when the project has no logo. The picture is fitted into
/// each box keeping its proportions ([`fit_picture`]).
pub fn logo_boxes(project: &Project, page: &Page) -> Vec<(Point, Point)> {
    if project.meta.logo.is_none() {
        return Vec::new();
    }
    let mut out = title_logo_boxes(project, page);
    out.extend(cover_logo_box(project, page));
    out
}

/// The largest rectangle with the picture's proportions (`width` by `height` pixels) centred
/// in the box `min`..`max`.
pub fn fit_picture((min, max): (Point, Point), (width, height): (u32, u32)) -> (Point, Point) {
    let (bw, bh) = (max.x - min.x, max.y - min.y);
    if width == 0 || height == 0 || bw <= 0.0 || bh <= 0.0 {
        return (min, max);
    }
    let scale = (bw / f64::from(width)).min(bh / f64::from(height));
    let (w, h) = (f64::from(width) * scale, f64::from(height) * scale);
    let (x, y) = (min.x + (bw - w) / 2.0, min.y + (bh - h) / 2.0);
    (Point::new(x, y), Point::new(x + w, y + h))
}

/// From the top of the cover's drawing area to its default logo box.
const COVER_LOGO_TOP: f64 = 4.0;
/// The smallest height of the cover's default logo box.
const COVER_LOGO_MIN: f64 = 5.0;
/// From the bottom of the cover's default logo box to the project name's baseline.
const COVER_LOGO_TO_NAME: f64 = 10.0;
/// The smallest height a row of the cover's field table gets; below it, rows are left out.
const COVER_MIN_ROW: f64 = 4.0;
/// The room under the cover's table, above the title block.
const COVER_TABLE_GAP: f64 = 8.0;
/// From the project's name to the top of the cover's table: the description sits between.
const COVER_NAME_TO_TABLE: f64 = 18.0;

/// Where the project's name stands on a cover whose drawing area runs from `y0` to `y1` and
/// lists `rows` fields: a fifth of the way down, or higher on a short sheet so the table has
/// room for its rows, but never closer to the top than the name's height, or, with a `logo`,
/// than the smallest default logo box above it (see [`cover_logo_default`]).
fn cover_name_y(rows: usize, logo: bool, y0: f64, y1: f64) -> f64 {
    let ideal = y0 + (y1 - y0) * 0.2;
    let needed = rows as f64 * COVER_MIN_ROW + COVER_TABLE_GAP + COVER_NAME_TO_TABLE;
    let highest = y0
        + if logo {
            COVER_LOGO_TOP + COVER_LOGO_MIN + COVER_LOGO_TO_NAME
        } else {
            10.0
        };
    ideal.min(y1 - needed).max(highest)
}

/// Whether the cover shows the project's logo in its default place, above the name: only then
/// does the name leave room for it.
fn default_cover_logo(project: &Project) -> bool {
    project
        .meta
        .logo
        .as_ref()
        .is_some_and(|l| placed_cover_box(l).is_none())
}

/// How many rows of the cover's field table fit on a cover whose drawing area runs from `y0`
/// to `y1` and lists `rows` fields, at no less than [`COVER_MIN_ROW`] each.
fn cover_fits(rows: usize, logo: bool, y0: f64, y1: f64) -> usize {
    let room = y1 - COVER_TABLE_GAP - cover_name_y(rows, logo, y0, y1) - COVER_NAME_TO_TABLE;
    (room / COVER_MIN_ROW).floor().max(0.0) as usize
}

/// The rows of the cover's field table, label and value. Standard fields are listed even
/// when empty, so the cover reads as a form; other fields are listed when they have a value.
/// An empty date shows `date`.
fn cover_rows<'a>(project: &'a Project, date: &'a str) -> Vec<(&'a str, &'a str)> {
    let tb = &project.meta.title_block;
    let mut rows: Vec<(&str, &str)> = wc_core::project::TITLE_FIELDS
        .iter()
        .filter(|(k, _)| *k != "description")
        .map(|(k, label)| {
            let v = tb.get(*k).map(String::as_str).unwrap_or("");
            let v = if *k == "date" && v.trim().is_empty() { date } else { v };
            (*label, v)
        })
        .collect();
    for (k, v) in tb {
        if !wc_core::project::TITLE_FIELDS.iter().any(|(f, _)| f == k) && !v.trim().is_empty() {
            rows.push((k.as_str(), v.as_str()));
        }
    }
    rows
}

/// The cover page's content inside the drawing area `(x0, y0, x1, y1)`: the project's name
/// large, its description under it, and a table of the project fields. Every value comes from
/// the project, so it always matches the title blocks. Standard fields are listed even when
/// empty, so the cover reads as a form; other fields are listed when they have a value.
fn cover_marks(project: &Project, (x0, y0, x1, y1): (f64, f64, f64, f64), date: &str, out: &mut Vec<FrameMark>) {
    let tb = &project.meta.title_block;
    let cx = (x0 + x1) / 2.0;
    let push_text = |at: (f64, f64), height: f64, align: Align, t: &str, ink: Ink, out: &mut Vec<FrameMark>| {
        if !t.trim().is_empty() {
            out.push(FrameMark {
                shape: Shape::Text {
                    at: Point::new(at.0, at.1),
                    text: t.to_owned(),
                    height,
                    align,
                    angle: 0.0,
                },
                ink,
            });
        }
    };
    let fit = |t: &str, height: f64| fit_height(t, height, x1 - x0 - 10.0);
    let mut rows = cover_rows(project, date);
    let logo = default_cover_logo(project);
    let name_y = cover_name_y(rows.len(), logo, y0, y1);
    let name = &project.meta.name;
    push_text((cx, name_y), fit(name, 9.0), Align::Center, name, Ink::Thin, out);
    // On a sheet too short for it, the description is left out rather than drawn into the
    // title block.
    let desc = tb.get("description").map(String::as_str).unwrap_or("");
    if name_y + 9.0 + BELOW_BASELINE <= y1 {
        push_text((cx, name_y + 9.0), fit(desc, 4.0), Align::Center, desc, Ink::Thin, out);
    }

    // The table fits under the description; rows shrink on small sheets. When they would be
    // too small to read, empty fields are left out first, then the last filled-in ones, with a
    // row that says how many filled-in fields are not shown (empty ones have nothing to show).
    // When not even that row fits, the export warns (see `draw_page`).
    let top = name_y + COVER_NAME_TO_TABLE;
    let room = y1 - COVER_TABLE_GAP - top;
    let fits = cover_fits(rows.len(), logo, y0, y1);
    if rows.len() > fits {
        rows.retain(|(_, v)| !v.trim().is_empty());
    }
    let more;
    if rows.len() > fits {
        let shown = fits.saturating_sub(1);
        more = format!("{} more", rows.len() - shown);
        rows.truncate(shown);
        if fits > 0 {
            rows.push(("...", more.as_str()));
        }
    }
    if rows.is_empty() {
        return;
    }
    let row_h = (room / rows.len() as f64).min(8.0);
    let (tx0, tx1) = (
        cx - 90.0_f64.min((x1 - x0) / 2.0 - 5.0),
        cx + 90.0_f64.min((x1 - x0) / 2.0 - 5.0),
    );
    let split = tx0 + (tx1 - tx0) * 0.35;
    let rule = |y: f64, ink: Ink, out: &mut Vec<FrameMark>| {
        out.push(FrameMark {
            shape: Shape::Line {
                a: Point::new(tx0, y),
                b: Point::new(tx1, y),
            },
            ink,
        });
    };
    rule(top, Ink::Thick, out);
    let size = (row_h * 0.4).min(3.5);
    for (i, (label, value)) in rows.iter().enumerate() {
        let ry = top + row_h * i as f64;
        let base = ry + row_h / 2.0 + size * 0.35;
        let label_h = fit_height(label, size * 0.8, split - tx0 - 3.0);
        push_text((tx0 + 1.5, base), label_h, Align::Left, label, Ink::Label, out);
        let value_h = fit_height(value, size, tx1 - split - 3.0);
        push_text((split + 1.5, base), value_h, Align::Left, value, Ink::Thin, out);
        rule(ry + row_h, Ink::Thin, out);
    }
}

pub(crate) fn frame(pen: &mut Pen, project: &Project, page: &Page, index: usize, total: usize, date: &str) {
    for m in frame_marks(project, page, index, total, date) {
        match m.ink {
            Ink::Thick => {
                pen.colour(0.0, 0.0, 0.0);
                pen.width(0.5);
            }
            Ink::Thin => {
                pen.colour(0.0, 0.0, 0.0);
                pen.width(0.25);
            }
            Ink::Label => pen.colour(0.45, 0.45, 0.45),
        }
        draw_shape(pen, &m.shape);
    }
    pen.colour(0.0, 0.0, 0.0);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_page(
    project: &Project,
    page: &Page,
    index: usize,
    total: usize,
    symbols: &BTreeMap<String, Symbol>,
    xref: &CrossRefs,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Drawn {
    let (_, h) = page.size.mm();
    let mut pen = Pen::new(h);
    let mut links = Vec::new();
    pen.ops.push_str("1 J 1 j\n");
    pen.colour(0.0, 0.0, 0.0);
    frame(&mut pen, project, page, index, total, &options.date);
    if page.cover {
        let rows = cover_rows(project, &options.date);
        let band = project.template_for(page).band_height();
        if rows.iter().any(|(_, v)| !v.trim().is_empty())
            && cover_fits(
                rows.len(),
                default_cover_logo(project),
                MARGIN + HEADER,
                h - MARGIN - band,
            ) == 0
        {
            warnings.push(format!(
                "page {}: the cover page is too short to list the project fields",
                page.number
            ));
        }
    }

    // Free graphics: texts, lines and rectangles drawn on the sheet, and imported drawings.
    pen.colour(0.0, 0.0, 0.0);
    pen.width(0.25);
    // Graphics from the first mask over the symbols on are drawn after the symbols (#2101).
    let split = wc_core::geom::over_symbols_from(&page.graphics);
    let (under, over) = page.graphics.split_at(split);
    // Each picture file is decoded once per page, however often the page shows it.
    let mut decoded: BTreeMap<String, Option<std::sync::Arc<crate::writer::PageImage>>> = BTreeMap::new();
    let mut draw_graphics = |pen: &mut Pen, graphics: &[Shape], warnings: &mut Vec<String>| {
        if graphics.is_empty() {
            return;
        }
        // Each pass in the drawings' ink, as the symbols between them change it.
        pen.colour(0.0, 0.0, 0.0);
        pen.width(0.25);
        pen.begin_layer(Layer::Drawings);
        for g in graphics {
            let Shape::Picture { min, max, file } = g else {
                draw_shape(pen, g);
                continue;
            };
            let img = decoded.entry(file.clone()).or_insert_with(|| {
                let found = match options.underlays.get(file) {
                    Some(bytes) => crate::picture::decode(bytes).map_err(|why| format!("picture {file}: {why}")),
                    None => Err(match options.unreadable.get(file) {
                        Some(why) => format!("picture {file} cannot be read: {why}"),
                        None => format!("picture {file} is missing"),
                    }),
                };
                found
                    .map_err(|w| warnings.push(format!("page {}: {w}", page.number)))
                    .ok()
                    .map(std::sync::Arc::new)
            });
            if let Some(img) = img {
                let (a, b) = (tuple(*min), tuple(*max));
                pen.picture(
                    file,
                    img.clone(),
                    (a.0.min(b.0), a.1.min(b.1)),
                    (a.0.max(b.0), a.1.max(b.1)),
                );
            }
        }
        pen.end_layer();
    };
    draw_graphics(&mut pen, under, warnings);

    // Revision clouds and the revision table.
    if !page.clouds.is_empty() || page.revision_table.is_some() {
        pen.begin_layer(Layer::Drawings);
        for c in &page.clouds {
            for s in c.shapes() {
                draw_shape(&mut pen, &s);
            }
        }
        if let Some(at) = page.revision_table {
            for s in wc_core::revision::table_shapes(&project.meta.revisions, at) {
                draw_shape(&mut pen, &s);
            }
        }
        pen.end_layer();
    }
    // Each cloud problem is warned about once per page, with how many clouds share it.
    let flat = page.clouds.iter().filter(|c| !c.is_valid()).count();
    match flat {
        0 => {}
        1 => warnings.push(format!("page {}: a revision cloud has no area", page.number)),
        n => warnings.push(format!("page {}: {n} revision clouds have no area", page.number)),
    }
    let mut unlisted: BTreeMap<&str, usize> = BTreeMap::new();
    let mut unprintable: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &page.clouds {
        if project.cloud_revision(&c.revision).is_none() {
            *unlisted.entry(c.revision.as_str()).or_insert(0) += 1;
        } else if !wc_core::revision::letter_prints(&c.revision) {
            *unprintable.entry(c.revision.as_str()).or_insert(0) += 1;
        }
    }
    for (letter, n) in unlisted {
        warnings.push(if n > 1 {
            format!(
                "page {}: {n} clouds carry revision {letter}, which the project does not list",
                page.number
            )
        } else {
            format!(
                "page {}: a cloud carries revision {letter}, which the project does not list",
                page.number
            )
        });
    }
    for (letter, n) in unprintable {
        let on = if n > 1 {
            format!("on {n} clouds")
        } else {
            "on a cloud".to_owned()
        };
        warnings.push(format!(
            "page {}: the PDF cannot print revision {letter} {on}; it can read like another letter",
            page.number
        ));
    }
    if page.revision_table.is_some() {
        for letter in project.unprintable_revisions() {
            warnings.push(format!(
                "page {}: the PDF cannot print revision {letter} in the revision table; it can read like another letter",
                page.number
            ));
        }
    }

    // Wires under symbols.
    pen.colour(0.0, 0.0, 0.0);
    pen.width(0.35);
    let mut polylines: Vec<Vec<(f64, f64)>> = Vec::new();
    for w in &page.wires {
        let resolve = |e: &Endpoint| -> Option<Point> {
            match e {
                Endpoint::Point { at } => Some(*at),
                Endpoint::Pin { item, pin } => {
                    let placed = page.symbol(item)?;
                    pin_position(placed, symbols.get(&placed.symbol)?, pin)
                }
            }
        };
        let (Some(a), Some(b)) = (resolve(&w.from), resolve(&w.to)) else {
            warnings.push(format!(
                "page {}: wire {} has an end on a missing symbol or pin",
                page.number, w.id
            ));
            continue;
        };
        let mut pts = vec![tuple(a)];
        pts.extend(w.via.iter().map(|p| tuple(*p)));
        pts.push(tuple(b));
        pen.polyline(&pts, false);
        if options.wire_labels {
            let core = w.cable.as_ref().map(|c| {
                if c.core.is_empty() {
                    c.cable.to_string()
                } else {
                    format!("{}:{}", c.cable, c.core)
                }
            });
            let label: Vec<&str> = [w.number.as_deref(), w.potential.as_deref(), core.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            if !label.is_empty() {
                // Left of a vertical first segment, above a horizontal one; pin numbers sit on the right.
                let (p, q) = (pts[0], pts[1]);
                let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                pen.begin_layer(Layer::WireLabels);
                if (p.0 - q.0).abs() < (p.1 - q.1).abs() {
                    pen.text((mid.0 - 1.0, mid.1 + 0.8), 2.0, 2, &label.join(" "));
                } else {
                    pen.text((mid.0, mid.1 - 1.0), 2.0, 1, &label.join(" "));
                }
                pen.end_layer();
            }
        }
        polylines.push(pts);
    }
    for (x, y) in junctions(&polylines) {
        pen.circle((x, y), 0.6, true);
    }

    // Jumpers: a bar through the jumpered terminals on this page, in strip order, with a dot
    // on each, as the editor draws them.
    if !project.meta.jumpers.is_empty() {
        let numbers = wc_core::project::terminal_numbers(project, |id| symbols.get(id).map(|s| s.role));
        pen.width(0.6);
        for j in &project.meta.jumpers {
            let at: Vec<(f64, f64)> = jumper_points(page, symbols, &numbers, j)
                .into_iter()
                .map(tuple)
                .collect();
            if at.len() < 2 {
                continue;
            }
            pen.polyline(&at, false);
            for p in at {
                pen.circle(p, 0.9, true);
            }
        }
    }

    // Symbols. A symbol missing from the library copy is warned about once per page, with
    // how many placements it has there, however often it is placed.
    pen.width(0.3);
    let mut missing: BTreeMap<&str, usize> = BTreeMap::new();
    for s in &page.symbols {
        let Some(sym) = symbols.get(&s.symbol) else {
            *missing.entry(s.symbol.as_str()).or_insert(0) += 1;
            pen.colour(0.85, 0.1, 0.1);
            pen.rect((s.at.x - 4.0, s.at.y - 4.0), (s.at.x + 4.0, s.at.y + 4.0));
            pen.text((s.at.x, s.at.y + 1.0), 2.5, 1, "?");
            pen.colour(0.0, 0.0, 0.0);
            continue;
        };
        for g in &sym.graphics {
            draw_shape(&mut pen, &g.placed(s.at, s.rotation, s.mirror));
        }
        let Some(tag) = &s.tag else { continue };
        // One aspect per line, centred on the tag position.
        let (align, lines) = tag_lines(s, sym, tag);
        let a = if align == Align::Left { 0 } else { 2 };
        for (at, l) in lines {
            pen.text(tuple(at), 2.5, a, &l);
        }
    }

    // The graphics from a mask a drawing puts over its symbols on (#2101): after the symbols
    // and their tags, so the mask hides them and what the drawing draws after it stays on top.
    draw_graphics(&mut pen, over, warnings);

    for (symbol, n) in missing {
        let placements = if n > 1 {
            format!(" ({n} placements)")
        } else {
            String::new()
        };
        warnings.push(format!(
            "page {}: symbol {symbol:?} is not in the project's library copy{placements}",
            page.number
        ));
    }

    // Cross-references, as links to the page they point at.
    pen.colour(0.1, 0.3, 0.7);
    let marks = xref_marks(page, symbols, xref, warnings);
    if !marks.is_empty() {
        pen.begin_layer(Layer::CrossReferences);
    }
    for m in marks {
        let a = match m.align {
            Align::Left => 0,
            Align::Center => 1,
            Align::Right => 2,
        };
        pen.text(tuple(m.at), XREF_HEIGHT, a, &m.text);
        let w = text_width_mm(&m.text, XREF_HEIGHT);
        let x0 = match m.align {
            Align::Left => m.at.x,
            Align::Center => m.at.x - w / 2.0,
            Align::Right => m.at.x - w,
        };
        links.push(Link {
            min: (x0, m.at.y - 2.0),
            max: (x0 + w, m.at.y + 0.5),
            target_page_id: m.target_page_id,
        });
    }
    pen.end_layer();
    pen.colour(0.0, 0.0, 0.0);
    Drawn {
        ops: pen.ops,
        links,
        prims: pen.prims,
        layers: pen.layers,
        underlay: None,
        pictures: pen.pictures,
    }
}

/// Where the jumper's bar passes on `page`: the terminal symbols of its terminals, in strip order.
/// Other symbols with a terminal's tag (a device drawn with it) are no bar end. The editor and
/// the page export both draw the bar through these points.
pub fn jumper_points(
    page: &Page,
    symbols: &BTreeMap<String, Symbol>,
    numbers: &wc_core::project::TerminalNumbers,
    j: &wc_core::project::Jumper,
) -> Vec<Point> {
    let mut at: Vec<(&str, Point)> = page
        .symbols
        .iter()
        .filter(|s| {
            symbols.get(&s.symbol).is_some_and(|y| y.role == SymbolRole::Terminal) && j.has(numbers, page, s, true)
        })
        .filter_map(|s| {
            let n = match numbers.get(&(page.id.clone(), s.id.clone())) {
                Some((_, n)) => n.as_str(),
                None => j.terminal_of(s.tag.as_ref()?)?,
            };
            Some((n, s.at))
        })
        .collect();
    let key = wc_core::project::natural_key;
    at.sort_by(|a, b| key(a.0).cmp(&key(b.0)).then_with(|| a.0.cmp(b.0)));
    at.into_iter().map(|(_, p)| p).collect()
}

/// Points where three or more wire branches meet: wire ends and bends count once per wire
/// touching them, and a point in the middle of another wire's segment counts twice (a T).
pub fn junctions(polylines: &[Vec<(f64, f64)>]) -> Vec<(f64, f64)> {
    const EPS: f64 = 0.01;
    let on_segment = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        if len2 < EPS * EPS {
            return false;
        }
        let t = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2;
        let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
        t > 0.0 && t < 1.0 && (cx - p.0).hypot(cy - p.1) < EPS
    };
    let same = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < EPS && (a.1 - b.1).abs() < EPS;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for pl in polylines {
        for v in pl {
            if out.iter().any(|o| same(*o, *v)) {
                continue;
            }
            let mut degree = 0;
            for other in polylines {
                let n = other.len();
                for (i, q) in other.iter().enumerate() {
                    if same(*q, *v) {
                        degree += if i == 0 || i + 1 == n { 1 } else { 2 };
                    }
                }
                for seg in other.windows(2) {
                    if on_segment(*v, seg[0], seg[1]) {
                        degree += 2;
                    }
                }
            }
            if degree >= 3 {
                out.push(*v);
            }
        }
    }
    out
}

const TABLE_TEXT: f64 = 2.2;
const ROW_H: f64 = 4.6;
const CELL_PAD: f64 = 1.5;

/// How many table rows fit on one report page of this size (below the heading and header row),
/// above a title block band `band` mm high.
pub fn rows_per_page(size: PageSize, band: f64) -> usize {
    (report_rows(size, band).floor() as usize).max(1)
}

/// How many table rows the sheet height leaves room for, before rounding down.
fn report_rows(size: PageSize, band: f64) -> f64 {
    let (_, h) = size.mm();
    let usable = h - 2.0 * MARGIN - HEADER - band - 14.0 - ROW_H;
    usable / ROW_H
}

/// The sheet report pages are printed on: `wanted` (the first schematic page's size) when it
/// has room for its title block and at least `lines` table lines, otherwise the smallest ISO
/// sheet that does (A3 when none does). A grouped table needs two (a heading and a row), and
/// one more for its header values.
pub fn report_size(wanted: PageSize, band: f64, lines: usize) -> PageSize {
    std::iter::once(wanted)
        .chain(PageSize::NAMED)
        .find(|s| report_rows(*s, band) >= lines.max(1) as f64)
        .unwrap_or(PageSize::A3)
}

/// Column widths for a table that must fit `avail` mm: natural widths, shrunk proportionally
/// when they do not fit.
fn column_widths(t: &wc_report::Table, avail: f64) -> Vec<f64> {
    let mut w: Vec<f64> = t
        .columns
        .iter()
        .map(|c| text_width_mm(c, TABLE_TEXT) + 2.0 * CELL_PAD)
        .collect();
    for r in &t.rows {
        for (i, c) in r.iter().enumerate() {
            if let Some(slot) = w.get_mut(i) {
                *slot = slot.max((text_width_mm(c, TABLE_TEXT) + 2.0 * CELL_PAD).min(avail * 0.6));
            }
        }
    }
    let total: f64 = w.iter().sum();
    if total > avail && total > 0.0 {
        w.iter_mut().for_each(|x| *x *= avail / total);
    } else if total > 0.0 {
        // Spread the spare room over the last column so the table spans the frame.
        if let Some(last) = w.last_mut() {
            *last += avail - total;
        }
    }
    w
}

/// Cut text to fit a width, marking the cut with "...".
fn fit(s: &str, width: f64) -> String {
    fit_at(s, width, TABLE_TEXT)
}

/// The text height (mm, 2.5 at most) at which the panel sheet's heat line `text` fits `width`
/// mm whole: text width grows with its height, so it is scaled down by how much it is too wide.
pub(crate) fn heat_size(text: &str, width: f64) -> f64 {
    let at = text_width_mm(text, 2.5);
    if at <= width || at <= 0.0 {
        2.5
    } else {
        2.5 * width / at
    }
}

/// `s` cut short with "..." so that, drawn `height` mm high, it is at most `width` mm wide.
pub(crate) fn fit_at(s: &str, width: f64, height: f64) -> String {
    if text_width_mm(s, height) <= width {
        return s.to_owned();
    }
    // The longest start of `s` that still fits with "..." after it. A longer start is never
    // narrower, so the cut point is found by halving: a few measures, not one per character.
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).skip(1).collect();
    let fits = |end: usize| {
        s.get(..end)
            .is_some_and(|start| text_width_mm(&format!("{start}..."), height) <= width)
    };
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if ends.get(mid - 1).is_some_and(|&end| fits(end)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let end = lo.checked_sub(1).and_then(|i| ends.get(i)).map_or(0, |&e| e);
    format!("{}...", s.get(..end).unwrap_or_default())
}

/// A sheet heading drawn 4 mm high, at most `width` mm wide: `title` cut short with "..." when
/// it is too long, followed by `counter` (such as " (2 / 3)"), which is always kept whole.
pub(crate) fn fit_heading(title: &str, counter: &str, width: f64) -> String {
    let room = width - text_width_mm(counter, 4.0);
    format!("{}{counter}", fit_at(title, room, 4.0))
}

/// One line of a report page's table: a row of the table, by its index, or the heading of a
/// group of rows ([`wc_report::Table::group`]) with its value, marked when it continues the
/// group from the page before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableLine {
    Row(usize),
    Group { value: String, continued: bool },
}

/// Whether report pages of `per_page` lines print `table`'s line of header values: only when
/// a row still fits under it.
pub fn prints_header(table: &wc_report::Table, per_page: usize) -> bool {
    !table.header.is_empty() && per_page >= 2
}

/// The lines of each report page of `table`, with `per_page` lines on a page: its rows, and a
/// heading above each group when it is grouped (again, marked as continued, at the top of a
/// page a group runs onto; never alone at the foot of a page). A line fewer for the line of
/// header values when the table prints it ([`prints_header`]). A page never holds more
/// than `per_page` lines: when it has no room for a heading and a row, the headings are left
/// out ([`report_size`] picks a sheet with room for them). An empty table has one empty page.
pub fn table_pages(table: &wc_report::Table, per_page: usize) -> Vec<Vec<TableLine>> {
    let cap = per_page
        .saturating_sub(usize::from(prints_header(table, per_page)))
        .max(1);
    let headings = table.group.is_some() && cap > 1;
    let mut pages: Vec<Vec<TableLine>> = vec![Vec::new()];
    let mut current: Option<&str> = None;
    for (n, row) in table.rows.iter().enumerate() {
        let value = table.group.and_then(|g| row.get(g)).map(String::as_str);
        // Rows of a blank group value the table prints bare get no heading.
        let bare = table.blank_group_bare && value.is_none_or(str::is_empty);
        let new_group = headings && value != current && !bare;
        // A heading never takes the last line of a page: its first row goes with it.
        let need = if new_group { 2 } else { 1 };
        if pages.last().is_some_and(|p| p.len() + need > cap) {
            pages.push(Vec::new());
        }
        let Some(page) = pages.last_mut() else { break };
        if new_group {
            page.push(TableLine::Group {
                value: value.unwrap_or_default().to_owned(),
                continued: false,
            });
            current = value;
        } else if page.is_empty() && headings && !bare {
            page.push(TableLine::Group {
                value: value.unwrap_or_default().to_owned(),
                continued: true,
            });
        }
        page.push(TableLine::Row(n));
    }
    pages
}

/// One report page: frame and title block like a schematic page, the report title, the header
/// values when the table has them, and the table `lines` ([`table_pages`]).
#[allow(clippy::too_many_arguments)]
pub fn draw_table_page(
    project: &Project,
    page: &Page,
    index: usize,
    total: usize,
    table: &wc_report::Table,
    lines: &[TableLine],
    part: (usize, usize),
    date: &str,
) -> Drawn {
    let (w, h) = page.size.mm();
    let mut pen = Pen::new(h);
    pen.ops.push_str("1 J 1 j\n");
    pen.colour(0.0, 0.0, 0.0);
    frame(&mut pen, project, page, index, total, date);
    let (x0, x1) = (MARGIN + 6.0, w - MARGIN - 6.0);
    let mut y = MARGIN + HEADER + 10.0;
    let counter = if part.1 > 1 {
        format!(" ({} / {})", part.0, part.1)
    } else {
        String::new()
    };
    pen.text((x0, y), 4.0, 0, &fit_heading(&table.title, &counter, x1 - x0));
    y += 4.0;
    if !table.header.is_empty() {
        // The title-block values the layout asks for, as on the page's title block.
        let fields: Vec<String> = table
            .header
            .iter()
            .map(|key| {
                let value = title_value(project, page, index, total, date, key);
                format!("{}: {value}", template::value_label(key))
            })
            .collect();
        pen.text(
            (x0, y + ROW_H - 1.4),
            TABLE_TEXT,
            0,
            &fit(&fields.join("    "), x1 - x0),
        );
        y += ROW_H;
    }
    // The group column is shown in the group headings, not in the rows.
    let shown: Vec<usize> = (0..table.columns.len()).filter(|i| Some(*i) != table.group).collect();
    let mut view = wc_report::Table {
        columns: shown.iter().map(|&i| table.columns[i].clone()).collect(),
        rows: table
            .rows
            .iter()
            .map(|r| shown.iter().map(|&i| r.get(i).cloned().unwrap_or_default()).collect())
            .collect(),
        ..wc_report::Table::default()
    };
    carry_cable_onto_page(table, &shown, lines, &mut view.rows);
    let widths = column_widths(&view, x1 - x0);
    // Header row on a grey band.
    pen.colour(0.88, 0.89, 0.91);
    pen.fill_rect((x0, y), (x1, y + ROW_H));
    pen.colour(0.0, 0.0, 0.0);
    let mut cx = x0;
    for (c, wdt) in view.columns.iter().zip(&widths) {
        pen.text(
            (cx + CELL_PAD, y + ROW_H - 1.4),
            TABLE_TEXT,
            0,
            &fit(c, wdt - 2.0 * CELL_PAD),
        );
        cx += wdt;
    }
    pen.width(0.35);
    pen.line((x0, y + ROW_H), (x1, y + ROW_H));
    y += ROW_H;
    pen.width(0.12);
    let mut links = Vec::new();
    let group_name = table
        .group
        .and_then(|g| table.columns.get(g))
        .cloned()
        .unwrap_or_default();
    for line in lines {
        let ri = match line {
            TableLine::Row(ri) => *ri,
            TableLine::Group { value, continued } => {
                pen.colour(0.95, 0.95, 0.96);
                pen.fill_rect((x0, y), (x1, y + ROW_H));
                pen.colour(0.0, 0.0, 0.0);
                let shown = if value.is_empty() { "(none)" } else { value.as_str() };
                let more = if *continued { " (continued)" } else { "" };
                pen.text(
                    (x0 + CELL_PAD, y + ROW_H - 1.4),
                    TABLE_TEXT,
                    0,
                    &fit(&format!("{group_name}: {shown}{more}"), x1 - x0 - 2.0 * CELL_PAD),
                );
                y += ROW_H;
                pen.colour(0.7, 0.7, 0.7);
                pen.line((x0, y), (x1, y));
                pen.colour(0.0, 0.0, 0.0);
                continue;
            }
        };
        let Some(r) = view.rows.get(ri) else { continue };
        // A row that describes a page jumps to it.
        if let Some(target) = table.row_pages.get(ri).filter(|id| !id.is_empty()) {
            links.push(Link {
                min: (x0, y),
                max: (x1, y + ROW_H),
                target_page_id: target.clone(),
            });
        }
        let mut cx = x0;
        for (c, wdt) in r.iter().zip(&widths) {
            pen.text(
                (cx + CELL_PAD, y + ROW_H - 1.4),
                TABLE_TEXT,
                0,
                &fit(c, wdt - 2.0 * CELL_PAD),
            );
            cx += wdt;
        }
        y += ROW_H;
        pen.colour(0.7, 0.7, 0.7);
        pen.line((x0, y), (x1, y));
        pen.colour(0.0, 0.0, 0.0);
    }
    if table.rows.is_empty() {
        pen.colour(0.45, 0.45, 0.45);
        pen.text((x0 + CELL_PAD, y + ROW_H - 1.4), TABLE_TEXT, 0, "Nothing to list.");
    }
    Drawn {
        ops: pen.ops,
        links,
        prims: pen.prims,
        layers: pen.layers,
        underlay: None,
        pictures: Vec::new(),
    }
}

/// The cable list names a cable, its type and description only on its first core's row
/// ([`wc_report::cable_list`]). When a cable's cores run onto this page, its first row names
/// the cable again, so the page can be read on its own. `shown` maps `rows`' columns to the
/// table's; other tables are left as they are.
fn carry_cable_onto_page(table: &wc_report::Table, shown: &[usize], lines: &[TableLine], rows: &mut [Vec<String>]) {
    let (Some(cable), Some(_)) = (table.column_of("Cable"), table.column_of("Core")) else {
        return;
    };
    let Some(first) = lines.iter().find_map(|l| match l {
        TableLine::Row(ri) => Some(*ri),
        TableLine::Group { .. } => None,
    }) else {
        return;
    };
    let cell = |r: usize, c: usize| table.rows.get(r).and_then(|row| row.get(c)).map_or("", String::as_str);
    if !cell(first, cable).is_empty() {
        return;
    }
    let Some(above) = (0..first).rev().find(|&r| !cell(r, cable).is_empty()) else {
        return;
    };
    for name in ["Cable", "Type", "Description"] {
        let Some(c) = table.column_of(name) else { continue };
        let Some(v) = shown.iter().position(|&i| i == c) else {
            continue;
        };
        if let Some(slot) = rows.get_mut(first).and_then(|r| r.get_mut(v))
            && slot.is_empty()
        {
            *slot = cell(above, c).to_owned();
        }
    }
}

/// Height of one channel row on a drawn PLC card sheet, in mm.
const CARD_ROW: f64 = 6.0;
/// Text height on a drawn PLC card sheet, in mm.
const CARD_TEXT: f64 = 2.5;
/// Where the channel rows start below the top of the drawing area, in mm (room for the heading).
const CARD_TOP: f64 = 22.0;
/// Width, in mm, of the page column of a drawn PLC card, right-aligned at its edge.
pub const CARD_PAGE: f64 = 12.0;

/// How many rows of a drawn PLC card fit on one sheet of `size` (at least one: use
/// [`card_size`] for a sheet with room for one).
pub fn card_rows_per_page(size: PageSize, band: f64) -> usize {
    (card_rows(size, band).floor() as usize).max(1)
}

/// How many rows of a drawn PLC card the sheet height leaves room for, before rounding down.
fn card_rows(size: PageSize, band: f64) -> f64 {
    let (_, h) = size.mm();
    (h - 2.0 * MARGIN - HEADER - band - CARD_TOP - 14.0) / CARD_ROW
}

/// The narrowest room, in mm, the device, description and connection columns of a drawn PLC
/// card need beside the card box and its terminal leads.
const CARD_MIN_ROOM: f64 = 100.0;

/// Where a drawn PLC card's point columns start and end on a sheet `w` mm wide: past the card
/// box and the lead to its terminal, up to the right margin.
fn card_point_columns(w: f64) -> (f64, f64) {
    let x0 = MARGIN + 6.0;
    (x0 + 58.0 + 18.0, w - MARGIN - 6.0)
}

/// Where the device, description, connection and page fields of a drawn PLC card start on a
/// sheet `w` mm wide; the page field is right-aligned at its position.
pub fn card_field_x(w: f64) -> [f64; 4] {
    let (lead, x1) = card_point_columns(w);
    let room = x1 - lead;
    [lead + 2.0, lead + room * 0.2, lead + room * 0.55, x1 - 2.0]
}

/// The sheet size for drawn PLC cards: `wanted` (the first schematic page's) when it has room
/// for the heading and a card row above the title block and is wide enough for the point
/// columns, else the smallest named size that is.
pub fn card_size(wanted: PageSize, band: f64) -> PageSize {
    std::iter::once(wanted)
        .chain(PageSize::NAMED)
        .find(|s| {
            let (lead, x1) = card_point_columns(s.mm().0);
            card_rows(*s, band) >= 1.0 && x1 - lead >= CARD_MIN_ROOM
        })
        .unwrap_or(PageSize::A3)
}

/// The rows of a drawn PLC card: each channel with the point drawn there (`None` for a spare),
/// a channel with several points on one row each.
pub fn card_rows_of(card: &wc_report::PlcCardSheet) -> Vec<(&wc_report::CardChannel, Option<&wc_report::CardPoint>)> {
    card.channels
        .iter()
        .flat_map(|ch| {
            let points: Vec<Option<&wc_report::CardPoint>> = if ch.points.is_empty() {
                vec![None]
            } else {
                ch.points.iter().map(Some).collect()
            };
            points.into_iter().map(move |p| (ch, p))
        })
        .collect()
}

/// A drawn PLC card overview sheet (#437): the card as a box with a terminal per channel, its
/// channel number and address inside, and the device, description, connection and page of the
/// point drawn there beside it. Rows `first..` that fit, part `part.0` of `part.1`; a row with a
/// drawn point links to its page.
#[allow(clippy::too_many_arguments)]
pub fn draw_card_page(
    project: &Project,
    page: &Page,
    index: usize,
    total: usize,
    card: &wc_report::PlcCardSheet,
    first: usize,
    part: (usize, usize),
    date: &str,
) -> Drawn {
    let (w, h) = page.size.mm();
    let mut pen = Pen::new(h);
    pen.ops.push_str("1 J 1 j\n");
    pen.colour(0.0, 0.0, 0.0);
    frame(&mut pen, project, page, index, total, date);
    let (x0, x1) = (MARGIN + 6.0, w - MARGIN - 6.0);
    let top = MARGIN + HEADER + 10.0;
    let counter = if part.1 > 1 {
        format!(" ({} / {})", part.0, part.1)
    } else {
        String::new()
    };
    let heading = fit_heading(&format!("PLC card {}", card.card), &counter, x1 - x0);
    pen.text((x0, top), 4.0, 0, &heading);
    let mut about = vec![];
    if !card.rack.is_empty() {
        about.push(format!("Rack {}", card.rack));
    }
    about.push(format!("slot {}", card.slot));
    if !card.kind.is_empty() && card.kind != card.card {
        about.push(card.kind.clone());
    }
    about.push(format!("{} channels", card.channels.len()));
    pen.colour(0.35, 0.35, 0.35);
    pen.text(
        (x0, top + 6.0),
        CARD_TEXT,
        0,
        &fit_at(&about.join(", "), x1 - x0, CARD_TEXT),
    );
    pen.colour(0.0, 0.0, 0.0);
    let rows = card_rows_of(card);
    let per = card_rows_per_page(page.size, project.meta.template.band_height());
    let shown: Vec<_> = rows.iter().skip(first).take(per).collect();
    // Column positions: the card box, the wire to the terminal, then the point's fields.
    let (bx0, bx1) = (x0 + 8.0, x0 + 58.0);
    let (lead, _) = card_point_columns(w);
    let [dev_x, desc_x, conn_x, page_x] = card_field_x(w);
    let y0 = top + CARD_TOP - CARD_ROW;
    // Column heads.
    pen.colour(0.35, 0.35, 0.35);
    for (x, align, text) in [
        (bx0 + 2.0, 0, "Channel"),
        (bx1 - 4.0, 2, "Address"),
        (dev_x, 0, "Device"),
        (desc_x, 0, "Description"),
        (conn_x, 0, "Connected to"),
        (page_x, 2, "Page"),
    ] {
        pen.text((x, y0 - 2.0), TABLE_TEXT, align, text);
    }
    pen.colour(0.0, 0.0, 0.0);
    let mut links = Vec::new();
    let mut last_channel = None;
    for (k, (ch, point)) in shown.iter().enumerate() {
        let y = y0 + CARD_ROW * k as f64;
        let mid = y + CARD_ROW / 2.0;
        let base = mid + CARD_TEXT / 2.0 - 0.3;
        // A channel with several points shows its number and terminal once.
        if last_channel != Some(ch.channel) {
            pen.text((bx0 + 2.0, base), CARD_TEXT, 0, &ch.channel.to_string());
            pen.text((bx1 - 4.0, base), CARD_TEXT, 2, &ch.address);
            pen.width(0.25);
            pen.circle((bx1, mid), 1.2, false);
            if k > 0 {
                pen.colour(0.75, 0.75, 0.75);
                pen.width(0.12);
                pen.line((bx0, y), (bx1, y));
                pen.colour(0.0, 0.0, 0.0);
            }
        }
        last_channel = Some(ch.channel);
        let Some(point) = point else {
            pen.colour(0.55, 0.55, 0.55);
            pen.text((dev_x, base), CARD_TEXT, 0, "spare");
            pen.colour(0.0, 0.0, 0.0);
            continue;
        };
        pen.width(0.25);
        pen.line((bx1 + 1.2, mid), (lead, mid));
        // Cut to fit at the height they are drawn at, so none runs into the next column.
        pen.text(
            (dev_x, base),
            CARD_TEXT,
            0,
            &fit_at(&point.device, desc_x - dev_x - 2.0, CARD_TEXT),
        );
        pen.text(
            (desc_x, base),
            CARD_TEXT,
            0,
            &fit_at(&point.description, conn_x - desc_x - 2.0, CARD_TEXT),
        );
        pen.text(
            (conn_x, base),
            CARD_TEXT,
            0,
            &fit_at(&point.connected, page_x - CARD_PAGE - 2.0 - conn_x, CARD_TEXT),
        );
        pen.text(
            (page_x, base),
            CARD_TEXT,
            2,
            &fit_at(&point.page_number, CARD_PAGE, CARD_TEXT),
        );
        if !point.page_id.is_empty() {
            links.push(Link {
                min: (lead, y),
                max: (x1, y + CARD_ROW),
                target_page_id: point.page_id.clone(),
            });
        }
    }
    // The card itself: a box around its channel rows on this sheet.
    let y1 = y0 + CARD_ROW * shown.len().max(1) as f64;
    pen.width(0.5);
    pen.rect((bx0, y0), (bx1, y1));
    if card.channels.is_empty() {
        pen.colour(0.45, 0.45, 0.45);
        pen.text((dev_x, y0 + CARD_ROW - 1.4), CARD_TEXT, 0, "No channels.");
    }
    Drawn {
        ops: pen.ops,
        links,
        prims: pen.prims,
        layers: pen.layers,
        underlay: None,
        pictures: Vec::new(),
    }
}

/// The room in mm a panel layout page keeps above the plate and at its right for the plate's
/// dimensions ([`plate_dimensions`]).
const PLATE_DIMENSION: f64 = 8.0;

/// A plate's size as a number of mm: whole when it is whole, else to 0.1 mm.
fn mm_text(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v)
    } else {
        format!("{v:.1}")
    }
}

/// The plate's width over its top edge and its height beside its right edge, drawn from the
/// plate's corners `min` and `max` on the sheet: extension lines, a dimension line with a tick
/// at each end, and the size in mm.
fn plate_dimensions(pen: &mut Pen, min: (f64, f64), max: (f64, f64), width: f64, height: f64) {
    const OFF: f64 = 4.0;
    const TICK: f64 = 1.2;
    const TEXT: f64 = 2.5;
    pen.colour(0.3, 0.3, 0.3);
    // Width: above the top edge.
    let y = min.1 - OFF;
    for x in [min.0, max.0] {
        pen.line((x, min.1 - 1.0), (x, y - 2.0));
        pen.line((x - TICK, y + TICK), (x + TICK, y - TICK));
    }
    pen.line((min.0, y), (max.0, y));
    pen.text(((min.0 + max.0) / 2.0, y - 1.0), TEXT, 1, &mm_text(width));
    // Height: beside the right edge, the text turned to read upwards.
    let x = max.0 + OFF;
    for y in [min.1, max.1] {
        pen.line((max.0 + 1.0, y), (x + 2.0, y));
        pen.line((x - TICK, y + TICK), (x + TICK, y - TICK));
    }
    pen.line((x, min.1), (x, max.1));
    pen.text_at_angle((x - 1.0, (min.1 + max.1) / 2.0), TEXT, 1, 90.0, &mm_text(height));
    pen.colour(0.0, 0.0, 0.0);
}

/// One panel layout page: frame and title block, the mounting plate scaled to fit the drawing
/// area with its ducts (hatched grey, each with wires along it marked with how full it is), DIN
/// rails and device footprints labelled with their tags, its width and height dimensioned above
/// it and at its right, and the scale and plate size under it,
/// with the heat its devices give off (`heat`, nothing when empty) on the line above.
#[allow(clippy::too_many_arguments)]
pub fn draw_panel_page(
    project: &Project,
    page: &Page,
    index: usize,
    total: usize,
    panel: &wc_core::panel::Panel,
    footprints: &BTreeMap<String, wc_core::Footprint>,
    cables: &BTreeMap<wc_core::DeviceTag, f64>,
    heat: &str,
    date: &str,
) -> Drawn {
    use wc_core::panel::PanelItem;
    let (w, h) = page.size.mm();
    let mut pen = Pen::new(h);
    pen.ops.push_str("1 J 1 j\n");
    pen.colour(0.0, 0.0, 0.0);
    frame(&mut pen, project, page, index, total, date);
    // Drawing area inside the frame, above the title block, with room for the caption and for
    // the plate's dimensions above it and at its right.
    let (ax0, ay0) = (MARGIN + 10.0, MARGIN + HEADER + 10.0 + PLATE_DIMENSION);
    let band = project.template_for(page).band_height();
    let (ax1, ay1) = (w - MARGIN - 10.0 - PLATE_DIMENSION, h - MARGIN - band - 14.0);
    let (pw, ph) = (panel.width.max(1.0), panel.height.max(1.0));
    let fit = ((ax1 - ax0) / pw).min((ay1 - ay0) / ph);
    // A standard reduction (1:2, 1:5, 1:10, ...) that fits.
    let scale = [1.0, 2.0, 2.5, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0]
        .into_iter()
        .find(|d| 1.0 / d <= fit)
        .unwrap_or(100.0);
    let k = 1.0 / scale;
    let ox = ax0 + ((ax1 - ax0) - pw * k) / 2.0;
    let oy = ay0 + ((ay1 - ay0) - ph * k) / 2.0;
    let p = |x: f64, y: f64| (ox + x * k, oy + y * k);
    pen.width(0.5);
    pen.rect(p(0.0, 0.0), p(pw, ph));
    pen.width(0.18);
    plate_dimensions(&mut pen, p(0.0, 0.0), p(pw, ph), panel.width, panel.height);
    for item in &panel.items {
        match item {
            PanelItem::Duct { min, max } => {
                pen.colour(0.86, 0.87, 0.89);
                pen.fill_rect(p(min.x, min.y), p(max.x, max.y));
                pen.colour(0.45, 0.45, 0.45);
                pen.rect(p(min.x, min.y), p(max.x, max.y));
            }
            PanelItem::Rail { at, length } => {
                // A 35 mm rail, drawn with its two flanges.
                pen.colour(0.3, 0.3, 0.3);
                pen.rect(p(at.x, at.y - 17.5), p(at.x + length, at.y + 17.5));
                pen.line(p(at.x, at.y - 12.5), p(at.x + length, at.y - 12.5));
                pen.line(p(at.x, at.y + 12.5), p(at.x + length, at.y + 12.5));
            }
            PanelItem::Device { .. } => {}
        }
    }
    // How full each duct with wires along it is, at its middle where there is room; red beyond
    // the limit, as the app shows it.
    let fills = wc_core::wire_length::duct_fill(project, Some(&panel.id), project.meta.duct_depth(), cables);
    let ducts = panel.items.iter().filter_map(|item| match item {
        PanelItem::Duct { .. } => Some(item.bounds()),
        _ => None,
    });
    for (n, (min, max)) in ducts.enumerate() {
        let Some(f) = fills.iter().find(|f| f.duct == n + 1 && f.wires > 0) else {
            continue;
        };
        let (dw, dh) = ((max.x - min.x) * k, (max.y - min.y) * k);
        let size = 2.0;
        let label = format!("{}%", (f.fill() * 100.0).round());
        let room = text_width_mm(&label, size) + 1.0;
        // Across when it fits so, else turned along a narrow upright duct, else not at all.
        let turned = if dw >= room && dh >= size * 1.2 {
            false
        } else if dh >= room && dw >= size * 1.2 {
            true
        } else {
            continue;
        };
        if f.fill() > wc_core::wire_length::DUCT_FULL {
            pen.colour(0.8, 0.1, 0.1);
        } else {
            pen.colour(0.3, 0.3, 0.3);
        }
        let (cx, cy) = p((min.x + max.x) / 2.0, (min.y + max.y) / 2.0);
        if turned {
            pen.text_at_angle((cx + size / 2.0, cy), size, 1, 90.0, &label);
        } else {
            pen.text((cx, cy + size / 2.0), size, 1, &label);
        }
    }
    // How full each rail with devices on it is, at its right end on its centre line where no
    // device covers that end; red beyond the limit the project check notes.
    let rails = panel.items.iter().filter_map(|item| match item {
        PanelItem::Rail { at, length } => Some((at.y, at.x.max(at.x + length))),
        _ => None,
    });
    for (r, (y, right)) in panel.rail_fill().iter().zip(rails) {
        if r.devices.is_empty() {
            continue;
        }
        let size = 2.0;
        let label = format!("{}%", r.percent_shown());
        // The label's room on the plate, in mm of the plate.
        let room = (text_width_mm(&label, size) + 1.0) / k;
        let half = size / k;
        let covered = panel
            .items
            .iter()
            .filter_map(PanelItem::device_bounds)
            .any(|(a, b)| b.x > right - room && a.x < right && b.y > y - half && a.y < y + half);
        if covered || room > r.length {
            continue;
        }
        if r.fill() > wc_core::panel::RAIL_FULL {
            pen.colour(0.8, 0.1, 0.1);
        } else {
            pen.colour(0.3, 0.3, 0.3);
        }
        let (rx, ry) = p(right, y);
        pen.text((rx - 0.5, ry + size / 2.0), size, 2, &label);
    }
    pen.colour(0.0, 0.0, 0.0);
    pen.width(0.35);
    // How many devices on the plate share each product part (`-K1`), so a shared one is
    // labelled with its full tag instead.
    let mut products: BTreeMap<&[String], usize> = BTreeMap::new();
    for item in &panel.items {
        if let PanelItem::Device { tag, .. } = item {
            *products.entry(tag.product.as_slice()).or_default() += 1;
        }
    }
    for item in &panel.items {
        if let PanelItem::Device {
            tag,
            at,
            width: upright_w,
            height: upright_h,
            rotation,
        } = item
        {
            // The box on the plate is the turned outline; a footprint drawing is fitted into the
            // upright part and turned with it.
            let (width, height) = wc_core::panel::turned_size(*upright_w, *upright_h, *rotation);
            pen.colour(1.0, 1.0, 1.0);
            pen.fill_rect(p(at.x, at.y), p(at.x + width, at.y + height));
            let footprint = project
                .devices
                .get(tag)
                .and_then(|d| d.part.as_ref())
                .and_then(|id| footprints.get(id));
            if let Some(f) = footprint {
                // The maker's outline at its real size (shrunk to the box if the box is
                // smaller), with the box itself as a faint frame.
                pen.colour(0.7, 0.7, 0.7);
                pen.width(0.1);
                pen.rect(p(at.x, at.y), p(at.x + width, at.y + height));
                pen.colour(0.0, 0.0, 0.0);
                pen.width(0.18);
                for s in f.placed_turned(*at, *upright_w, *upright_h, *rotation) {
                    draw_shape(&mut pen, &s.scaled(k).translate(Point::new(ox, oy)));
                }
                pen.width(0.35);
            } else {
                pen.colour(0.0, 0.0, 0.0);
                pen.rect(p(at.x, at.y), p(at.x + width, at.y + height));
            }
            // The product part fits on a narrow device. When another device on the plate has the
            // same product part (`+CAB1-K1` and `+CAB2-K1`), the full tag tells them apart.
            let label = if products.get(tag.product.as_slice()).copied().unwrap_or(0) > 1 {
                tag.to_string()
            } else {
                format!("-{}", tag.product.join("."))
            };
            let per_char = label.chars().count().max(1) as f64 * 0.62;
            let across = (width * k / per_char).min(height * k * 0.5).min(2.5);
            let along = (height * k / per_char).min(width * k * 0.6).min(2.5);
            let (cx, cy) = p(at.x + width / 2.0, at.y + height / 2.0);
            if across >= along.min(1.2) {
                pen.text((cx, cy + across / 2.0), across.max(0.6), 1, &label);
            } else {
                pen.text_at_angle((cx + along / 2.0, cy), along.max(0.6), 1, 90.0, &label);
            }
        }
    }
    let devices = panel.device_tags().len();
    // A long panel name is cut short so the plate size and scale stay on the sheet.
    let size_facts = format!(
        "  ·  {} {} x {} mm  ·  scale 1:{}  ·  {} device(s)",
        if panel.door { "door" } else { "plate" },
        panel.width,
        panel.height,
        scale,
        devices
    );
    // The location the plate is mounted in, when it has one, before its size: a long one is
    // cut short to at most half the room the size leaves, so it stays on the sheet too.
    let room = (ax1 - ax0 - text_width_mm(&size_facts, 2.5)).max(0.0);
    let location = panel
        .location
        .as_deref()
        .and_then(wc_core::panel::location_text)
        .map(|l| fit_at(&format!("  ·  +{l}"), room / 2.0, 2.5))
        .unwrap_or_default();
    let facts = format!("{location}{size_facts}");
    let name = fit_at(&panel.name, ax1 - ax0 - text_width_mm(&facts, 2.5), 2.5);
    pen.text((ax0, h - MARGIN - band - 5.0), 2.5, 0, &format!("{name}{facts}"));
    // The heat its devices give off, on a line of its own above the caption: whole, smaller
    // when the sheet is too narrow for it, so the fan at its end is never cut off.
    if !heat.is_empty() {
        let size = heat_size(heat, ax1 - ax0);
        pen.text((ax0, h - MARGIN - band - 9.0), size, 0, heat);
    }
    Drawn {
        ops: pen.ops,
        links: Vec::new(),
        prims: pen.prims,
        layers: pen.layers,
        underlay: None,
        pictures: Vec::new(),
    }
}

#[cfg(test)]
mod template_tests {
    use super::*;
    use wc_core::template::{BoxText, PageTemplate, Side, TitleBox};

    // The title block exactly as it was drawn before the layout came from the page template.
    #[allow(clippy::too_many_lines)]
    pub(super) fn legacy_frame_marks(
        project: &Project,
        page: &Page,
        index: usize,
        total: usize,
        date: &str,
    ) -> Vec<FrameMark> {
        let (w, h) = page.size.mm();
        let (x0, y0, x1, y1) = (MARGIN, MARGIN, w - MARGIN, h - MARGIN);
        let mut out = Vec::new();
        let line = |a: (f64, f64), b: (f64, f64), ink: Ink, out: &mut Vec<FrameMark>| {
            out.push(FrameMark {
                shape: Shape::Line {
                    a: Point::new(a.0, a.1),
                    b: Point::new(b.0, b.1),
                },
                ink,
            });
        };
        let text = |at: (f64, f64), height: f64, align: Align, t: &str, ink: Ink, out: &mut Vec<FrameMark>| {
            if !t.is_empty() {
                out.push(FrameMark {
                    shape: Shape::Text {
                        at: Point::new(at.0, at.1),
                        text: t.to_owned(),
                        height,
                        align,
                        angle: 0.0,
                    },
                    ink,
                });
            }
        };
        out.push(FrameMark {
            shape: Shape::Rect {
                min: Point::new(x0, y0),
                max: Point::new(x1, y1),
            },
            ink: Ink::Thick,
        });
        // Column strip along the top.
        line((x0, y0 + HEADER), (x1, y0 + HEADER), Ink::Thin, &mut out);
        let col_w = (x1 - x0) / wc_core::project::FRAME_COLUMNS as f64;
        for c in 0..wc_core::project::FRAME_COLUMNS {
            let cx = x0 + col_w * c as f64;
            if c > 0 {
                line((cx, y0), (cx, y0 + HEADER), Ink::Thin, &mut out);
            }
            text(
                (cx + col_w / 2.0, y0 + HEADER - 1.8),
                2.5,
                Align::Center,
                &(c + 1).to_string(),
                Ink::Thin,
                &mut out,
            );
        }
        // Row letters down both sides, in the margin outside the frame, so nothing inside moves.
        let rows = page.size.frame_rows();
        let row_h = (y1 - y0) / rows as f64;
        for r in 0..rows {
            let ry = y0 + row_h * r as f64;
            if r > 0 {
                line((x0 - 3.0, ry), (x0, ry), Ink::Thin, &mut out);
                line((x1, ry), (x1 + 3.0, ry), Ink::Thin, &mut out);
            }
            let letter = wc_core::project::row_letter(r + 1).to_string();
            let cy = ry + row_h / 2.0 + 0.9;
            text(
                (x0 - MARGIN / 2.0, cy),
                2.5,
                Align::Center,
                &letter,
                Ink::Thin,
                &mut out,
            );
            text(
                (x1 + MARGIN / 2.0, cy),
                2.5,
                Align::Center,
                &letter,
                Ink::Thin,
                &mut out,
            );
        }
        // Title block: a full-width band at the bottom, divided into fields.
        let ty = y1 - TITLE_H;
        let mid = ty + TITLE_H / 2.0;
        line((x0, ty), (x1, ty), Ink::Thick, &mut out);
        let fx = [x0, x0 + 80.0, x1 - 150.0, x1 - 60.0, x1 - 30.0];
        for x in fx.iter().skip(1) {
            line((*x, ty), (*x, y1), Ink::Thin, &mut out);
        }
        line((fx[0], mid), (fx[1], mid), Ink::Thin, &mut out);
        line((fx[0] + 40.0, mid), (fx[0] + 40.0, y1), Ink::Thin, &mut out);
        line((fx[2], mid), (x1, mid), Ink::Thin, &mut out);
        // The page's own fields (its revision, date, ...) win over the project's.
        let get = |k: &str| page.title_field(&project.meta, k);
        // Each value is shrunk to the width of its box (less padding), so a long one never runs into
        // the next box or over the frame.
        let field = |x: f64, w: f64, y: f64, label: &str, value: &str, height: f64, out: &mut Vec<FrameMark>| {
            text((x + PAD, y + 3.0), 1.8, Align::Left, label, Ink::Label, out);
            let h = fit_height(value, height, w - 2.0 * PAD);
            text((x + PAD, y + 9.5), h, Align::Left, value, Ink::Thin, out);
        };
        // A centred value in a box from `x` that is `w` wide.
        let centred = |x: f64, w: f64, y: f64, value: &str, height: f64, out: &mut Vec<FrameMark>| {
            let h = fit_height(value, height, w - 2.0 * PAD);
            text((x + w / 2.0, y), h, Align::Center, value, Ink::Thin, out);
        };
        field(fx[0], fx[1] - fx[0], ty, "Customer", get("customer"), 3.0, &mut out);
        field(fx[0], 40.0, mid, "Drawn by", get("drawn_by"), 2.5, &mut out);
        field(
            fx[0] + 40.0,
            fx[1] - fx[0] - 40.0,
            mid,
            "Checked by",
            get("checked_by"),
            2.5,
            &mut out,
        );
        text(
            (fx[1] + PAD, ty + 3.0),
            1.8,
            Align::Left,
            "Project",
            Ink::Label,
            &mut out,
        );
        // The project box's texts start 3 mm in.
        let project_room = fx[2] - fx[1] - 3.0 - PAD;
        let name = &project.meta.name;
        let name_h = fit_height(name, 4.0, project_room);
        text((fx[1] + 3.0, ty + 11.0), name_h, Align::Left, name, Ink::Thin, &mut out);
        let title_h = fit_height(&page.title, 3.0, project_room);
        text(
            (fx[1] + 3.0, ty + 19.5),
            title_h,
            Align::Left,
            &page.title,
            Ink::Thin,
            &mut out,
        );
        let numbers: Vec<&str> = [get("project_number"), get("plant")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let numbers = numbers.join("  \u{b7}  ");
        let numbers_h = fit_height(&numbers, 2.2, fx[2] - fx[1] - 2.0 - PAD);
        text(
            (fx[2] - 2.0, ty + 22.0),
            numbers_h,
            Align::Right,
            &numbers,
            Ink::Thin,
            &mut out,
        );
        field(fx[2], fx[3] - fx[2], ty, "Revision", get("revision"), 2.5, &mut out);
        let d = if get("date").trim().is_empty() {
            date
        } else {
            get("date")
        };
        field(fx[2], fx[3] - fx[2], mid, "Date", d, 2.5, &mut out);
        text((fx[3] + PAD, ty + 3.0), 1.8, Align::Left, "Page", Ink::Label, &mut out);
        centred(fx[3], fx[4] - fx[3], ty + 10.5, &page.number, 4.0, &mut out);
        text(
            (fx[3] + PAD, mid + 3.0),
            1.8,
            Align::Left,
            "Location",
            Ink::Label,
            &mut out,
        );
        centred(fx[3], fx[4] - fx[3], mid + 9.5, get("location"), 2.5, &mut out);
        text((fx[4] + PAD, ty + 3.0), 1.8, Align::Left, "Sheet", Ink::Label, &mut out);
        let sheet = format!("{} / {}", index + 1, total);
        centred(fx[4], x1 - fx[4], ty + 10.0, &sheet, 3.0, &mut out);
        // The project's logo takes this box when it has one (see `title_logo_box`).
        if project.meta.logo.is_none() {
            text(
                (fx[4] + 15.0, mid + 9.5),
                2.0,
                Align::Center,
                "WiringCraft",
                Ink::Thin,
                &mut out,
            );
        }
        if page.cover {
            cover_marks(project, (x0, y0 + HEADER, x1, ty), date, &mut out);
        }
        out
    }

    fn key(m: &FrameMark) -> String {
        format!("{:?} {:?}", m.ink, m.shape)
    }

    /// Lines as sorted, rounded segments; texts in drawing order.
    fn split(marks: &[FrameMark]) -> (Vec<String>, Vec<String>) {
        let r = |v: f64| format!("{:.4}", v);
        let mut lines = Vec::new();
        let mut texts = Vec::new();
        for m in marks {
            match &m.shape {
                Shape::Line { a, b } => {
                    let (p, q) = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
                    lines.push(format!("{:?} {} {} {} {}", m.ink, r(p.x), r(p.y), r(q.x), r(q.y)));
                }
                Shape::Text { .. } => texts.push(key(m)),
                _ => lines.push(key(m)),
            }
        }
        lines.sort();
        (lines, texts)
    }

    fn demo(size: PageSize, logo: bool) -> (Project, Page) {
        let mut p = Project::new("Pump station with a rather long project name that has to shrink");
        for (k, v) in [
            ("customer", "ACME"),
            ("drawn_by", "PH"),
            ("checked_by", "OK"),
            ("project_number", "P-1"),
            ("plant", "North"),
            ("revision", "B"),
            ("location", "+CAB1"),
        ] {
            p.meta.title_block.insert(k.into(), v.into());
        }
        if logo {
            p.meta.logo = Some(wc_core::Logo {
                file: "pictures/logo.png".into(),
                cover: None,
            });
        }
        let mut page = Page::new("p1", "12", "Motor feeders");
        page.size = size;
        (p, page)
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_default_template_draws_the_title_block_as_before() {
        // Every sheet wide enough for the layout draws it as before; the narrow ones are below.
        let custom = PageSize::Custom {
            width: 500,
            height: 700,
        };
        let wide = PageSize::NAMED
            .into_iter()
            .chain([custom])
            .filter(|s| s.mm().0 - 2.0 * MARGIN >= Project::new("").meta.template.needed_width());
        for size in wide {
            for logo in [false, true] {
                let (p, page) = demo(size, logo);
                for date in ["", "2026-11-17"] {
                    let now = split(&frame_marks(&p, &page, 2, 7, date));
                    let before = split(&legacy_frame_marks(&p, &page, 2, 7, date));
                    assert_eq!(now, before, "{size:?} logo {logo} date {date:?}");
                }
                let mut cover = page.clone();
                cover.cover = true;
                assert_eq!(
                    split(&frame_marks(&p, &cover, 0, 7, "")),
                    split(&legacy_frame_marks(&p, &cover, 0, 7, ""))
                );
                let logo_box = title_logo_box(&p, &page).unwrap();
                let (w, h) = page.size.mm();
                let (x1, y1) = (w - MARGIN, h - MARGIN);
                let mid = y1 - TITLE_H / 2.0;
                assert_eq!(
                    logo_box,
                    (Point::new(x1 - 30.0 + 1.0, mid + 1.0), Point::new(x1 - 1.0, y1 - 1.0))
                );
            }
        }
    }

    #[test]
    fn every_logo_box_gets_the_logo() {
        let (mut p, page) = demo(PageSize::A3, true);
        let mut second = TitleBox::new("", (180.0, Side::Right), (150.0, Side::Right), 0.0, 24.0);
        second.logo = true;
        p.meta.template.boxes.push(second);
        let boxes = logo_boxes(&p, &page);
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert_eq!(title_logo_box(&p, &page), boxes.first().copied());
        let mut cover = page.clone();
        cover.cover = true;
        assert_eq!(logo_boxes(&p, &cover).len(), 3, "both title boxes and the cover");
    }

    #[test]
    fn a_new_box_shows_on_every_page_and_columns_follow_the_template() {
        let (mut p, page) = demo(PageSize::A3, false);
        p.meta.title_block.insert("order".into(), "ORD-77".into());
        let mut t = PageTemplate {
            columns: 12,
            ..Default::default()
        };
        // Make room for an order box left of the revision.
        t.boxes[3].right = 180.0;
        let mut order = TitleBox::new("Order", (180.0, Side::Right), (150.0, Side::Right), 0.0, 24.0);
        order.texts.push(BoxText::new(&["order"], 2.5, 9.5, Align::Left));
        t.boxes.push(order);
        // No logo box: the title block then has no logo.
        t.boxes.retain(|b| !b.logo);
        p.meta.template = t;
        let mut second = page.clone();
        second.id = "p2".into();
        for pg in [&page, &second] {
            let marks = frame_marks(&p, pg, 0, 2, "");
            let texts: Vec<&str> = marks
                .iter()
                .filter_map(|m| match &m.shape {
                    Shape::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert!(texts.contains(&"Order") && texts.contains(&"ORD-77"), "{texts:?}");
            assert!(texts.contains(&"12") && !texts.contains(&"13"), "12 columns");
            assert!(!texts.contains(&"WiringCraft"), "no logo box");
        }
        assert_eq!(title_logo_box(&p, &page), None);
        // Cross-references use the same 12 columns.
        let (w, _) = page.size.mm();
        assert_eq!(p.column_of(&page, w - MARGIN - 1.0), 12);
        assert_eq!(p.column_of(&page, MARGIN + (w - 2.0 * MARGIN) / 12.0 + 0.1), 2);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_taller_title_block_moves_its_line_and_keeps_boxes_inside() {
        let (mut p, page) = demo(PageSize::A3, true);
        let (w, h) = page.size.mm();
        let (x0, x1, y1) = (MARGIN, w - MARGIN, h - MARGIN);
        let before = rows_per_page(page.size, p.meta.template.band_height());
        let mut t = PageTemplate {
            height: 36.0,
            ..Default::default()
        };
        // A box filling the lower 12 mm the default layout leaves free.
        t.boxes.push(TitleBox::new(
            "Notes",
            (0.0, Side::Left),
            (0.0, Side::Right),
            24.0,
            36.0,
        ));
        p.meta.template = t;
        let marks = frame_marks(&p, &page, 0, 1, "");
        let thick: Vec<(Point, Point)> = marks
            .iter()
            .filter(|m| m.ink == Ink::Thick)
            .filter_map(|m| match &m.shape {
                Shape::Line { a, b } if (a.y - b.y).abs() < 1e-9 => Some((*a, *b)),
                _ => None,
            })
            .collect();
        let ty = y1 - 36.0;
        assert!(
            thick
                .iter()
                .any(|(a, b)| (a.y - ty).abs() < 1e-9 && a.x == x0 && b.x == x1),
            "the band's top line moved up: {thick:?}"
        );
        // The Notes box's top side is drawn 24 mm down the band, across the frame.
        assert!(marks.iter().any(|m| matches!(&m.shape,
            Shape::Line { a, b } if (a.y - (ty + 24.0)).abs() < 1e-9 && (b.y - a.y).abs() < 1e-9)));
        // Everything of the title block stays inside it.
        for m in &marks {
            if let Shape::Text { at, .. } = &m.shape
                && at.y > ty
            {
                assert!(at.y <= y1, "{at:?}");
            }
        }
        let (a, b) = title_logo_box(&p, &page).unwrap();
        assert!(a.y > ty && b.y < y1, "the logo stays in its box: {a:?} {b:?}");
        // Report pages fit fewer rows, and the cover logo stays above the band.
        assert!(rows_per_page(page.size, p.meta.template.band_height()) < before);
        assert!(cover_logo_default(&p, &page).1.y < ty);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_shorter_title_block_keeps_its_texts_inside_the_frame() {
        let (mut p, page) = demo(PageSize::A3, true);
        let (w, h) = page.size.mm();
        let (x0, x1, y1) = (MARGIN, w - MARGIN, h - MARGIN);
        // The default layout already fits its boxes, so the 24 mm band is drawn as before.
        let default = PageTemplate::default();
        for b in &default.boxes {
            let (_, t, _, bottom) = b.resolve(x0, x1, default.band_height()).unwrap();
            for bt in &b.texts {
                assert!(t + bt.y <= bottom - BELOW_BASELINE, "{} {:?}", b.label, bt.values);
                assert!(bt.size <= bt.y, "{} {:?}", b.label, bt.values);
            }
        }
        p.meta.template = PageTemplate {
            height: 20.0,
            ..Default::default()
        };
        let ty = y1 - 20.0;
        let marks = frame_marks(&p, &page, 0, 1, "");
        let mut seen = 0;
        for m in &marks {
            if let Shape::Text { at, height, text, .. } = &m.shape
                && at.y > ty
            {
                seen += 1;
                assert!(at.y <= y1 - BELOW_BASELINE + 1e-9, "{text} below the frame: {at:?}");
                assert!(at.y - height >= ty - 1e-9, "{text} above the band: {at:?} {height}");
            }
        }
        assert!(seen > 0, "the title block shows its texts");
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_lowest_title_block_squeezes_its_texts_without_overprinting() {
        let (mut p, page) = demo(PageSize::A3, true);
        p.meta.name = "Pump station".into();
        let (_, h) = page.size.mm();
        let y1 = h - MARGIN;
        let band = wc_core::template::MIN_TITLE_HEIGHT;
        p.meta.template = PageTemplate {
            height: band,
            ..Default::default()
        };
        let ty = y1 - band;
        let marks = frame_marks(&p, &page, 0, 1, "");
        // Every title-block text as the rectangle it covers.
        let rects: Vec<(String, f64, f64, f64, f64)> = marks
            .iter()
            .filter_map(|m| match &m.shape {
                Shape::Text {
                    at,
                    text,
                    height,
                    align,
                    ..
                } if at.y > ty => {
                    let w = crate::text_width_mm(text, *height);
                    let left = match align {
                        Align::Left => at.x,
                        Align::Center => at.x - w / 2.0,
                        Align::Right => at.x - w,
                    };
                    Some((text.clone(), left, left + w, at.y - height, at.y))
                }
                _ => None,
            })
            .collect();
        assert!(rects.iter().any(|r| r.0 == "Pump station"), "{rects:?}");
        assert!(rects.iter().any(|r| r.0 == page.title), "{rects:?}");
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.3 >= ty - 1e-9 && a.4 <= y1 - BELOW_BASELINE + 1e-9,
                "{a:?} leaves the band"
            );
            for b in &rects[i + 1..] {
                let apart = a.2 <= b.1 + 1e-9 || b.2 <= a.1 + 1e-9 || a.4 <= b.3 + 1e-9 || b.4 <= a.3 + 1e-9;
                assert!(apart, "{a:?} overprints {b:?}");
            }
        }
    }

    fn texts(marks: &[FrameMark]) -> Vec<(String, f64)> {
        marks
            .iter()
            .filter_map(|m| match &m.shape {
                Shape::Text { text, height, .. } => Some((text.clone(), *height)),
                _ => None,
            })
            .collect()
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn labels_and_values_stay_inside_narrow_boxes() {
        let (mut p, page) = demo(PageSize::A3, false);
        let mut t = PageTemplate::default();
        // 2 mm wide: no room for any text once padded.
        let mut tiny = TitleBox::new("Tiny", (100.0, Side::Left), (102.0, Side::Left), 0.0, 12.0);
        tiny.texts.push(BoxText::new(&["customer"], 2.5, 9.5, Align::Left));
        // 12 mm wide with a long label: the label shrinks.
        let narrow = TitleBox::new(
            "A label far too long for its box",
            (110.0, Side::Left),
            (122.0, Side::Left),
            0.0,
            12.0,
        );
        t.boxes.push(tiny);
        t.boxes.push(narrow);
        p.meta.template = t;
        let all = texts(&frame_marks(&p, &page, 0, 1, ""));
        assert!(!all.iter().any(|(t, _)| t == "Tiny"), "no room for the label");
        assert_eq!(
            all.iter().filter(|(t, _)| t == "ACME").count(),
            1,
            "only the customer box shows the value, not the 2 mm box"
        );
        let (label, h) = all
            .iter()
            .find(|(t, _)| t.starts_with("A label"))
            .cloned()
            .expect("narrow label is rendered");
        assert!(h < 1.8, "{label} drawn at {h}");
        assert!(crate::writer::text_width_mm(&label, h) <= 12.0 - 2.0 * PAD + 1e-6);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn cross_references_use_the_templates_columns() {
        use wc_core::geom::Point;
        use wc_core::symbol::{Pin, PinDir, SymbolRole};
        let coil = Symbol {
            source: String::new(),
            id: "coil".into(),
            name: "coil".into(),
            category: String::new(),
            letter_code: "K".into(),
            role: SymbolRole::Main,
            graphics: Vec::new(),
            pins: vec![Pin {
                name: "A1".into(),
                at: Point::new(0.0, 0.0),
                dir: PinDir::Up,
                ..Default::default()
            }],
            tag_at: Point::new(0.0, 0.0),
            description: String::new(),
        };
        let symbols = BTreeMap::from([("coil".to_owned(), coil)]);
        let (mut p, mut page) = demo(PageSize::A3, false);
        // 205 mm across an A3 frame: column 5 of 10, column 10 of 20.
        page.symbols.push(wc_core::PlacedSymbol {
            id: "s1".into(),
            symbol: "coil".into(),
            at: Point::new(205.0, 100.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(DeviceTag::parse("-K1").unwrap()),
        });
        p.pages.push(page);
        let column = |p: &Project| CrossRefs::build(p, &symbols).mains.values().next().unwrap()[0].column;
        assert_eq!(column(&p), 5);
        p.meta.template.columns = 20;
        assert_eq!(column(&p), 10);
    }

    #[test]
    fn overlapping_box_sides_are_drawn_once() {
        let merged = merge_segments(vec![(5.0, 0.0, 2.0), (5.0, 3.0, 2.0), (5.0, 4.0, 6.0), (1.0, 0.0, 1.0)]);
        assert_eq!(merged, vec![(1.0, 0.0, 1.0), (5.0, 0.0, 3.0), (5.0, 4.0, 6.0)]);
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    /// Pin descriptions make the terminal plan's and the PLC I/O list's connection cells long
    /// (#1879): the columns still add up to the frame, and each cell is cut to its column.
    #[test]
    fn long_described_connection_cells_still_fit_the_table() {
        let mut t = wc_report::Table {
            title: "Terminal plan".into(),
            columns: [
                "Strip",
                "Terminal",
                "Upper (pin 1)",
                "Lower (pin 2)",
                "Potential",
                "Page",
                "Jumpered with",
                "Level",
            ]
            .map(str::to_owned)
            .to_vec(),
            ..wc_report::Table::default()
        };
        let side = "=A+C1-K1:A1 (Coil + of the main contactor), -P1:X1 (Lamp + of the running lamp)";
        for n in 1..=3 {
            t.rows.push(
                ["-X1", &n.to_string(), side, side, "24V", "2", "", ""]
                    .map(str::to_owned)
                    .to_vec(),
            );
        }
        let avail = 180.0;
        let widths = column_widths(&t, avail);
        let total: f64 = widths.iter().sum();
        assert!(total <= avail + 1e-6, "{total} mm in {avail} mm: {widths:?}");
        for r in &t.rows {
            for (c, w) in r.iter().zip(&widths) {
                let shown = fit(c, w - 2.0 * CELL_PAD);
                assert!(
                    text_width_mm(&shown, TABLE_TEXT) <= w - 2.0 * CELL_PAD + 1e-6,
                    "{shown:?} in {w} mm"
                );
            }
        }
    }
}
