//! ASCII DXF reading: symbols and whole drawings.
//!
//! Supported entities: LINE, CIRCLE, ARC, ELLIPSE, SPLINE, HATCH, SOLID/TRACE, LWPOLYLINE,
//! POLYLINE/VERTEX, TEXT, MTEXT, POINT, INSERT (block references, exploded or turned into
//! library symbols), DIMENSION (drawn by its block), WIPEOUT (a mask filled with the paper's
//! colour) and, on a page, IMAGE (a picture named by its image definition's file, which the
//! page import copies into the project). Ellipses and splines become polylines through sampled points; a solid hatch
//! and a SOLID become filled outlines, a patterned hatch its outline. Other entities are counted
//! in one warning per kind.
//! DXF has y pointing up; WiringCraft pages have y pointing down, so y is flipped on the way in.

use std::collections::{BTreeMap, BTreeSet};

use wc_core::geom::{Align, Point, Rotation, Shape};
use wc_core::{DeviceTag, PlacedSymbol};

use crate::{Error, Result, make_symbol};

/// One entity as group-code/value pairs.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Entity {
    pub(crate) kind: String,
    pub(crate) codes: Vec<(i32, String)>,
}

impl Entity {
    fn get(&self, code: i32) -> Option<&str> {
        self.codes.iter().find(|(c, _)| *c == code).map(|(_, v)| v.as_str())
    }
    pub(crate) fn f(&self, code: i32) -> f64 {
        self.get(code)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    }
    fn f_or(&self, code: i32, d: f64) -> f64 {
        self.get(code)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    }
    fn layer(&self) -> String {
        self.get(8).unwrap_or("").to_uppercase()
    }
    fn all(&self, code: i32) -> Vec<f64> {
        self.codes
            .iter()
            .filter(|(c, _)| *c == code)
            .filter_map(|(_, v)| v.trim().parse().ok())
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Drawing {
    pub(crate) entities: Vec<Entity>,
    pub(crate) blocks: BTreeMap<String, Vec<Entity>>,
    /// The base point of each block that has one other than (0, 0): the point of the block an
    /// INSERT puts on its insertion point.
    pub(crate) bases: BTreeMap<String, (f64, f64)>,
    /// The picture file of each image definition (IMAGEDEF in the OBJECTS section), by its
    /// handle in upper case: an IMAGE names its definition by handle (code 340). Filled by a
    /// DXF page import and by the DWG reader (#2114); without it an IMAGE is counted as not
    /// read.
    pub(crate) images: BTreeMap<String, String>,
}

impl Drawing {
    /// The entities of block `name`: its own spelling first, else any spelling (block names are
    /// not case-sensitive).
    fn block(&self, name: &str) -> Option<(&String, &Vec<Entity>)> {
        self.blocks
            .get_key_value(name)
            .or_else(|| self.blocks.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)))
    }
}

/// How deep block references (and dimensions) are followed inside each other.
const MAX_NESTING: usize = 8;

/// The skipped-count key for entities in blocks nested deeper than the nesting limit (8).
pub const TOO_DEEP: &str = "entities in blocks nested too deep (or inserting themselves)";

/// The most entities one import draws, block references expanded: a few nested blocks that
/// each insert the next many times would otherwise fill the memory.
pub const MAX_DRAWN: usize = 2_000_000;

/// The most points one polyline or HATCH boundary loop with bulges is sampled into (each bulged
/// side becomes up to 72 points). Real drawings stay far below it; past it the polyline or loop
/// is left out before its points are made, and counted.
pub const MAX_BULGED_POINTS: usize = 200_000;

/// The most points one import makes, block references expanded (#2150): a small block of one
/// long polyline inserted as a large MINSERT array stays under [`MAX_DRAWN`] entities but would
/// otherwise make billions of points. A line takes two, a polyline one per vertex.
pub const MAX_POINTS: usize = 10_000_000;

/// The key under which entities left out over [`MAX_DRAWN`] or [`MAX_POINTS`] are counted.
pub(crate) const OVER_LIMIT: &str = "over the limit";

/// What one import may still draw: entities visited (block copies expanded) and points made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Budget {
    pub entities: usize,
    pub points: usize,
}

impl Budget {
    /// `entities` entities and [`MAX_POINTS`] points.
    pub(crate) const fn new(entities: usize) -> Self {
        Self {
            entities,
            points: MAX_POINTS,
        }
    }

    /// Nothing more may be drawn.
    fn spent(&self) -> bool {
        self.entities == 0 || self.points == 0
    }
}

/// The points shape `s` holds, as [`Budget::points`] counts them.
fn shape_points(s: &Shape) -> usize {
    match s {
        Shape::Polyline { points, .. } | Shape::Mask { points, .. } => points.len(),
        Shape::Line { .. } | Shape::Rect { .. } | Shape::Picture { .. } | Shape::Dimension { .. } => 2,
        Shape::Circle { .. } | Shape::Arc { .. } | Shape::Text { .. } => 1,
    }
}

/// Put `s` on `out` when `budget` has room for its points. When it has not, `s` is left out
/// and counted, and nothing more is drawn: the points budget is spent.
fn put(
    out: &mut Vec<(String, Shape)>,
    layer: String,
    s: Shape,
    budget: &mut Budget,
    skipped: &mut BTreeMap<String, usize>,
) {
    let n = shape_points(&s);
    if n > budget.points {
        budget.points = 0;
        let over = skipped.entry(OVER_LIMIT.to_owned()).or_default();
        *over = over.saturating_add(1);
        return;
    }
    budget.points -= n;
    out.push((layer, s));
}

/// Shapes and POINT positions, each with its layer.
pub(crate) type Drawn = (Vec<(String, Shape)>, Vec<(String, Point)>);

/// Draw `ents` of `d` as page shapes with their layers (y flipped, unscaled), block references
/// expanded, and the POINT positions. Entities not drawn are counted in `skipped`. Each entity
/// visited takes one from `budget`; when it runs out the rest is left out (and counted).
pub(crate) fn draw(d: &Drawing, ents: &[Entity], skipped: &mut BTreeMap<String, usize>, budget: &mut Budget) -> Drawn {
    draw_mapped(d, ents, Xf::ID.m, 0.0, skipped, budget)
}

/// [`draw`], with `ents` first mapped by the linear map `m` (row by row: x' = m[0] x + m[1] y,
/// y' = m[2] x + m[3] y). Texts turn by `rot` degrees.
pub(crate) fn draw_mapped(
    d: &Drawing,
    ents: &[Entity],
    m: [f64; 4],
    rot: f64,
    skipped: &mut BTreeMap<String, usize>,
    budget: &mut Budget,
) -> Drawn {
    let mut out = Vec::new();
    let mut points = Vec::new();
    shapes(
        d,
        ents,
        Xf { m, rot, ..Xf::ID },
        1.0,
        0,
        &|_| false,
        &|_| false,
        &mut out,
        &mut points,
        skipped,
        budget,
    );
    (out, points)
}

fn pairs(text: &str) -> Result<Vec<(i32, String)>> {
    // Some editors (Notepad, for one) save a byte order mark before the first group code.
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    let mut out = Vec::new();
    while let Some(code) = lines.next() {
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let code: i32 = code
            .parse()
            .map_err(|_| Error::Format(format!("not an ASCII DXF file (group code {code:?})")))?;
        let value = lines.next().unwrap_or("").trim_end_matches('\r').to_owned();
        out.push((code, value));
    }
    Ok(out)
}

fn parse(text: &str) -> Result<Drawing> {
    if text.starts_with("AutoCAD Binary DXF") {
        return Err(Error::Format("binary DXF is not supported; save as ASCII DXF".into()));
    }
    let pairs = pairs(text)?;
    let mut d = Drawing::default();
    let mut section = String::new();
    let mut current: Option<Entity> = None;
    let mut block: Option<(String, Vec<Entity>)> = None;
    // POLYLINE collects its VERTEX entities until SEQEND.
    let mut polyline: Option<Entity> = None;
    let mut iter = pairs.into_iter().peekable();
    let finish = |e: Entity,
                  block: &mut Option<(String, Vec<Entity>)>,
                  polyline: &mut Option<Entity>,
                  d: &mut Drawing| match e.kind.as_str() {
        "POLYLINE" => {
            // The header's own 10/20/30 point is a dummy (always the origin): the line's points
            // are its VERTEX entities, so it must not become the first of them.
            let mut e = e;
            e.codes.retain(|(c, _)| !matches!(c, 10 | 20 | 30));
            *polyline = Some(e);
        }
        "VERTEX" => {
            // A spline frame control point (flag 16) of a spline-fitted polyline lies off the
            // curve and is not drawn: the points on the curve are the other vertices.
            let frame = e
                .get(70)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .is_some_and(|f| f & 16 != 0);
            if let Some(p) = polyline.as_mut().filter(|_| !frame) {
                p.codes.push((10, e.get(10).unwrap_or("0").into()));
                p.codes.push((20, e.get(20).unwrap_or("0").into()));
                if let Some(bulge) = e.get(42) {
                    p.codes.push((42, bulge.into()));
                }
            }
        }
        "SEQEND" => {
            if let Some(mut p) = polyline.take() {
                p.kind = "LWPOLYLINE".into();
                match block.as_mut() {
                    Some((_, ents)) => ents.push(p),
                    None => d.entities.push(p),
                }
            }
        }
        // An image definition: its handle (5) and the picture's file path (1), as the DXF
        // reference gives them.
        "IMAGEDEF" => {
            if let (Some(handle), Some(file)) = (e.get(5), e.get(1)) {
                d.images.insert(handle.trim().to_uppercase(), file.to_owned());
            }
        }
        "BLOCK" | "ENDBLK" | "" => {}
        _ => match block.as_mut() {
            Some((_, ents)) => ents.push(e),
            None => d.entities.push(e),
        },
    };
    while let Some((code, value)) = iter.next() {
        if code == 0 {
            if let Some(e) = current.take() {
                if e.kind == "BLOCK" {
                    let name = e.get(2).unwrap_or("").to_owned();
                    let base = (e.f(10), e.f(20));
                    if base != (0.0, 0.0) {
                        d.bases.insert(name.clone(), base);
                    }
                    block = Some((name, Vec::new()));
                } else if e.kind == "ENDBLK" {
                    if let Some((name, ents)) = block.take() {
                        d.blocks.insert(name, ents);
                    }
                } else {
                    finish(e, &mut block, &mut polyline, &mut d);
                }
            }
            match value.as_str() {
                "SECTION" => {
                    if let Some((2, name)) = iter.peek().cloned() {
                        section = name;
                        iter.next();
                    }
                }
                "ENDSEC" => section.clear(),
                "EOF" => break,
                "IMAGEDEF" if section == "OBJECTS" => {
                    current = Some(Entity {
                        kind: "IMAGEDEF".to_owned(),
                        codes: Vec::new(),
                    });
                }
                kind if section == "ENTITIES" || section == "BLOCKS" => {
                    current = Some(Entity {
                        kind: kind.to_owned(),
                        codes: Vec::new(),
                    });
                }
                _ => {}
            }
        } else if let Some(e) = current.as_mut() {
            e.codes.push((code, value));
        }
    }
    if let Some(e) = current.take() {
        finish(e, &mut block, &mut polyline, &mut d);
    }
    Ok(d)
}

/// Placement of a block reference: a 2D affine map, so placements nested in mirrored or
/// unevenly scaled ones compose exactly, plus the sum of the turns for text directions.
#[derive(Debug, Clone, Copy)]
struct Xf {
    /// The block's base point, taken off each coordinate before anything else: kept apart from
    /// `at` so a far base point does not swallow a small move such as an array copy's offset.
    base: (f64, f64),
    /// Linear part, row by row: x' = m[0] x + m[1] y, y' = m[2] x + m[3] y.
    m: [f64; 4],
    at: (f64, f64),
    /// The turns of the placements, added up: texts keep their reading direction by it.
    rot: f64,
}

impl Xf {
    const ID: Xf = Xf {
        base: (0.0, 0.0),
        m: [1.0, 0.0, 0.0, 1.0],
        at: (0.0, 0.0),
        rot: 0.0,
    };
    /// Scale by `sx`, `sy` (a negative scale mirrors), turn by `rot` degrees counter-clockwise,
    /// then move to `at`: how a block reference places its block.
    fn insert(at: (f64, f64), sx: f64, sy: f64, rot: f64) -> Xf {
        let (s, c) = rot.to_radians().sin_cos();
        Xf {
            m: [c * sx, -s * sy, s * sx, c * sy],
            at,
            rot,
            ..Xf::ID
        }
    }
    /// A move that puts the base point `base` on (0, 0).
    fn from_base(base: (f64, f64)) -> Xf {
        Xf { base, ..Xf::ID }
    }
    /// DXF coordinates (y up) to DXF coordinates.
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.m;
        // The point less the base point, exactly: the rounded difference and what rounding
        // left off (Knuth's two-sum), so a far base point next to a far insertion point keeps
        // the block's own small lengths.
        let two_sum = |a: f64, b: f64| {
            let hi = a + b;
            let bb = hi - a;
            (hi, (a - (hi - bb)) + (b - bb))
        };
        let ((hx, lx), (hy, ly)) = (two_sum(x, -self.base.0), two_sum(y, -self.base.1));
        // The origin plus each product, every product and sum with what rounding left off kept
        // and added in at the end, so a large scale of a far difference does not round it off.
        let sum = |at: f64, terms: [(f64, f64); 4]| {
            let (mut total, mut rest) = (at, 0.0);
            for (a, b) in terms {
                let p = a * b;
                let (t, e) = two_sum(total, p);
                total = t;
                rest += e + a.mul_add(b, -p);
            }
            total + rest
        };
        let placed = (
            sum(self.at.0, [(m[0], hx), (m[1], hy), (m[0], lx), (m[1], ly)]),
            sum(self.at.1, [(m[2], hx), (m[3], hy), (m[2], lx), (m[3], ly)]),
        );
        if placed.0.is_finite() && placed.1.is_finite() {
            return placed;
        }
        // The difference, or the difference placed, is past the numbers: the base point and the
        // point are placed each on their own then, so a placement that brings them back in range
        // still draws them.
        let (bx, by) = self.base;
        let at = (self.at.0 - (m[0] * bx + m[1] * by), self.at.1 - (m[2] * bx + m[3] * by));
        (at.0 + m[0] * x + m[1] * y, at.1 + m[2] * x + m[3] * y)
    }
    /// This placement inside `outer`: `outer` applied after this one. This one's base point
    /// stays apart; `outer`'s is taken off this one's origin.
    fn then(&self, outer: &Xf) -> Xf {
        let (a, b) = (&outer.m, &self.m);
        let mut at = outer.apply(self.at.0, self.at.1);
        let mut base = self.base;
        if !(at.0.is_finite() && at.1.is_finite()) {
            // This origin is past the numbers once placed: with this base point taken off it
            // first, the far base point and origin may cancel and keep it in range.
            let (bx, by) = base;
            let folded = outer.apply(self.at.0 - (b[0] * bx + b[1] * by), self.at.1 - (b[2] * bx + b[3] * by));
            if folded.0.is_finite() && folded.1.is_finite() {
                (at, base) = (folded, (0.0, 0.0));
            }
        }
        Xf {
            base,
            m: [
                a[0] * b[0] + a[1] * b[2],
                a[0] * b[1] + a[1] * b[3],
                a[2] * b[0] + a[3] * b[2],
                a[2] * b[1] + a[3] * b[3],
            ],
            at,
            rot: self.rot + outer.rot,
        }
    }
    fn det(&self) -> f64 {
        self.m[0] * self.m[3] - self.m[1] * self.m[2]
    }
    /// Each axis's largest entry and the determinant of the matrix with each axis divided by
    /// it, so a huge or tiny scale does not overflow or underflow when multiplied, and a tiny axis
    /// next to a huge one is not lost. None when an entry is not a number.
    fn normalized_det(&self) -> Option<(f64, f64, f64)> {
        let [a, b, c, d] = self.m;
        let (nx, ny) = (a.abs().max(c.abs()), b.abs().max(d.abs()));
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        if nx == 0.0 || ny == 0.0 {
            return Some((nx, ny, 0.0));
        }
        Some((nx, ny, (a / nx) * (d / ny) - (b / ny) * (c / nx)))
    }
    /// How lengths grow (the mean of the two axes' scales): radii and text heights.
    fn len_scale(&self) -> f64 {
        let Some((nx, ny, det)) = self.normalized_det() else {
            return self.det().abs().sqrt();
        };
        // Multiplied first where that stays in range, so a plain scale of 2 gives exactly 2.
        let both = nx * ny;
        if both.is_normal() {
            (both * det.abs()).sqrt()
        } else {
            nx.sqrt() * ny.sqrt() * det.abs().sqrt()
        }
    }
    /// Whether the placement mirrors, so arcs run the other way round; read from the normalized
    /// matrix so a tiny mirrored scale does not underflow to a determinant of -0.
    fn mirrors(&self) -> bool {
        self.normalized_det()
            .map_or_else(|| self.det() < 0.0, |(_, _, det)| det < 0.0)
    }
    /// Whether every direction grows alike (turns, mirrors and one scale), so a circle stays a
    /// circle. A placement scaled differently along x and y makes it an ellipse.
    fn keeps_circles(&self) -> bool {
        // Normalized first, so a tiny or huge scale does not underflow or overflow when squared.
        let big = self.m.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        if big == 0.0 || !big.is_finite() {
            return true;
        }
        let [a, b, c, d] = self.m.map(|v| v / big);
        let (x, y) = (a * a + c * c, b * b + d * d);
        let tol = 1e-9 * x.max(y);
        (x - y).abs() <= tol && (a * b + c * d).abs() <= tol
    }
    /// Where the direction at angle 0 points once placed, in degrees, written as close to the
    /// sum of the turns as possible so plain turns keep their angles as written.
    fn x_angle(&self) -> f64 {
        let a = self.m[2].atan2(self.m[0]).to_degrees();
        self.rot + normal_angle(a - self.rot)
    }
}

#[allow(clippy::too_many_arguments)]
/// Convert entities to page shapes (y flipped, scaled). Returns shapes and POINT positions.
fn shapes(
    d: &Drawing,
    ents: &[Entity],
    xf: Xf,
    scale: f64,
    depth: usize,
    skip_layer: &dyn Fn(&str) -> bool,
    hidden_text: &dyn Fn(&str) -> bool,
    out: &mut Vec<(String, Shape)>,
    points: &mut Vec<(String, Point)>,
    skipped: &mut BTreeMap<String, usize>,
    budget: &mut Budget,
) {
    if depth > MAX_NESTING {
        // Block nesting this deep is either a cycle or not worth drawing; say what is left out.
        if !ents.is_empty() {
            let deep = skipped.entry(TOO_DEEP.to_owned()).or_default();
            *deep = deep.saturating_add(ents.len());
        }
        return;
    }
    let p = |x: f64, y: f64| {
        let (x, y) = xf.apply(x, y);
        Point::new(x * scale, -y * scale)
    };
    let r_scale = xf.len_scale() * scale;
    // A circle or arc under a placement that stretches it: `unit` holds its points on the unit
    // circle, which are placed as the centre plus the placed radius vectors, so a huge centre and
    // radius that place within range never overflow on the way. Left out and counted when the
    // placed points are not numbers.
    let stretched = |e: &Entity, unit: &[(f64, f64)], closed: bool, skipped: &mut BTreeMap<String, usize>| {
        let flip = e.f_or(230, 1.0) < 0.0;
        let r = e.f(40);
        let (cx, cy) = (e.f(10), e.f(20));
        let center = if flip { p(-cx, cy) } else { p(cx, cy) };
        // The linear part of the placement on the page (y flipped), on a vector in the entity's
        // own coordinates.
        let lin = |dx: f64, dy: f64| {
            let dx = if flip { -dx } else { dx };
            let m = &xf.m;
            ((m[0] * dx + m[1] * dy) * scale, -(m[2] * dx + m[3] * dy) * scale)
        };
        let (u, v) = (lin(r, 0.0), lin(0.0, r));
        let pts: Vec<Point> = unit
            .iter()
            .map(|(c, s)| Point::new(center.x + c * u.0 + s * v.0, center.y + c * u.1 + s * v.1))
            .collect();
        // Angles that are not numbers give no points at all.
        if pts.len() < 2 || !pts.iter().all(|q| q.x.is_finite() && q.y.is_finite()) {
            *skipped.entry(STRETCHED_NOT_NUMBERS.to_owned()).or_default() += 1;
            return None;
        }
        polyline(pts, closed, false)
    };
    // Set after an invisible INSERT: the attributes that follow it in the list belong to it and
    // are left out with it, as on a page.
    let mut in_invisible_insert = false;
    for (i, e) in ents.iter().enumerate() {
        if budget.spent() {
            // This entity and every one after it at this level are left out.
            let over = skipped.entry(OVER_LIMIT.to_owned()).or_default();
            *over = over.saturating_add(ents.len() - i);
            return;
        }
        budget.entities -= 1;
        // Charged to the budget like any other entity, so a repeated block cannot walk them free.
        if e.kind == "ATTRIB" && in_invisible_insert {
            continue;
        }
        in_invisible_insert = e.kind == "INSERT" && e.f(60) as i64 == 1;
        let layer = e.layer();
        if skip_layer(&layer) {
            continue;
        }
        // Code 60 = 1: the entity is invisible, so it is not drawn (an INSERT draws nothing of
        // its block), except on the layers `hidden_text` names (a symbol's pin layers, where it
        // still marks or names a pin; an INSERT there is left out like anywhere else). A POINT
        // is never drawn and marks a pin on any layer, so it is kept whether shown or not.
        if e.f(60) as i64 == 1 && e.kind != "POINT" && (e.kind == "INSERT" || !hidden_text(&layer)) {
            continue;
        }
        // An extrusion pointing down (left by mirroring in AutoCAD) mirrors the entity's own
        // coordinate system in x. LINE, ELLIPSE and SPLINE are in world coordinates already.
        let flip = e.f_or(230, 1.0) < 0.0;
        let q = |x: f64, y: f64| if flip { p(-x, y) } else { p(x, y) };
        let shape = match e.kind.as_str() {
            "LINE" => {
                // Ends that are not numbers once placed (a coordinate near the limit times the
                // scale) leave the line out, and say so: the page could not be read back.
                let (a, b) = (p(e.f(10), e.f(20)), p(e.f(11), e.f(21)));
                if [a, b].iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                    Some(Shape::Line { a, b })
                } else {
                    *skipped.entry(LINE_NOT_NUMBERS.to_owned()).or_default() += 1;
                    None
                }
            }
            // Scaled differently along x and y, a circle is an ellipse: drawn by its points.
            "CIRCLE" if !xf.keeps_circles() => {
                // On a pin layer it marks a pin at its centre, which a symbol takes from the
                // points as it does for POINT; the outline is drawn on a page like any other.
                let at = q(e.f(10), e.f(20));
                if is_pin_layer(&layer) && at.x.is_finite() && at.y.is_finite() {
                    points.push((layer.clone(), at));
                }
                let (unit, closed) = ellipse_points((0.0, 0.0), (1.0, 0.0), 1.0, 0.0, std::f64::consts::TAU);
                stretched(e, &unit, closed, skipped)
            }
            "CIRCLE" => Some(Shape::Circle {
                center: q(e.f(10), e.f(20)),
                radius: e.f(40) * r_scale,
                filled: false,
            }),
            "ARC" if !xf.keeps_circles() => {
                let unit = arc_points((0.0, 0.0), 1.0, e.f(50), e.f(51), true);
                stretched(e, &unit, false, skipped)
            }
            "ARC" => {
                // Mirrored in x, the arc from s to e runs from 180 - e to 180 - s.
                let (s, en) = if flip {
                    (180.0 - e.f(51), 180.0 - e.f(50))
                } else {
                    (e.f(50), e.f(51))
                };
                // A mirroring placement turns the angle a into x_angle - a, so the arc runs the
                // other way round; any other placement turns it by x_angle.
                let turn = xf.x_angle();
                let (s, en) = if xf.mirrors() {
                    (turn - en, turn - s)
                } else {
                    (s + turn, en + turn)
                };
                Some(Shape::Arc {
                    center: q(e.f(10), e.f(20)),
                    radius: e.f(40) * r_scale,
                    start: -en,
                    end: -s,
                })
            }
            "LWPOLYLINE" => {
                // Vertices in order, each with the bulge (code 42) of the segment it starts: a
                // bulged segment is an arc, sampled in the entity's own coordinates.
                let mut vs = vertices(e);
                vs.retain(|((x, y), _)| x.is_finite() && y.is_finite());
                let closed = (e.f(70) as i64) & 1 == 1;
                let raw = if vs.iter().any(|(_, b)| b.abs() >= 1e-9) {
                    bulged(&vs, closed)
                } else {
                    Ok(vs.iter().map(|(p, _)| *p).collect())
                };
                // Bulges that would give too many points, a bulge that gives no arc, or points
                // that are not numbers once placed (a huge INSERT scale), leave the polyline
                // out, and say so.
                let pts = raw.map(|r| r.into_iter().map(|(x, y)| q(x, y)).collect::<Vec<Point>>());
                match pts {
                    Err(BulgeError::TooManyPoints) => {
                        *skipped.entry(POLYLINE_TOO_MANY_POINTS.to_owned()).or_default() += 1;
                        None
                    }
                    Ok(pts) if pts.len() < 2 => None,
                    Ok(pts) if pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()) => Some(Shape::Polyline {
                        points: pts,
                        closed,
                        filled: false,
                    }),
                    _ => {
                        *skipped.entry(POLYLINE_NOT_NUMBERS.to_owned()).or_default() += 1;
                        None
                    }
                }
            }
            "LEADER" => {
                // Vertices from the repeated 10/20 codes. A spline path (72 = 1) is drawn
                // straight through the same vertices.
                let all = vertices(e);
                let vs: Vec<(f64, f64)> = all
                    .iter()
                    .map(|(p, _)| *p)
                    .filter(|(x, y)| x.is_finite() && y.is_finite())
                    .collect();
                let pts: Vec<Point> = vs.iter().map(|&(x, y)| q(x, y)).collect();
                if pts.len() < 2 || !pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                    *skipped.entry("LEADER".to_owned()).or_default() += 1;
                    None
                } else {
                    // Drawn without its vertices that are not numbers: say how many.
                    if all.len() > vs.len() {
                        *skipped.entry(LEADER_BAD_VERTICES.to_owned()).or_default() += all.len() - vs.len();
                    }
                    put(
                        out,
                        layer.clone(),
                        Shape::Polyline {
                            points: pts,
                            closed: false,
                            filled: false,
                        },
                        budget,
                        skipped,
                    );
                    // 71 = 1: a filled arrow head with its tip on the first vertex, pointing
                    // along the first segment, AutoCAD's metric default size (2.5 long, 0.83
                    // wide), made in the entity's own coordinates so a placement scales it.
                    let (x0, y0) = vs[0];
                    let next = vs.iter().find(|&&(x, y)| (x - x0).hypot(y - y0) > 1e-9);
                    match next {
                        Some(&(x1, y1)) if e.f(71) as i64 == 1 => {
                            let len = (x1 - x0).hypot(y1 - y0);
                            let (dx, dy) = ((x1 - x0) / len, (y1 - y0) / len);
                            let (bx, by) = (x0 + 2.5 * dx, y0 + 2.5 * dy);
                            let (hx, hy) = (-dy * 0.415, dx * 0.415);
                            let head = vec![q(x0, y0), q(bx + hx, by + hy), q(bx - hx, by - hy)];
                            if head.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                                polyline(head, true, true)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                }
            }
            "ELLIPSE" => {
                // The minor axis is the extrusion turned onto the major one, so a downward
                // extrusion runs the parameter the other way round.
                let ratio = e.f_or(40, 1.0);
                let (pts, closed) = ellipse_points(
                    (e.f(10), e.f(20)),
                    (e.f(11), e.f(21)),
                    if flip { -ratio } else { ratio },
                    e.f_or(41, 0.0),
                    e.f_or(42, std::f64::consts::TAU),
                );
                polyline(pts.into_iter().map(|(x, y)| p(x, y)).collect(), closed, false)
            }
            "SPLINE" => {
                let (pts, closed, shape) = spline_points(e);
                // Placed on the page, every sample must still be a number (a huge scale could
                // overflow a curve that bulges past its points).
                let placed: Vec<Point> = pts.into_iter().map(|(x, y)| p(x, y)).collect();
                let numbers = placed.iter().all(|q| q.x.is_finite() && q.y.is_finite());
                let drawn = if numbers { polyline(placed, closed, false) } else { None };
                // Knots that make no curve (wrong count or degree, an empty interval) or fit points
                // that could not be interpolated: the points are still joined, and said; a spline
                // with too few points to join is said too.
                let note = match (&drawn, shape) {
                    (None, _) if !numbers => Some(SPLINE_NOT_NUMBERS),
                    (None, _) => Some(SPLINE_TOO_FEW),
                    (Some(_), SplineShape::KnotsNoCurve) => Some(SPLINE_NOT_CURVE),
                    (Some(_), SplineShape::FitNotInterpolated) => Some(SPLINE_FIT_FAILED),
                    (Some(_), SplineShape::Curve) => None,
                };
                if let Some(note) = note {
                    *skipped.entry(note.to_owned()).or_default() += 1;
                }
                drawn
            }
            "HATCH" => {
                let mut solid = e.get(2).is_some_and(|n| n.trim().eq_ignore_ascii_case("SOLID")) || e.f(70) as i64 == 1;
                // A loop whose points are not all numbers, in the drawing or once placed on the
                // page (a huge radius or scale), is left out and counted. A solid hatch that lost
                // one is drawn as outlines: the lost loop may have been a hole.
                let placed = |(x, y): (f64, f64)| {
                    let pt = q(x, y);
                    x.is_finite() && y.is_finite() && pt.x.is_finite() && pt.y.is_finite()
                };
                let (all_loops, too_many) = hatch_loops(e);
                // A loop whose bulges would give too many points is left out before its points
                // are made, and counted: a solid hatch that lost one is drawn as outlines too.
                if too_many > 0 {
                    *skipped.entry(HATCH_TOO_MANY_POINTS.to_owned()).or_default() += 1;
                    solid = false;
                }
                let (loops, bad): (Vec<_>, Vec<_>) = all_loops
                    .into_iter()
                    .partition(|(lp, _)| lp.iter().all(|pt| placed(*pt)));
                let (loops, fit_failed): (Vec<_>, Vec<usize>) = loops.into_iter().unzip();
                if !bad.is_empty() {
                    *skipped.entry(HATCH_NOT_NUMBERS.to_owned()).or_default() += 1;
                    solid = false;
                }
                // Islands inside a solid fill stay open: each is cut into the loop around it.
                // Style (75): 0 fills every other level, 1 only the outermost area, 2 ignores
                // islands.
                let style = hatch_style(e);
                // Spline edges joined straight are said only for loops that are drawn: placed,
                // and kept by the fill style.
                let mut drawn_failed: usize = fit_failed.iter().sum();
                let (outlines, filled) = if solid {
                    match with_holes_kept(&loops, style) {
                        Some((o, kept)) => {
                            drawn_failed = fit_failed.iter().zip(&kept).filter(|(_, k)| **k).map(|(n, _)| n).sum();
                            (o, true)
                        }
                        None => {
                            // Too many holes to cut in: the boundaries, not a wrong fill.
                            *skipped.entry(HATCH_UNFILLED.to_owned()).or_default() += 1;
                            (loops, false)
                        }
                    }
                } else {
                    (loops, false)
                };
                if drawn_failed > 0 {
                    *skipped.entry(SPLINE_FIT_FAILED.to_owned()).or_default() += drawn_failed;
                }
                for lp in outlines {
                    if let Some(s) = polyline(lp.into_iter().map(|(x, y)| q(x, y)).collect(), true, filled) {
                        put(out, layer.clone(), s, budget, skipped);
                    }
                }
                None
            }
            // Code 70 bit 1 on an attribute: invisible, so not drawn (and not a skipped entity),
            // except on the layers `hidden_text` names (a symbol's pin layers: it names a pin).
            "ATTRIB" if (e.f(70) as i64) & 1 != 0 && !hidden_text(&layer) => None,
            "TEXT" | "MTEXT" | "ATTRIB" => {
                let raw = e.get(1).unwrap_or("");
                let text = if e.kind == "MTEXT" {
                    // A text over 250 characters comes as code 3 chunks before the last one
                    // (code 1): joined first, so a code split across two chunks still reads.
                    let mut whole: String = e
                        .codes
                        .iter()
                        .filter(|(c, _)| *c == 3)
                        .map(|(_, v)| v.as_str())
                        .collect();
                    whole.push_str(raw);
                    mtext_plain(&whole)
                } else {
                    special_codes(raw)
                };
                let ((x, y), align, angle) = text_anchor(e);
                // TEXT and ATTRIB sit in their own (perhaps mirrored) coordinates, with the
                // rotation measured there; MTEXT's point is in world coordinates already.
                let (at, angle) = if e.kind == "MTEXT" {
                    (p(x, y), angle)
                } else {
                    (q(x, y), if flip { 180.0 - angle } else { angle })
                };
                (!text.trim().is_empty()).then(|| Shape::Text {
                    at,
                    text,
                    height: (e.f_or(40, 2.5) * r_scale).max(0.5),
                    align,
                    // Rotation in degrees, counter-clockwise; a turned block turns it too.
                    angle: normal_angle(angle + xf.rot),
                })
            }
            // A mask: its clip boundary, filled with the paper's colour (#2044).
            "WIPEOUT" => {
                let pts: Option<Vec<Point>> = wipeout_outline(e).map(|o| o.into_iter().map(|(x, y)| q(x, y)).collect());
                match pts {
                    Some(points) if points.len() >= 3 && points.iter().all(|p| p.x.is_finite() && p.y.is_finite()) => {
                        Some(Shape::Mask { points, over: false })
                    }
                    _ => {
                        *skipped.entry(WIPEOUT_NOT_NUMBERS.to_owned()).or_default() += 1;
                        None
                    }
                }
            }
            // A picture over the image's rectangle, its file as the image definition names it
            // (#2061): the page import finds that file and copies it into the project. An IMAGE
            // whose definition is not in the file is counted as not read.
            "IMAGE" => match e.get(340).and_then(|h| d.images.get(&h.trim().to_uppercase())) {
                None => {
                    *skipped.entry("IMAGE".to_owned()).or_default() += 1;
                    None
                }
                Some(file) => {
                    let corners: Option<Vec<Point>> =
                        image_corners(e).map(|c| c.into_iter().map(|(x, y)| q(x, y)).collect());
                    match corners {
                        Some(c) if c.iter().all(|p| p.x.is_finite() && p.y.is_finite()) => {
                            let fold = |f: fn(f64, f64) -> f64, pick: fn(&Point) -> f64| {
                                c.iter().map(pick).reduce(f).unwrap_or_default()
                            };
                            let min = Point::new(fold(f64::min, |p| p.x), fold(f64::min, |p| p.y));
                            let max = Point::new(fold(f64::max, |p| p.x), fold(f64::max, |p| p.y));
                            // A page picture stays upright: a turned or slanted one is placed over
                            // the rectangle around it, and said. Its corners alone do not tell a
                            // quarter or half turn (or a mirrored one) from an upright picture, so
                            // its sides, once placed (a turned or mirrored block included), must also run the
                            // page's way: the width to the right, the height up (page y runs down).
                            let boxed = c.iter().all(|p| {
                                ((p.x - min.x).abs() < 1e-6 || (p.x - max.x).abs() < 1e-6)
                                    && ((p.y - min.y).abs() < 1e-6 || (p.y - max.y).abs() < 1e-6)
                            });
                            let along = |side: Option<&Point>, way: (f64, f64)| {
                                let (Some(o), Some(side)) = (c.first(), side) else {
                                    return true;
                                };
                                let a = (side.x - o.x, side.y - o.y);
                                let la = a.0.hypot(a.1);
                                // A side of no length (or a place too far out to tell) has no way.
                                if !(la > 0.0 && la.is_finite()) {
                                    return true;
                                }
                                a.0 * way.0 + a.1 * way.1 > 0.0 && (a.0 * way.1 - a.1 * way.0).abs() <= 1e-6 * la
                            };
                            let upright = boxed && along(c.get(1), (1.0, 0.0)) && along(c.get(3), (0.0, -1.0));
                            if !upright {
                                *skipped.entry(IMAGE_TURNED.to_owned()).or_default() += 1;
                            }
                            Some(Shape::Picture {
                                min,
                                max,
                                file: file.clone(),
                            })
                        }
                        _ => {
                            *skipped.entry(IMAGE_NOT_NUMBERS.to_owned()).or_default() += 1;
                            None
                        }
                    }
                }
            },
            "SOLID" | "TRACE" => {
                // Corners in the order 1, 2, 4, 3: the third and fourth make a "Z".
                let mut pts = vec![q(e.f(10), e.f(20)), q(e.f(11), e.f(21)), q(e.f(13), e.f(23))];
                let third = q(e.f(12), e.f(22));
                if pts.last().is_none_or(|l| l.distance(third) > 1e-9) {
                    pts.push(third);
                }
                polyline(pts, true, true)
            }
            "POINT" => {
                let at = p(e.f(10), e.f(20));
                if at.x.is_finite() && at.y.is_finite() {
                    points.push((layer.clone(), at));
                } else {
                    let left_out = skipped.entry(PLACED_NOT_NUMBERS.to_owned()).or_default();
                    *left_out = left_out.saturating_add(1);
                }
                None
            }
            "INSERT" => {
                if let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) {
                    // The block's base point goes on the insertion point. An array (MINSERT):
                    // one copy per column and row, the spacings along the block's own turned
                    // axes (not scaled), as AutoCAD draws it.
                    let copies = BlockCopies::of(d, name, e);
                    let cells = copies.len();
                    // The placement of a copy, inside the outer placement. A copy placed past
                    // the range of numbers is not refused here: its shapes are, one by one, and
                    // each copy takes from the budget like any other.
                    let cell_xf = |cell: usize| copies.copy(cell, &xf);
                    // Copies too deep would only be turned away, without taking from the
                    // budget: counted at once instead of one by one.
                    let too_deep = depth + 1 > MAX_NESTING;
                    if too_deep {
                        let deep = skipped.entry(TOO_DEEP.to_owned()).or_default();
                        *deep = deep.saturating_add(cells.saturating_mul(inner.len()));
                    }
                    for cell in 0..if too_deep { 0 } else { cells } {
                        if budget.spent() {
                            // The copies not drawn are counted like the entities in them.
                            let over = skipped.entry(OVER_LIMIT.to_owned()).or_default();
                            *over = over.saturating_add((cells - cell).saturating_mul(inner.len()));
                            break;
                        }
                        let ixf = cell_xf(cell);
                        shapes(
                            d,
                            inner,
                            ixf,
                            scale,
                            depth + 1,
                            skip_layer,
                            hidden_text,
                            out,
                            points,
                            skipped,
                            budget,
                        );
                        if inner.is_empty() {
                            // An empty block draws nothing however many copies it has.
                            break;
                        }
                    }
                } else {
                    // A cut-down file or an xref: the block is not here to draw.
                    // The name goes into a warning a terminal shows: no control characters.
                    // Cut to a short length first: an array can visit this INSERT many times.
                    let name: String = e
                        .get(2)
                        .unwrap_or_default()
                        .chars()
                        .take(MISSING_BLOCK_NAME_LEN)
                        .map(|c| if c.is_control() { '?' } else { c })
                        .collect();
                    let name = name.trim();
                    *skipped.entry(format!("{MISSING_BLOCK}{name}")).or_default() += 1;
                }
                None
            }
            // A dimension is drawn by its (anonymous) block, placed as it is.
            "DIMENSION" if e.get(2).and_then(|n| d.block(n)).is_some() => {
                if let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) {
                    // Placed by its base point like any block (normally (0, 0) for a dimension).
                    let dxf = BlockCopies::of(d, name, e).copy(0, &xf);
                    shapes(
                        d,
                        inner,
                        dxf,
                        scale,
                        depth + 1,
                        skip_layer,
                        hidden_text,
                        out,
                        points,
                        skipped,
                        budget,
                    );
                }
                None
            }
            // Attribute templates of a block (their values come with the INSERT) and paper-space
            // viewports, which draw nothing themselves.
            "ATTDEF" | "VIEWPORT" => None,
            other => {
                // The kind is the file's own text, so it can name a key already counted in bulk.
                let left_out = skipped.entry(other.to_owned()).or_default();
                *left_out = left_out.saturating_add(1);
                None
            }
        };
        match shape {
            // Placed past the range of numbers (a huge block placement plus a huge coordinate),
            // or a size that is not a number once placed (a radius or text height near the limit
            // times the scale): a page file could not hold it, so it is left out and said.
            Some(s) if !finite_shape(&s) => {
                // A pin circle too big to draw still marks its pin when its centre is in range,
                // as a stretched one does; the outline is what is left out.
                if let Shape::Circle { center, .. } = &s
                    && is_pin_layer(&layer)
                    && center.x.is_finite()
                    && center.y.is_finite()
                {
                    points.push((layer.clone(), *center));
                }
                let key = if finite_points(&s) {
                    NOT_NUMBERS_PLACED
                } else {
                    PLACED_NOT_NUMBERS
                };
                let left_out = skipped.entry(key.to_owned()).or_default();
                *left_out = left_out.saturating_add(1);
            }
            Some(s) => put(out, layer, s, budget, skipped),
            None => {}
        }
    }
}

/// Whether every point of `s` (its ends, corners, centre or anchor) is a number; its sizes and
/// angles are not looked at.
fn finite_points(s: &Shape) -> bool {
    let pt = |p: &Point| p.x.is_finite() && p.y.is_finite();
    match s {
        Shape::Line { a, b }
        | Shape::Rect { min: a, max: b }
        | Shape::Picture { min: a, max: b, .. }
        | Shape::Dimension { a, b, .. } => pt(a) && pt(b),
        Shape::Polyline { points, .. } | Shape::Mask { points, .. } => points.iter().all(pt),
        Shape::Circle { center, .. } | Shape::Arc { center, .. } => pt(center),
        Shape::Text { at, .. } => pt(at),
    }
}

/// Whether every coordinate and size of `s` is a number.
fn finite_shape(s: &Shape) -> bool {
    let pt = |p: &Point| p.x.is_finite() && p.y.is_finite();
    match s {
        Shape::Line { a, b } | Shape::Rect { min: a, max: b } | Shape::Picture { min: a, max: b, .. } => pt(a) && pt(b),
        Shape::Polyline { points, .. } | Shape::Mask { points, .. } => points.iter().all(pt),
        Shape::Circle { center, radius, .. } => pt(center) && radius.is_finite(),
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => pt(center) && radius.is_finite() && start.is_finite() && end.is_finite(),
        Shape::Text { at, height, angle, .. } => pt(at) && height.is_finite() && angle.is_finite(),
        Shape::Dimension { a, b, offset, height } => pt(a) && pt(b) && offset.is_finite() && height.is_finite(),
    }
}

/// The vertices of an LWPOLYLINE or LEADER in order, from the repeated 10/20 codes, each with
/// the bulge (code 42) of the segment it starts. A coordinate that is not a number is NaN.
fn vertices(e: &Entity) -> Vec<((f64, f64), f64)> {
    let mut vs: Vec<((f64, f64), f64)> = Vec::new();
    for (code, v) in &e.codes {
        let n = v.trim().parse::<f64>().unwrap_or(f64::NAN);
        match (*code, vs.last_mut()) {
            (10, _) => vs.push(((n, f64::NAN), 0.0)),
            (20, Some(last)) => last.0.1 = n,
            (42, Some(last)) if n.is_finite() => last.1 = n,
            _ => {}
        }
    }
    vs
}

/// The outline of a WIPEOUT in the entity's own coordinates. Its clip boundary points (14/24,
/// repeated) are pixel coordinates of an image of 13/23 pixels whose pixel 0,0 is the top left
/// one, centred on its pixel: with the insertion point 10/20 and the U and V vectors 11/21 and
/// 12/22 (one pixel's width and height), pixel (px, py) is at
/// `insert + u (px + 0.5) + v (height - py - 0.5)`. A rectangle boundary (71 = 1, or two points)
/// gives two opposite corners. The mapping follows how ezdxf places a WIPEOUT's boundary
/// (inferred, not from the DXF reference, which leaves it out); it puts a WIPEOUT of size 1 x 1
/// with corners (-0.5, -0.5) and (0.5, 0.5) over insert to insert + u + v.
///
/// `None` when a placement value (10/20, 11/21, 12/22, 23) is given but is not a number, or a
/// boundary point is not numbers: the whole WIPEOUT is left out rather than drawn somewhere
/// else or with a corner dropped. An absent placement value takes its default (0, or 1 pixel
/// high).
fn wipeout_outline(e: &Entity) -> Option<Vec<(f64, f64)>> {
    let mut boundary: Vec<(f64, f64)> = Vec::new();
    for (code, v) in &e.codes {
        let n = v.trim().parse::<f64>().unwrap_or(f64::NAN);
        match (*code, boundary.last_mut()) {
            (14, _) => boundary.push((n, f64::NAN)),
            (24, Some(last)) => last.1 = n,
            _ => {}
        }
    }
    if let [a, b] = boundary[..] {
        boundary = vec![a, (b.0, a.1), b, (a.0, b.1)];
    }
    let given = |code: i32, d: f64| match e.get(code) {
        None => Some(d),
        Some(v) => v.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
    };
    let (ix, iy) = (given(10, 0.0)?, given(20, 0.0)?);
    let (ux, uy, vx, vy) = (given(11, 0.0)?, given(21, 0.0)?, given(12, 0.0)?, given(22, 0.0)?);
    let height = given(23, 1.0)?;
    boundary
        .into_iter()
        .map(|(px, py)| {
            let (a, b) = (px + 0.5, height - py - 0.5);
            let (x, y) = (ix + ux * a + vx * b, iy + uy * a + vy * b);
            (x.is_finite() && y.is_finite()).then_some((x, y))
        })
        .collect()
}

/// The four corners of an IMAGE in the entity's own coordinates: from the insertion point
/// 10/20 (the lower left corner of the picture) along the U vector 11/21 (one pixel's width)
/// times the width in pixels 13 and the V vector 12/22 (one pixel's height) times the height
/// in pixels 23, as the DXF reference gives IMAGE. `None` when a value is given but is not a
/// number; an absent one takes its default (0, or 1 pixel).
fn image_corners(e: &Entity) -> Option<Vec<(f64, f64)>> {
    let given = |code: i32, d: f64| match e.get(code) {
        None => Some(d),
        Some(v) => v.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
    };
    let (ix, iy) = (given(10, 0.0)?, given(20, 0.0)?);
    let (ux, uy, vx, vy) = (given(11, 0.0)?, given(21, 0.0)?, given(12, 0.0)?, given(22, 0.0)?);
    let (w, h) = (given(13, 1.0)?, given(23, 1.0)?);
    let (u, v) = ((ux * w, uy * w), (vx * h, vy * h));
    let corners = vec![
        (ix, iy),
        (ix + u.0, iy + u.1),
        (ix + u.0 + v.0, iy + u.1 + v.1),
        (ix + v.0, iy + v.1),
    ];
    corners
        .iter()
        .all(|(x, y)| x.is_finite() && y.is_finite())
        .then_some(corners)
}

/// How many steps [`covers_a_placed_symbol`] may take over a whole drawing: one per symbol
/// looked at, one per outline edge tested, and one per block copy, block member and outline
/// point looked into (see [`mask_outlines`]). A drawing of many symbols and many masks would
/// otherwise test every symbol against every mask; once this runs out, later masks are not
/// checked, the warning counts only the masks found before, and the import says the check
/// stopped.
const MASK_COVER_WORK: usize = 10_000_000;

/// How many entities [`symbol_extent`] may draw over a whole import to find the extents of the
/// placed symbols' blocks. Each block is drawn once; once this runs out, a symbol whose block
/// was not measured yet stands for its insertion point alone.
const SYMBOL_EXTENT_WORK: usize = 1_000_000;

/// Where a placed symbol lies, in the file's coordinates: the four corners of its block's
/// extent placed as the INSERT copy at `at` places it (scale, turn, mirror and base point), or
/// the insertion point alone when the block is not in the file, draws nothing (POINTs alone
/// do not count), or was not measured in full within [`SYMBOL_EXTENT_WORK`] (#2134). `extents` remembers each block's extent in
/// its own coordinates; `budget` is the entities left to draw for them.
fn symbol_extent(
    d: &Drawing,
    e: &Entity,
    at: (f64, f64),
    extents: &mut BTreeMap<String, Option<Extent>>,
    budget: &mut Budget,
) -> Vec<(f64, f64)> {
    let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) else {
        return vec![at];
    };
    let extent = *extents.entry(name.clone()).or_insert_with(|| {
        if budget.spent() {
            return None;
        }
        let mut skipped = BTreeMap::new();
        // POINTs are not counted: a block of points alone draws nothing.
        let (drawn, _) = draw(d, inner, &mut skipped, budget);
        // Drawn only in part when the work ran out: a part could miss where a mask is, so the
        // insertion point stands for it instead (#2146 review).
        if skipped.contains_key(OVER_LIMIT) {
            return None;
        }
        // Drawn with y down: turned back to the file's y up.
        let corners = drawn
            .iter()
            .flat_map(|(_, s)| {
                let (a, b) = s.bounds();
                [a, b]
            })
            .map(|p| (p.x, -p.y));
        let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
        for (x, y) in corners {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        [lo.0, lo.1, hi.0, hi.1]
            .iter()
            .all(|v| v.is_finite())
            .then_some((lo, hi))
    });
    let Some((lo, hi)) = extent else {
        return vec![at];
    };
    let base = Xf::from_base(d.bases.get(name).copied().unwrap_or_default());
    let xf = base.then(&Xf::insert(at, e.f_or(41, 1.0), e.f_or(42, 1.0), e.f(50)));
    let corners: Vec<(f64, f64)> = [(lo.0, lo.1), (hi.0, lo.1), (hi.0, hi.1), (lo.0, hi.1)]
        .iter()
        .map(|&(x, y)| xf.apply(x, y))
        .collect();
    if corners.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        corners
    } else {
        vec![at]
    }
}

/// A box in a block's own coordinates: (lowest x and y, highest x and y).
type Extent = ((f64, f64), (f64, f64));

/// Whether two outlines overlap: a corner of one inside the other, or an edge of one crossing
/// an edge of the other.
fn outlines_overlap(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    a.iter().any(|&p| inside(p, b))
        || b.iter().any(|&p| inside(p, a))
        || loop_edges(a).any(|(p, q)| loop_edges(b).any(|(c, d)| crosses(p, q, c, d)))
}

/// The box around some points: (lowest x and y, highest x and y).
fn box_of(points: &[(f64, f64)]) -> ((f64, f64), (f64, f64)) {
    let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for &(x, y) in points {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    (lo, hi)
}

/// Whether a mask covers a symbol placed before it in the file (#2085). A placed symbol is
/// drawn over all graphics on the canvas and in the exports, so such a mask, which hides the
/// symbol in the source drawing, ends up below it: the import says so. Each symbol in `placed`
/// is where it lies ([`symbol_extent`]): its block's extent, so a mask over part of its drawing
/// away from the insertion point counts (#2134), or its insertion point alone. The mask is
/// a WIPEOUT, or an INSERT or DIMENSION of a block holding one (#2107), each WIPEOUT placed as
/// the block reference draws it (see [`mask_outlines`]). An outline is mirrored as it is drawn
/// when the WIPEOUT's extrusion points down (code 230 = -1). `work` is the steps left (see
/// [`MASK_COVER_WORK`]); `None` when they run out before the answer is known, so the check is
/// incomplete. `masks` remembers which blocks hold a mask (see [`holds_a_mask`]).
fn covers_a_placed_symbol(
    d: &Drawing,
    e: &Entity,
    placed: &[Vec<(f64, f64)>],
    work: &mut usize,
    masks: &mut BTreeMap<(String, usize), bool>,
) -> Option<bool> {
    if placed.is_empty() {
        return Some(false);
    }
    // Each outline is tested as it is placed, so a huge array keeps no more than one.
    let mut covers = |outline: &[(f64, f64)], work: &mut usize| -> Option<bool> {
        let (lo, hi) = box_of(outline);
        for symbol in placed {
            *work = work.checked_sub(1)?;
            let (slo, shi) = box_of(symbol);
            if slo.0 > hi.0 || shi.0 < lo.0 || slo.1 > hi.1 || shi.1 < lo.1 {
                continue;
            }
            if let [point] = symbol.as_slice() {
                *work = work.checked_sub(outline.len())?;
                if inside(*point, outline) {
                    return Some(true);
                }
                continue;
            }
            // Corners in each other, and each edge pair.
            *work = work.checked_sub(3 * symbol.len() * outline.len())?;
            if outlines_overlap(symbol, outline) {
                return Some(true);
            }
        }
        Some(false)
    };
    mask_outlines(d, e, &Xf::ID, 0, work, masks, &mut covers)
}

/// What [`mask_outlines`] hands each outline to, with the steps left: `Some(true)` stops.
type OutlineCheck<'a> = dyn FnMut(&[(f64, f64)], &mut usize) -> Option<bool> + 'a;

/// Each outline of the masks `e` draws, in the file's coordinates under the placement `xf`,
/// handed to `visit` as it is placed: a WIPEOUT's clip boundary, or those of the WIPEOUTs in
/// the block an INSERT (one per array copy) or DIMENSION places (#2107). Invisible entities
/// (code 60 = 1) draw none, nor does a block nested deeper than the drawing goes. Each block
/// copy and each block member looked into, and each outline point placed, takes a step of
/// `work`; `None` when it runs out. An outline whose points are not numbers once placed is
/// left out. `Some(true)` as soon as `visit` answers true, and nothing more is placed.
fn mask_outlines(
    d: &Drawing,
    e: &Entity,
    xf: &Xf,
    depth: usize,
    work: &mut usize,
    masks: &mut BTreeMap<(String, usize), bool>,
    visit: &mut OutlineCheck<'_>,
) -> Option<bool> {
    if e.f(60) as i64 == 1 {
        return Some(false);
    }
    match e.kind.as_str() {
        "WIPEOUT" => {
            let flip = e.f_or(230, 1.0) < 0.0;
            let Some(outline) = wipeout_outline(e).filter(|o| o.len() >= 3) else {
                return Some(false);
            };
            *work = work.checked_sub(outline.len())?;
            let placed: Vec<(f64, f64)> = outline
                .into_iter()
                .map(|(x, y)| xf.apply(if flip { -x } else { x }, y))
                .collect();
            if placed.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
                return visit(&placed, work);
            }
        }
        "INSERT" | "DIMENSION" => {
            if depth >= MAX_NESTING || !holds_a_mask(d, e, depth, masks) {
                return Some(false);
            }
            let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) else {
                return Some(false);
            };
            // As [`shapes`] places each copy of an array; a DIMENSION places its block once.
            let copies = BlockCopies::of(d, name, e);
            for cell in 0..copies.len() {
                *work = work.checked_sub(1)?;
                let copy = copies.copy(cell, xf);
                for i in inner {
                    *work = work.checked_sub(1)?;
                    if holds_a_mask(d, i, depth + 1, masks)
                        && mask_outlines(d, i, &copy, depth + 1, work, masks, visit)?
                    {
                        return Some(true);
                    }
                }
            }
        }
        _ => {}
    }
    Some(false)
}

/// Whether `e` draws a mask: a visible WIPEOUT, or an INSERT or DIMENSION of a block holding
/// one within the nesting [`shapes`] draws (#2107). Each block is looked into once per depth it
/// is reached at (`seen`), since one reached deeper may hold a mask only past the nesting
/// limit; a block within itself holds none it has not shown already.
fn holds_a_mask(d: &Drawing, e: &Entity, depth: usize, seen: &mut BTreeMap<(String, usize), bool>) -> bool {
    if e.f(60) as i64 == 1 {
        return false;
    }
    match e.kind.as_str() {
        "WIPEOUT" => true,
        "INSERT" | "DIMENSION" => {
            let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) else {
                return false;
            };
            let key = (name.clone(), depth);
            if let Some(&known) = seen.get(&key) {
                return known;
            }
            if depth >= MAX_NESTING {
                return false;
            }
            seen.insert(key.clone(), false);
            let holds = inner.iter().any(|i| holds_a_mask(d, i, depth + 1, seen));
            seen.insert(key, holds);
            holds
        }
        _ => false,
    }
}

/// Whether an entity hides what is drawn under it other than by a top-level mask: a fill
/// (SOLID, TRACE, HATCH), a picture (IMAGE), or an INSERT or DIMENSION of a block holding one
/// or a mask. Top-level WIPEOUTs are checked by their outlines instead (#2107). Each block is
/// looked into once (`seen`); a block nested too deep, or within itself, is taken to hide (#2101).
fn hides_under(d: &Drawing, e: &Entity, depth: usize, seen: &mut BTreeMap<String, bool>) -> bool {
    match e.kind.as_str() {
        "SOLID" | "TRACE" | "HATCH" | "IMAGE" => true,
        // A mask in a block is checked by its outline for the symbols placed before it, but
        // only by insertion point: one followed by any symbol keeps the masks before it under
        // the symbols, as a fill does (#2107 review).
        "WIPEOUT" => depth > 0,
        // A dimension is drawn by its block too (its arrow heads are often SOLIDs).
        "INSERT" | "DIMENSION" => {
            let Some((name, inner)) = e.get(2).and_then(|n| d.block(n)) else {
                return false;
            };
            if let Some(&known) = seen.get(name) {
                return known;
            }
            if depth >= 8 {
                return true;
            }
            // Within itself until it is known.
            seen.insert(name.clone(), true);
            let hides = inner
                .iter()
                .any(|i| i.f(60) as i64 != 1 && hides_under(d, i, depth + 1, seen));
            seen.insert(name.clone(), hides);
            hides
        }
        _ => false,
    }
}

/// A polyline of at least two points, or nothing.
fn polyline(points: Vec<Point>, closed: bool, filled: bool) -> Option<Shape> {
    (points.len() >= 2).then_some(Shape::Polyline { points, closed, filled })
}

/// Segments per full turn when an ellipse or arc is sampled.
const TURN_STEPS: f64 = 72.0;

/// A sweep brought into (0, `full`]: a whole number of turns is one full turn. `None` when it is
/// not a number.
/// Where a TEXT, ATTRIB or MTEXT hangs, how it is aligned there, and its rotation in degrees.
///
/// MTEXT: the attachment point (71, 1 to 9) runs left, centre, right on each row; the rotation
/// is code 50, or the direction 11/21 when there is no 50. Code 72 is the drawing direction.
///
/// TEXT and ATTRIB: the alignment is code 72 (1 and 4 centre, 2 right). A justified text
/// (72 = 1, 2 or 4, or a vertical alignment: 73 on TEXT, 74 on ATTRIB) sits on its second
/// point 11/21 when one is given; 10/20 is the left baseline start, which some writers leave
/// at 0,0.
fn text_anchor(e: &Entity) -> ((f64, f64), Align, f64) {
    let at = (e.f(10), e.f(20));
    if e.kind == "MTEXT" {
        let align = match e.f_or(71, 1.0) as i64 {
            a @ 1..=9 => match (a - 1) % 3 {
                1 => Align::Center,
                2 => Align::Right,
                _ => Align::Left,
            },
            _ => Align::Left,
        };
        let angle = match e.get(50) {
            Some(_) => e.f(50),
            None if e.get(11).is_some() && (e.f(11) != 0.0 || e.f(21) != 0.0) => e.f(21).atan2(e.f(11)).to_degrees(),
            None => 0.0,
        };
        return (at, align, angle);
    }
    let h = e.f(72) as i64;
    let align = match h {
        1 | 4 => Align::Center,
        2 => Align::Right,
        _ => Align::Left,
    };
    // Vertical alignment: 73 on TEXT, 74 on ATTRIB (where 73 is the field length).
    let vertical = if e.kind == "TEXT" { e.f(73) } else { e.f(74) };
    let justified = matches!(h, 1 | 2 | 4) || vertical as i64 != 0;
    let at = if justified && e.get(11).is_some() {
        (e.f(11), e.f(21))
    } else {
        at
    };
    (at, align, e.f(50))
}

fn turn(sweep: f64, full: f64) -> Option<f64> {
    if !sweep.is_finite() {
        return None;
    }
    let r = sweep.rem_euclid(full);
    Some(if r <= 1e-12 * full { full } else { r })
}

/// Points along an ellipse (DXF coordinates): centre, end of the major axis relative to the
/// centre, minor/major ratio and the start and end parameters in radians. A full ellipse comes
/// back closed, without repeating its first point.
fn ellipse_points(c: (f64, f64), major: (f64, f64), ratio: f64, t0: f64, t1: f64) -> (Vec<(f64, f64)>, bool) {
    let minor = (-major.1 * ratio, major.0 * ratio);
    // File angles can be anything: bring the sweep into (0, one turn].
    let Some(sweep) = turn(t1 - t0, std::f64::consts::TAU) else {
        return (Vec::new(), false);
    };
    // A huge start angle would swallow the small steps added to it.
    let t0 = t0.rem_euclid(std::f64::consts::TAU);
    let full = sweep >= std::f64::consts::TAU - 1e-9;
    let n = ((TURN_STEPS * sweep / std::f64::consts::TAU).ceil() as usize).max(4);
    let at = |t: f64| {
        let (s, k) = t.sin_cos();
        (c.0 + k * major.0 + s * minor.0, c.1 + k * major.1 + s * minor.1)
    };
    let last = if full { n - 1 } else { n };
    let pts = (0..=last).map(|i| at(t0 + sweep * i as f64 / n as f64)).collect();
    (pts, full)
}

/// Points along a circular arc (DXF coordinates, degrees), counter-clockwise from `a0` to `a1`,
/// or clockwise when `ccw` is false (then `a1` is reached going down from `a0`).
fn arc_points(c: (f64, f64), r: f64, a0: f64, a1: f64, ccw: bool) -> Vec<(f64, f64)> {
    let Some(sweep) = turn(if ccw { a1 - a0 } else { a0 - a1 }, 360.0) else {
        return Vec::new();
    };
    let a0 = a0.rem_euclid(360.0);
    let n = ((TURN_STEPS * sweep / 360.0).ceil() as usize).max(2);
    let dir = if ccw { 1.0 } else { -1.0 };
    (0..=n)
        .map(|i| {
            let t = (a0 + dir * sweep * i as f64 / n as f64).to_radians();
            (c.0 + r * t.cos(), c.1 + r * t.sin())
        })
        .collect()
}

/// A point on a B-spline (de Boor): homogeneous control points (x*w, y*w, w), knots, degree.
fn de_boor(ctrl: &[(f64, f64, f64)], knots: &[f64], p: usize, u: f64) -> Option<(f64, f64)> {
    let n = ctrl.len();
    if n <= p || knots.len() != n + p + 1 {
        return None;
    }
    // The knot span holding u, by binary search (the knots are sorted): a long spline sampled
    // many times would cost samples x knots with a scan.
    let k = p + knots.get(p + 1..n)?.partition_point(|&t| t <= u);
    let mut d: Vec<(f64, f64, f64)> = ctrl.get(k - p..=k)?.to_vec();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = j + k - p;
            let (ki, kr) = (*knots.get(i)?, *knots.get(i + p + 1 - r)?);
            let denom = kr - ki;
            let a = if denom.abs() < 1e-12 { 0.0 } else { (u - ki) / denom };
            let (q, s) = (*d.get(j - 1)?, *d.get(j)?);
            *d.get_mut(j)? = (
                (1.0 - a) * q.0 + a * s.0,
                (1.0 - a) * q.1 + a * s.1,
                (1.0 - a) * q.2 + a * s.2,
            );
        }
    }
    let (x, y, w) = *d.get(p)?;
    (w.abs() > 1e-12).then(|| (x / w, y / w))
}

/// The highest spline degree evaluated as a curve; above it a spline is drawn through its fit or
/// control points.
const MAX_SPLINE_DEGREE: usize = 15;

/// The most point pairs tried as a bridge from one hole to the outline around it; a larger hole
/// leaves the hatch unfilled rather than searched for longer.
const BRIDGE_BUDGET: usize = 4_000_000;

/// The most vertex visits spent finding which loop of a hatch lies in which; past it the hatch
/// is left unfilled.
pub(crate) const NESTING_BUDGET: usize = 20_000_000;

/// The most work (point pairs, wall edges collected and crossing tests) spent on all the bridges
/// of one hatch together; past it the hatch is left unfilled.
const HATCH_BRIDGE_WORK: usize = 20_000_000;

/// The `skipped` key of a solid hatch drawn as its boundaries because its holes could not be cut.
const HATCH_UNFILLED: &str = "solid HATCH (holes too complex)";

/// The key under which splines whose knots make no curve are counted (drawn through their
/// points instead).
const SPLINE_NOT_CURVE: &str = "SPLINE whose knots make no curve";

/// The key under which splines whose fit points could not be interpolated are counted (drawn
/// through their points as a polygon instead).
const SPLINE_FIT_FAILED: &str = "SPLINE whose fit points could not be interpolated";

/// The key under which splines whose points are not numbers once placed are counted.
const SPLINE_NOT_NUMBERS: &str = "SPLINE whose points are not numbers once placed";

/// The key under which splines with too few points to draw are counted.
const SPLINE_TOO_FEW: &str = "SPLINE with too few points";

/// The skipped-count key for entities whose placed coordinates are not numbers.
const PLACED_NOT_NUMBERS: &str = "entities placed outside the number range";

/// The key under which circles and arcs of a stretched block are counted when their angles or
/// their placed points are not numbers.
const STRETCHED_NOT_NUMBERS: &str = "CIRCLE or ARC of a stretched block whose points are not numbers";

/// The `skipped` key of the vertices left out of a drawn LEADER because they are not numbers.
const LEADER_BAD_VERTICES: &str = "LEADER vertex that is not numbers";

/// The start of the `skipped` key of an INSERT whose block is not in the file; the block's
/// name follows (empty when the INSERT names none), so the warning can name a few of them.
const MISSING_BLOCK: &str = "INSERT of a block not in the file: ";

/// How many missing block names the warning lists.
const MISSING_BLOCK_NAMES: usize = 3;

/// How many characters of a missing block's name the warning keeps.
const MISSING_BLOCK_NAME_LEN: usize = 64;

/// The `skipped` key of a polyline whose points, or the arcs of its bulges, are not numbers once
/// placed.
const POLYLINE_NOT_NUMBERS: &str = "LWPOLYLINE whose points are not numbers once placed";

/// The key under which hatches with a boundary that is not all numbers are counted.
const HATCH_NOT_NUMBERS: &str = "HATCH with a boundary that is not numbers";
/// The `skipped` key of a line whose ends are not numbers once placed.
/// The skipped-count key for a WIPEOUT whose placement or boundary is not numbers, or whose
/// boundary has fewer than three points.
const WIPEOUT_NOT_NUMBERS: &str = "WIPEOUT whose placement or boundary is not numbers";

/// The skipped-count key for an IMAGE whose placement or size is not numbers.
const IMAGE_NOT_NUMBERS: &str = "IMAGE whose placement or size is not numbers";

/// The count key for an IMAGE at an angle or slanted, placed upright over its bounds.
const IMAGE_TURNED: &str = "IMAGE at an angle";
const LINE_NOT_NUMBERS: &str = "LINE whose ends are not numbers once placed";
/// The `skipped` key of any other entity that is not numbers once placed (e.g. a radius).
const NOT_NUMBERS_PLACED: &str = "entity whose size is not a number once placed";
/// How far from the middle of the drawing (mm, once scaled) an entity may lie and still be
/// moved onto the page: 1000 km, far past any real drawing, near enough that moving keeps its
/// shape.
const FAR_OUT: f64 = 1e9;
/// The `skipped` key of an entity farther out than [`FAR_OUT`].
const TOO_FAR_OUT: &str = "entity too far from the rest of the drawing";

/// The `skipped` key of a polyline left out because its bulges would give more than
/// [`MAX_BULGED_POINTS`] points.
const POLYLINE_TOO_MANY_POINTS: &str = "polyline with too many bulged points";

/// The `skipped` key of a HATCH with a boundary loop left out because its bulges would give more
/// than [`MAX_BULGED_POINTS`] points.
const HATCH_TOO_MANY_POINTS: &str = "HATCH with too many bulged boundary points";

/// Points along a B-spline from its control points, knots and weights, sampled evenly over the
/// knot range. `None` when the data do not make a spline.
fn bspline_points(ctrl: &[(f64, f64)], knots: &[f64], weights: &[f64], degree: usize) -> Option<Vec<(f64, f64)>> {
    let n = ctrl.len();
    // Drawings use degree 3 or so; a huge degree would cost samples x degree^2 steps.
    if degree == 0
        || degree > MAX_SPLINE_DEGREE
        || n <= degree
        || knots.len() != n + degree + 1
        || knots.windows(2).any(|w| w[1] < w[0])
    {
        return None;
    }
    let w = |i: usize| {
        weights
            .get(i)
            .copied()
            .filter(|w| *w > 0.0 && weights.len() == n)
            .unwrap_or(1.0)
    };
    let h: Vec<(f64, f64, f64)> = ctrl
        .iter()
        .enumerate()
        .map(|(i, (x, y))| (x * w(i), y * w(i), w(i)))
        .collect();
    let (u0, u1) = (*knots.get(degree)?, *knots.get(n)?);
    if u1 <= u0 {
        return None;
    }
    let steps = (n * 16).clamp(16, 2000);
    let mut out = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        // The last sample sits a hair inside the range so it falls in the last span.
        let u = if i == steps {
            u1
        } else {
            u0 + (u1 - u0) * i as f64 / steps as f64
        };
        let u = if i == steps { u - (u1 - u0) * 1e-12 } else { u };
        out.push(de_boor(&h, knots, degree, u).filter(|p| p.0.is_finite() && p.1.is_finite())?);
    }
    if let (Some(last), Some(end)) = (out.last_mut(), ctrl.last()) {
        // A clamped spline ends on its last control point; snap the rounding away.
        if (last.0 - end.0).hypot(last.1 - end.1) < 1e-6 {
            *last = *end;
        }
    }
    Some(out)
}

/// The most fit points a spline is interpolated through; beyond, they are joined straight (the
/// curve is sampled at most 2000 times, too few to pass through more points).
const MAX_FIT_POINTS: usize = 500;

/// Points along the B-spline of degree `degree` (3 when 0, at most one less than the points)
/// that passes through `fit`: global interpolation with chord-length parameters and averaged
/// knots (The NURBS Book, 9.2.1), as a CAD program derives the control points of a spline drawn
/// by its fit points. With `tangents` (start and end directions) the curve also leaves and
/// enters along them (9.2.2): two more control points, each tangent scaled to the length of the
/// fit polygon. A degree of 1 is the fit points themselves. `None` when there are fewer than
/// three distinct points (two with tangents) or the system cannot be solved.
fn through_fit_points(fit: &[(f64, f64)], degree: usize, tangents: Tangents) -> Option<Vec<(f64, f64)>> {
    if !fit.iter().all(|pt| pt.0.is_finite() && pt.1.is_finite()) {
        return None;
    }
    let mut q = distinct_fit(fit, false);
    // A repeat merge must not lose the curve's end: the last point given is its end.
    if let (Some(last), Some(&end)) = (q.last_mut(), fit.last()) {
        *last = end;
    }
    let n = q.len();
    let p = if degree == 0 { 3 } else { degree }.min(MAX_SPLINE_DEGREE);
    // Degree 1 is the polyline through the points: the points as given.
    if p == 1 {
        return (fit.len() >= 2 && fit.len() <= MAX_FIT_POINTS).then(|| fit.to_vec());
    }
    // Unit start and end directions. When only one is given, the other end follows its last
    // chord, so the given one is not lost.
    let unit = unit_direction;
    let chord = |a: usize, b: usize| {
        let (pa, pb) = (q.get(a)?, q.get(b)?);
        unit((pb.0 - pa.0, pb.1 - pa.1))
    };
    let (t0, t1) = (tangents.0.and_then(unit), tangents.1.and_then(unit));
    let tangents = match (t0, t1) {
        (None, None) => None,
        (a, b) => Some((
            a.or_else(|| chord(0, 1))?,
            b.or_else(|| chord(n.checked_sub(2)?, n - 1))?,
        )),
    };
    let fewest = if tangents.is_some() { 2 } else { 3 };
    if !(fewest..=MAX_FIT_POINTS).contains(&n) {
        return None;
    }
    // Chord-length parameters from 0 to 1.
    let mut params = Vec::with_capacity(n);
    let mut total = 0.0;
    params.push(0.0);
    for w in q.windows(2) {
        if let [a, b] = w {
            total += (b.0 - a.0).hypot(b.1 - a.1);
        }
        params.push(total);
    }
    if !(total.is_finite() && total > 0.0) {
        return None;
    }
    for t in &mut params {
        *t /= total;
    }
    *params.last_mut()? = 1.0;
    let average = |j: usize, p: usize| Some(params.get(j..j + p)?.iter().sum::<f64>() / p as f64);
    let (q0, qn) = (*q.first()?, *q.last()?);
    match tangents {
        None => {
            let p = p.min(n - 1);
            // Clamped knots, the inner ones averaged from the parameters (9.8).
            let mut knots = vec![0.0; p + 1];
            for j in 1..n - p {
                knots.push(average(j, p)?);
            }
            knots.extend(std::iter::repeat_n(1.0, p + 1));
            let mut rows = Vec::with_capacity(n);
            for &u in &params {
                let span = (p + knots.get(p + 1..n)?.partition_point(|&t| t <= u)).min(n - 1);
                rows.push((span.checked_sub(p)?, basis(&knots, span, u, p)?));
            }
            let ctrl = solve_band(&rows, &q, p)?;
            bspline_points(&ctrl, &knots, &[], p)
        }
        Some((d0, d1)) => {
            // n + 2 control points; inner knots averaged over p parameters each (9.22).
            let p = p.min(n);
            let count = n + 2;
            let mut knots = vec![0.0; p + 1];
            for j in 0..=n.checked_sub(p)? {
                knots.push(average(j, p)?);
            }
            knots.extend(std::iter::repeat_n(1.0, p + 1));
            if knots.len() != count + p + 1 {
                return None;
            }
            let (first, last) = (*knots.get(p + 1)?, *knots.get(count - 1)?);
            let pf = p as f64;
            let start = (q0.0 + first / pf * total * d0.0, q0.1 + first / pf * total * d0.1);
            let end = (
                qn.0 - (1.0 - last) / pf * total * d1.0,
                qn.1 - (1.0 - last) / pf * total * d1.1,
            );
            // Rows: P0 = Q0, P1 from the start tangent, one per inner fit point, P(n) from the end
            // tangent, P(n + 1) = Q(n - 1).
            let mut rows = vec![(0, vec![1.0]), (1, vec![1.0])];
            let mut rhs = vec![q0, start];
            for (&u, &pt) in params.iter().zip(&q).take(n - 1).skip(1) {
                let span = (p + knots.get(p + 1..count)?.partition_point(|&t| t <= u)).min(count - 1);
                rows.push((span.checked_sub(p)?, basis(&knots, span, u, p)?));
                rhs.push(pt);
            }
            rows.push((count - 2, vec![1.0]));
            rows.push((count - 1, vec![1.0]));
            rhs.push(end);
            rhs.push(qn);
            let ctrl = solve_band(&rows, &rhs, p)?;
            bspline_points(&ctrl, &knots, &[], p)
        }
    }
}

/// Points along the closed B-spline of degree `degree` (3 when 0) through `fit`, the way a CAD
/// program draws a closed spline given by fit points: periodic interpolation (The NURBS Book,
/// 9.2.4) with chord-length parameters around the loop, the closing chord included, and
/// periodic knots (at the parameters for an odd degree, halfway between them for an even one),
/// so the curve passes the start point without a corner. A last fit point that repeats the
/// first is dropped. The points end where they start. `None` when there are fewer than three
/// distinct points or the system cannot be solved.
fn through_fit_points_closed(fit: &[(f64, f64)], degree: usize) -> Option<Vec<(f64, f64)>> {
    if !fit.iter().all(|pt| pt.0.is_finite() && pt.1.is_finite()) {
        return None;
    }
    // Degree 1 is the closed polygon through the points as given, every one of them kept.
    if degree == 1 {
        if !(3..=MAX_FIT_POINTS).contains(&fit.len()) {
            return None;
        }
        let mut out = fit.to_vec();
        let first = *fit.first()?;
        if fit.last() != Some(&first) {
            out.push(first);
        }
        return Some(out);
    }
    let q = distinct_fit(fit, true);
    let n = q.len();
    if !(3..=MAX_FIT_POINTS).contains(&n) {
        return None;
    }
    let p = if degree == 0 { 3 } else { degree }.min(MAX_SPLINE_DEGREE).min(n - 1);
    // Chord-length parameters around the loop, period 1.
    let mut params = Vec::with_capacity(n);
    let mut total = 0.0;
    for (k, a) in q.iter().enumerate() {
        params.push(total);
        let b = q.get((k + 1) % n)?;
        total += (b.0 - a.0).hypot(b.1 - a.1);
    }
    if !(total.is_finite() && total > 0.0) {
        return None;
    }
    for t in &mut params {
        *t /= total;
    }
    // The parameter of point j for any j, one period further for each loop.
    let param = |j: i64| -> Option<f64> {
        let k = j.rem_euclid(n as i64);
        Some(params.get(k as usize)? + (j - k).div_euclid(n as i64) as f64)
    };
    // Periodic knot j: at a parameter for an odd degree, halfway to the next for an even one.
    let tau = |j: i64| -> Option<f64> {
        if p % 2 == 1 {
            param(j)
        } else {
            Some((param(j)? + param(j + 1)?) / 2.0)
        }
    };
    // n + p control points (the last p repeat the first p) over n + 2p + 1 knots; the curve's
    // range [knot p, knot n + p] is one period, from the first point's parameter (odd degree)
    // or from halfway to the second (even degree).
    let knots: Vec<f64> = (0..n + 2 * p + 1)
        .map(|m| tau(m as i64 - p as i64))
        .collect::<Option<_>>()?;
    let (u0, u1) = (*knots.get(p)?, *knots.get(n + p)?);
    // One row per fit point: the basis functions at its parameter, folded onto the n
    // control points.
    let mut a = vec![0.0; n * n];
    for (k, &u) in params.iter().enumerate() {
        // Within the curve's range, which may start a little after 0 for an even degree.
        let u = if u < u0 { u + 1.0 } else { u };
        let u = u.min(u1 - (u1 - u0) * 1e-12);
        let span = p + knots.get(p + 1..n + p)?.partition_point(|&t| t <= u);
        for (r, v) in basis(&knots, span, u, p)?.into_iter().enumerate() {
            *a.get_mut(k * n + (span - p + r) % n)? += v;
        }
    }
    let ctrl = solve_dense(a, &q)?;
    let ext: Vec<(f64, f64)> = ctrl.iter().chain(ctrl.iter().take(p)).copied().collect();
    let mut out = bspline_points(&ext, &knots, &[], p)?;
    // The curve ends where it starts; snap the rounding away.
    let first = *out.first()?;
    if let Some(last) = out.last_mut()
        && (last.0 - first.0).hypot(last.1 - first.1) < 1e-6
    {
        *last = first;
    }
    Some(out)
}

/// Solve the square system `a` (row by row, `n` x `n`) for two right-hand sides at once, by
/// Gaussian elimination with partial pivoting. `None` when it is singular or the result is not
/// numbers.
fn solve_dense(mut a: Vec<f64>, rhs: &[(f64, f64)]) -> Option<Vec<(f64, f64)>> {
    let n = rhs.len();
    if a.len() != n * n {
        return None;
    }
    let at = |a: &[f64], i: usize, c: usize| a.get(i * n + c).copied();
    let mut b: Vec<(f64, f64)> = rhs.to_vec();
    for j in 0..n {
        let mut pivot = j;
        for i in j + 1..n {
            if at(&a, i, j)?.abs() > at(&a, pivot, j)?.abs() {
                pivot = i;
            }
        }
        if at(&a, pivot, j)?.abs() < 1e-14 {
            return None;
        }
        if pivot != j {
            for c in 0..n {
                a.swap(pivot * n + c, j * n + c);
            }
            b.swap(pivot, j);
        }
        let d = at(&a, j, j)?;
        let bj = *b.get(j)?;
        for i in j + 1..n {
            let f = at(&a, i, j)? / d;
            if f == 0.0 {
                continue;
            }
            for c in j..n {
                let v = at(&a, j, c)?;
                *a.get_mut(i * n + c)? -= f * v;
            }
            let bi = b.get_mut(i)?;
            bi.0 -= f * bj.0;
            bi.1 -= f * bj.1;
        }
    }
    for j in (0..n).rev() {
        let (mut x, mut y) = *b.get(j)?;
        for c in j + 1..n {
            let (v, bc) = (at(&a, j, c)?, *b.get(c)?);
            x -= v * bc.0;
            y -= v * bc.1;
        }
        let d = at(&a, j, j)?;
        *b.get_mut(j)? = (x / d, y / d);
    }
    b.iter().all(|(x, y)| x.is_finite() && y.is_finite()).then_some(b)
}

/// A spline's start and end tangents as given (either may be missing).
type Tangents = (Option<(f64, f64)>, Option<(f64, f64)>);

/// Solve the square system whose row `i` has the values `rows[i].1` from column `rows[i].0` on,
/// for two right-hand sides at once. The matrix is banded (no value more than `p` columns from
/// the diagonal) and totally positive, so it is solved in its band without pivoting: O(n p^2).
/// `None` when a value lies outside the band, a pivot is zero, or the result is not numbers.
fn solve_band(rows: &[(usize, Vec<f64>)], rhs: &[(f64, f64)], p: usize) -> Option<Vec<(f64, f64)>> {
    let n = rows.len();
    if rhs.len() != n {
        return None;
    }
    let w = 2 * p + 1;
    let mut band = vec![0.0; n * w];
    let at = |i: usize, c: usize| (c + p).checked_sub(i).filter(|o| *o < w).map(|o| i * w + o);
    for (i, (from, vals)) in rows.iter().enumerate() {
        for (r, v) in vals.iter().enumerate() {
            *band.get_mut(at(i, from + r)?)? = *v;
        }
    }
    let (mut x, mut y): (Vec<f64>, Vec<f64>) = rhs.iter().copied().unzip();
    for j in 0..n {
        let pivot = *band.get(at(j, j)?)?;
        if pivot.abs() < 1e-14 {
            return None;
        }
        for i in j + 1..n.min(j + p + 1) {
            let f = *band.get(at(i, j)?)? / pivot;
            if f == 0.0 {
                continue;
            }
            for c in j..n.min(j + p + 1) {
                let v = *band.get(at(j, c)?)?;
                *band.get_mut(at(i, c)?)? -= f * v;
            }
            let (xj, yj) = (*x.get(j)?, *y.get(j)?);
            *x.get_mut(i)? -= f * xj;
            *y.get_mut(i)? -= f * yj;
        }
    }
    for j in (0..n).rev() {
        for c in j + 1..n.min(j + p + 1) {
            let v = *band.get(at(j, c)?)?;
            let (xc, yc) = (*x.get(c)?, *y.get(c)?);
            *x.get_mut(j)? -= v * xc;
            *y.get_mut(j)? -= v * yc;
        }
        let d = *band.get(at(j, j)?)?;
        *x.get_mut(j)? /= d;
        *y.get_mut(j)? /= d;
    }
    let ctrl: Vec<(f64, f64)> = x.into_iter().zip(y).collect();
    ctrl.iter().all(|(a, b)| a.is_finite() && b.is_finite()).then_some(ctrl)
}

/// The p + 1 B-spline basis functions not zero at `u` in knot span `span` (The NURBS Book,
/// algorithm A2.2).
fn basis(knots: &[f64], span: usize, u: f64, p: usize) -> Option<Vec<f64>> {
    let mut n = vec![0.0; p + 1];
    let (mut left, mut right) = (vec![0.0; p + 1], vec![0.0; p + 1]);
    *n.first_mut()? = 1.0;
    for j in 1..=p {
        *left.get_mut(j)? = u - knots.get((span + 1).checked_sub(j)?)?;
        *right.get_mut(j)? = knots.get(span + j)? - u;
        let mut saved = 0.0;
        for r in 0..j {
            let (rr, lj) = (*right.get(r + 1)?, *left.get(j - r)?);
            let denom = rr + lj;
            let temp = if denom.abs() < 1e-300 { 0.0 } else { *n.get(r)? / denom };
            *n.get_mut(r)? = saved + rr * temp;
            saved = lj * temp;
        }
        *n.get_mut(j)? = saved;
    }
    Some(n)
}

/// How the points of a spline were found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplineShape {
    /// A curve (or no curve to make: a spline with no knots and too few fit points for one).
    Curve,
    /// Its knots make no curve: its points are joined straight.
    KnotsNoCurve,
    /// It has no knots, and its fit points were enough for a curve but could not be
    /// interpolated (a system that cannot be solved, parameters that round to the same value),
    /// or some were left out as not numbers: they are joined straight.
    FitNotInterpolated,
}

/// Whether fit points `fit` are enough for an interpolated curve, so that no curve through them
/// is a failure rather than nothing to curve: at least three distinct points (around the loop
/// when `closed`), or two with a usable tangent on an open spline, and at most
/// [`MAX_FIT_POINTS`] (beyond, they are joined straight on purpose).
fn fit_makes_curve(fit: &[(f64, f64)], closed: bool, tangents: Tangents) -> bool {
    let tangent = tangents.0.and_then(unit_direction).is_some() || tangents.1.and_then(unit_direction).is_some();
    let least = if !closed && tangent { 2 } else { 3 };
    fit.len() <= MAX_FIT_POINTS && distinct_fit(fit, closed).len() >= least
}

/// Fit points without those within 1e-12 of the one before; when `closed`, also without the
/// last ones that repeat the first. Interpolation counts and uses these.
fn distinct_fit(fit: &[(f64, f64)], closed: bool) -> Vec<(f64, f64)> {
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) <= 1e-12;
    let mut q: Vec<(f64, f64)> = Vec::with_capacity(fit.len());
    for &pt in fit {
        if q.last().is_none_or(|&l| !near(l, pt)) {
            q.push(pt);
        }
    }
    while closed && q.len() > 1 && q.first().zip(q.last()).is_some_and(|(&a, &b)| near(a, b)) {
        q.pop();
    }
    q
}

/// The unit direction of a tangent of any size: scaled by its largest part first, so a tiny or
/// huge given tangent keeps its direction (only zero and values that are not numbers have none).
fn unit_direction((x, y): (f64, f64)) -> Option<(f64, f64)> {
    let m = x.abs().max(y.abs());
    if !(m.is_finite() && m > 0.0) {
        return None;
    }
    let (x, y) = (x / m, y / m);
    let l = x.hypot(y);
    Some((x / l, y / l))
}

/// The fit points of a SPLINE (codes 11/21, each x followed by its y), and whether any was left
/// out because a coordinate is missing, not a number or not finite.
fn fit_pairs(e: &Entity) -> (Vec<(f64, f64)>, bool) {
    let number = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let mut fit = Vec::new();
    let mut invalid = false;
    // The x of the point being read: `Some(None)` when it is not a number.
    let mut x: Option<Option<f64>> = None;
    for (c, v) in &e.codes {
        match *c {
            11 => {
                if x.is_some() {
                    invalid = true;
                }
                x = Some(number(v));
            }
            21 => match x.take() {
                Some(Some(px)) => match number(v) {
                    Some(py) => fit.push((px, py)),
                    None => invalid = true,
                },
                _ => invalid = true,
            },
            _ => {}
        }
    }
    (fit, invalid || x.is_some())
}

/// Points of a SPLINE entity: the curve through its control points, else through its fit
/// points (with its end tangents, codes 12/22 and 13/23, when given); whether it is closed; and
/// how its points were found.
fn spline_points(e: &Entity) -> (Vec<(f64, f64)>, bool, SplineShape) {
    let closed = (e.f(70) as i64) & 1 == 1;
    // Whole pairs only, both coordinates finite: a NaN would make the project file unreadable.
    let finite = |(x, y): &(f64, f64)| x.is_finite() && y.is_finite();
    let ctrl: Vec<(f64, f64)> = e.all(10).into_iter().zip(e.all(20)).filter(finite).collect();
    let (fit, fit_invalid) = fit_pairs(e);
    let degree = e.f_or(71, 3.0).max(0.0) as usize;
    let knots = e.all(40);
    if let Some(pts) = bspline_points(&ctrl, &knots, &e.all(41), degree) {
        return (pts, closed, SplineShape::Curve);
    }
    // A tangent counts only when both its coordinates are numbers in the file.
    let number = |c: i32| {
        e.get(c)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    let tangent = |x: i32, y: i32| number(x).zip(number(y));
    let tangents = (tangent(12, 22), tangent(13, 23));
    // A closed spline goes round smoothly through its first point; its end tangents, if any,
    // do not apply.
    // A fit point that is not a pair of numbers leaves a gap: no curve is made through the rest.
    let through = if fit_invalid {
        None
    } else if closed {
        through_fit_points_closed(&fit, degree)
    } else {
        through_fit_points(&fit, degree, tangents)
    };
    if let Some(pts) = through {
        return (pts, closed, SplineShape::Curve);
    }
    let shape = if !(knots.is_empty() || ctrl.is_empty()) {
        SplineShape::KnotsNoCurve
    } else if fit_makes_curve(&fit, closed, tangents) || (fit_invalid && fit.len() >= 2) {
        // Enough points for a curve that could not be made, or points left out as not numbers
        // (as a hatch spline edge with such a point is said too).
        SplineShape::FitNotInterpolated
    } else {
        SplineShape::Curve
    };
    if fit.len() >= 2 {
        return (fit, closed, shape);
    }
    (ctrl, closed, shape)
}

/// Reads the group codes of an entity in order.
struct Cursor<'a> {
    codes: &'a [(i32, String)],
    i: usize,
}

impl Cursor<'_> {
    /// The value of the next pair when it has `code`; the cursor moves on only then.
    fn take(&mut self, code: i32) -> Option<f64> {
        let (c, v) = self.codes.get(self.i)?;
        if *c != code {
            return None;
        }
        self.i += 1;
        v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).or(Some(0.0))
    }
    /// Whether the pair `ahead` places on holds `code` with a number (not moving the cursor).
    fn valid_at(&self, ahead: usize, code: i32) -> bool {
        self.codes
            .get(self.i + ahead)
            .is_some_and(|(c, v)| *c == code && v.trim().parse::<f64>().is_ok_and(f64::is_finite))
    }
    /// Whether the next pair holds `code` with a number.
    fn valid(&self, code: i32) -> bool {
        self.valid_at(0, code)
    }
    fn count(&mut self, code: i32) -> usize {
        self.take(code).map_or(0, |n| n.clamp(0.0, 100_000.0) as usize)
    }
    fn point(&mut self, x: i32, y: i32) -> Option<(f64, f64)> {
        Some((self.take(x)?, self.take(y)?))
    }
}

/// Points of a polyline vertex list with bulges: an arc between two points where the bulge is
/// not zero (bulge = tan(sweep / 4), positive counter-clockwise).
/// An error when a bulged segment cannot be sampled (its numbers overflow), so the caller does
/// not draw a straight side in place of an arc, or when the points would number more than
/// [`MAX_BULGED_POINTS`] (checked before any is made).
fn bulged(vertices: &[((f64, f64), f64)], closed: bool) -> std::result::Result<Vec<(f64, f64)>, BulgeError> {
    let n = vertices.len();
    // The side from vertex i: its end, when it is an arc (a bulge and a chord to bend).
    let arc_side = |i: usize| {
        let (a, bulge) = vertices[i];
        let &(b, _) = vertices.get(i + 1).or(if closed { vertices.first() } else { None })?;
        let chord = (b.0 - a.0).hypot(b.1 - a.1);
        (bulge.abs() >= 1e-9 && chord >= 1e-12).then_some((a, b, bulge, chord))
    };
    // Each arc side adds the inner samples of its sweep (4 atan(bulge)) after its start vertex,
    // as `arc_points` samples it: a quick check before anything is made.
    let expected = (0..n).fold(n, |sum, i| {
        let steps = arc_side(i).map_or(0, |(_, _, bulge, _)| {
            let sweep = (4.0 * bulge.atan()).abs();
            ((TURN_STEPS * sweep / std::f64::consts::TAU).ceil() as usize).max(2) - 1
        });
        sum.saturating_add(steps)
    });
    if expected > MAX_BULGED_POINTS {
        return Err(BulgeError::TooManyPoints);
    }
    let mut out = Vec::with_capacity(expected);
    for (i, &(a, _)) in vertices.iter().enumerate() {
        out.push(a);
        let Some((a, b, bulge, chord)) = arc_side(i) else {
            continue;
        };
        let sweep = 4.0 * bulge.atan();
        let r = chord / (2.0 * (sweep / 2.0).sin()).abs();
        // Centre: from the chord's midpoint along its normal.
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let h = r * (sweep / 2.0).cos() * sweep.signum();
        let (nx, ny) = (-(b.1 - a.1) / chord, (b.0 - a.0) / chord);
        let c = (mid.0 + nx * h, mid.1 + ny * h);
        let a0 = (a.1 - c.1).atan2(a.0 - c.0).to_degrees();
        let a1 = (b.1 - c.1).atan2(b.0 - c.0).to_degrees();
        let pts = arc_points(c, r, a0, a1, bulge > 0.0);
        if pts.len() < 2 || !pts.iter().all(|p| p.0.is_finite() && p.1.is_finite()) {
            return Err(BulgeError::NotNumbers);
        }
        // Rounding can put the centre where the arc comes out a full turn, more points than
        // the quick check counted: the limit holds for the points actually made.
        let inner = pts.len().saturating_sub(2);
        if out.len() + inner + (n - 1 - i) > MAX_BULGED_POINTS {
            return Err(BulgeError::TooManyPoints);
        }
        out.extend(pts.iter().skip(1).take(inner));
    }
    Ok(out)
}

/// Why a polyline with bulges gives no points.
#[derive(Debug, PartialEq)]
enum BulgeError {
    /// A bulged side's numbers overflow.
    NotNumbers,
    /// The points would number more than [`MAX_BULGED_POINTS`].
    TooManyPoints,
}

/// A HATCH boundary loop as DXF points, with how many of its spline edges were joined straight.
type HatchLoop = (Vec<(f64, f64)>, usize);

/// The boundary loops of a HATCH, as DXF points, each with how many of its spline edges were
/// joined straight because their fit points could not be interpolated, and how many loops were
/// left out because their bulges would give more than [`MAX_BULGED_POINTS`] points. Unreadable
/// loops are left out.
fn hatch_loops(e: &Entity) -> (Vec<HatchLoop>, usize) {
    let mut cur = Cursor { codes: &e.codes, i: 0 };
    // Skip the elevation point, extrusion, pattern name and flags up to the loop count.
    let Some(start) = e.codes.iter().position(|(c, _)| *c == 91) else {
        return (Vec::new(), 0);
    };
    cur.i = start;
    let loops = cur.count(91);
    let mut out = Vec::new();
    let mut too_many = 0;
    for _ in 0..loops {
        let Some(flags) = cur.take(92) else { break };
        let mut pts: Vec<(f64, f64)> = Vec::new();
        // Spline edges of this loop whose fit points could not be interpolated (joined straight).
        let mut fit_failed = 0;
        if (flags as i64) & 2 == 2 {
            let has_bulge = cur.take(72).unwrap_or(0.0) != 0.0;
            let _closed = cur.take(73);
            let n = cur.count(93);
            let mut vs = Vec::with_capacity(n);
            for _ in 0..n {
                let Some(v) = cur.point(10, 20) else { break };
                let bulge = if has_bulge { cur.take(42).unwrap_or(0.0) } else { 0.0 };
                vs.push((v, bulge));
            }
            // A bulge that cannot be sampled marks the loop as not numbers, so the HATCH arm
            // leaves it out and counts it rather than drawing a straight side.
            pts = match bulged(&vs, true) {
                Ok(pts) => pts,
                Err(BulgeError::NotNumbers) => vec![(f64::NAN, f64::NAN); 3],
                // Left out before its points are made: an empty loop is not kept below.
                Err(BulgeError::TooManyPoints) => {
                    too_many += 1;
                    Vec::new()
                }
            };
        } else {
            let edges = cur.count(93);
            // Edges (each a bounded number of points) whose samples together would pass
            // MAX_BULGED_POINTS: the loop is read to its end but left out.
            let mut over = false;
            for edge in 0..edges {
                let Some(kind) = cur.take(72) else { break };
                let seg: Vec<(f64, f64)> = match kind as i64 {
                    1 => match (cur.point(10, 20), cur.point(11, 21)) {
                        (Some(a), Some(b)) => vec![a, b],
                        _ => break,
                    },
                    2 => {
                        let (Some(c), Some(r), Some(a0), Some(a1)) =
                            (cur.point(10, 20), cur.take(40), cur.take(50), cur.take(51))
                        else {
                            break;
                        };
                        // A clockwise edge stores its angles mirrored.
                        if cur.take(73).unwrap_or(1.0) != 0.0 {
                            arc_points(c, r, a0, a1, true)
                        } else {
                            arc_points(c, r, -a0, -a1, false)
                        }
                    }
                    3 => {
                        let (Some(c), Some(m), Some(ratio), Some(a0), Some(a1)) = (
                            cur.point(10, 20),
                            cur.point(11, 21),
                            cur.take(40),
                            cur.take(50),
                            cur.take(51),
                        ) else {
                            break;
                        };
                        // A clockwise edge stores its angles mirrored, as an arc edge does: it runs
                        // clockwise from -a0 to -a1, the same points as counter-clockwise from -a1
                        // to -a0, reversed.
                        if cur.take(73).unwrap_or(1.0) != 0.0 {
                            ellipse_points(c, m, ratio, a0.to_radians(), a1.to_radians()).0
                        } else {
                            let (mut p, _) = ellipse_points(c, m, ratio, (-a1).to_radians(), (-a0).to_radians());
                            p.reverse();
                            p
                        }
                    }
                    4 => {
                        let degree = cur.count(94);
                        let rational = cur.take(73).unwrap_or(0.0) != 0.0;
                        let _periodic = cur.take(74);
                        let nk = cur.count(95);
                        let nc = cur.count(96);
                        let knots: Vec<f64> = (0..nk).filter_map(|_| cur.take(40)).collect();
                        let mut ctrl = Vec::with_capacity(nc);
                        let mut weights = Vec::new();
                        for _ in 0..nc {
                            let Some(v) = cur.point(10, 20) else { break };
                            ctrl.push(v);
                            if rational && let Some(w) = cur.take(42) {
                                weights.push(w);
                            }
                        }
                        // Fit points (R2010 and later): a count, then the points or the tangents.
                        // Older files have no count; a 97 there is the loop's own. Before
                        // another edge a 97 can only be the count (often 0, with nothing after).
                        let next_is_count = matches!(cur.codes.get(cur.i), Some((97, _)));
                        // A zero count is read here too: if it was the loop's own, the loop
                        // has no source objects either, so nothing is lost.
                        let zero = matches!(cur.codes.get(cur.i), Some((97, v)) if v.trim() == "0");
                        let fit_follows = matches!(cur.codes.get(cur.i + 1), Some((11 | 12, _)))
                            || (next_is_count && (zero || edge + 1 < edges));
                        let nf = if fit_follows { cur.count(97) } else { 0 };
                        // Fit points are interpolated only when they are all numbers (the cursor
                        // reads anything else as 0).
                        let mut numbers = true;
                        let fit: Vec<(f64, f64)> = (0..nf)
                            .filter_map(|_| {
                                numbers &= cur.valid(11) && cur.valid_at(1, 21);
                                cur.point(11, 21)
                            })
                            .collect();
                        let mut tangent = |x: i32, y: i32| {
                            let valid = cur.valid(x) && cur.valid_at(1, y);
                            cur.point(x, y).filter(|_| valid)
                        };
                        let tangents = (tangent(12, 22), tangent(13, 23));
                        if let Some(pts) = bspline_points(&ctrl, &knots, &weights, degree)
                            .or_else(|| numbers.then(|| through_fit_points(&fit, degree, tangents)).flatten())
                        {
                            pts
                        } else if fit.len() >= 2 {
                            // A fit point that is not a number, or enough of them for a curve
                            // that could not be made: joined straight, and said.
                            if !numbers || fit_makes_curve(&fit, false, tangents) {
                                fit_failed += 1;
                            }
                            fit
                        } else {
                            ctrl
                        }
                    }
                    _ => break,
                };
                // Edges may be stored either way round: take the end nearer the loop so far
                // first, and do not repeat the shared point.
                let mut seg = seg;
                let d =
                    |a: (f64, f64), b: Option<&(f64, f64)>| b.map_or(f64::INFINITY, |b| (a.0 - b.0).hypot(a.1 - b.1));
                if let Some(&end) = pts.last()
                    && d(end, seg.last()) + 1e-9 < d(end, seg.first())
                {
                    seg.reverse();
                }
                let skip = usize::from(pts.last().is_some_and(|end| d(*end, seg.first()) < 1e-9));
                over |= pts.len() + seg.len().saturating_sub(skip) > MAX_BULGED_POINTS;
                if !over {
                    pts.extend(seg.into_iter().skip(skip));
                }
            }
            if over {
                too_many += 1;
                pts = Vec::new();
            }
        }
        // Source boundary objects: a count and that many handles.
        while cur.take(97).is_some() {
            while cur.take(330).is_some() {}
        }
        if pts.len() >= 2
            && pts
                .first()
                .zip(pts.last())
                .is_some_and(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9)
        {
            pts.pop();
        }
        if pts.len() >= 3 {
            out.push((pts, fit_failed));
        }
    }
    (out, too_many)
}

/// The edges of a loop as point pairs, the last one closing it.
fn loop_edges(lp: &[(f64, f64)]) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + '_ {
    lp.iter().copied().zip(lp.iter().copied().cycle().skip(1))
}

/// Twice the signed area of a loop (positive when counter-clockwise). Taken relative to its first
/// point, so loops far from the origin keep their small area terms.
pub(crate) fn area2(lp: &[(f64, f64)]) -> f64 {
    let Some(&o) = lp.first() else { return 0.0 };
    loop_edges(lp)
        .map(|(a, b)| (a.0 - o.0) * (b.1 - o.1) - (b.0 - o.0) * (a.1 - o.1))
        .sum()
}

#[cfg(test)]
thread_local! {
    /// The hole search's work so far on this thread: vertices visited, point pairs and wall edges
    /// collected, crossing tests. Tests read it to check the budgets bound the work done.
    static HOLE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `n` units of hole search work (in tests only; does nothing otherwise).
#[inline]
fn tally_work(n: usize) {
    #[cfg(test)]
    HOLE_WORK.with(|w| w.set(w.get().saturating_add(n)));
    #[cfg(not(test))]
    let _ = n;
}

/// Whether `pt` lies inside the loop (even-odd rule).
pub(crate) fn inside(pt: (f64, f64), lp: &[(f64, f64)]) -> bool {
    tally_work(lp.len());
    let mut odd = false;
    for (b, a) in loop_edges(lp) {
        if (a.1 > pt.1) != (b.1 > pt.1) && pt.0 < (b.0 - a.0) * (pt.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
    }
    odd
}

/// The hatch style (code 75): 0 normal, 1 outer, 2 ignore. Read after the boundary loops, where
/// the code stands; a 75 elsewhere does not occur in a HATCH.
fn hatch_style(e: &Entity) -> i64 {
    e.get(75)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|s| (0..=2).contains(s))
        .unwrap_or(0)
}

/// Whether segments p-q and c-d cross at a point inside both (touching at an end does not count).
fn crosses(p: (f64, f64), q: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    tally_work(1);
    let side = |a: (f64, f64), b: (f64, f64), x: (f64, f64)| (b.0 - a.0) * (x.1 - a.1) - (b.1 - a.1) * (x.0 - a.0);
    let eps = 1e-12;
    let (d1, d2) = (side(p, q, c), side(p, q, d));
    let (d3, d4) = (side(c, d, p), side(c, d, q));
    ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps)) && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
}

/// A closed boundary, as DXF points.
pub(crate) type Loop = Vec<(f64, f64)>;

/// [`with_holes_kept`] without the loops it kept.
#[cfg(test)]
fn with_holes(loops: &[Vec<(f64, f64)>], style: i64) -> Option<Vec<Vec<(f64, f64)>>> {
    with_holes_kept(loops, style).map(|(out, _)| out)
}

/// The loops of a solid fill as outlines that fill right with the non-zero and even-odd rules
/// alike: every loop inside an odd number of others is a hole, cut into the loop just around it
/// along the shortest bridge, so one outline goes round the solid part and back round the hole.
/// Also, for each loop given, whether the fill style keeps it (Outer drops islands inside
/// islands, Ignore every island; a loop of fewer than three points is dropped). `None` when the
/// loops are too many or too big to work out within the budgets: a fill that covered the holes
/// would be wrong.
pub(crate) fn with_holes_kept(loops: &[Vec<(f64, f64)>], style: i64) -> Option<(Vec<Loop>, Vec<bool>)> {
    let mut kept = vec![false; loops.len()];
    let mut order: Vec<usize> = (0..loops.len())
        .filter(|&i| loops.get(i).is_some_and(|l| l.len() >= 3))
        .collect();
    order.sort_by(|&a, &b| {
        let area = |i: usize| loops.get(i).map_or(0.0, |l| area2(l).abs());
        area(b).total_cmp(&area(a))
    });
    let loops: Vec<Vec<(f64, f64)>> = order.iter().filter_map(|&i| loops.get(i).cloned()).collect();
    // For each loop, the smallest loop around it (bigger, so earlier) and its nesting depth.
    let mut parent: Vec<Option<usize>> = Vec::with_capacity(loops.len());
    let mut depth: Vec<usize> = Vec::with_capacity(loops.len());
    let mut work = 0usize;
    for (i, lp) in loops.iter().enumerate() {
        let pt = *lp.first()?;
        let mut found = None;
        for k in (0..i).rev() {
            let other = loops.get(k)?;
            work = work.saturating_add(other.len());
            if work > NESTING_BUDGET {
                return None;
            }
            if inside(pt, other) {
                found = Some(k);
                break;
            }
        }
        depth.push(found.and_then(|k| depth.get(k)).map_or(0, |d| d + 1));
        parent.push(found);
    }
    let all_edges: usize = loops.iter().map(Vec::len).sum();
    // Work spent on bridges so far, over every hole of this hatch.
    let mut bridge_work = 0usize;
    let mut outer: Vec<Option<Vec<(f64, f64)>>> = vec![None; loops.len()];
    for (i, lp) in loops.iter().enumerate() {
        // Outer style keeps the outermost level and its holes; Ignore only the outermost.
        let level = *depth.get(i)?;
        if (style == 1 && level >= 2) || (style == 2 && level >= 1) {
            continue;
        }
        if let Some(k) = order.get(i).and_then(|&o| kept.get_mut(o)) {
            *k = true;
        }
        let mut lp = lp.clone();
        if level.is_multiple_of(2) {
            // A solid part: counter-clockwise.
            if area2(&lp) < 0.0 {
                lp.reverse();
            }
            outer[i] = Some(lp);
            continue;
        }
        // A hole: clockwise, cut into the innermost solid part around it.
        if area2(&lp) > 0.0 {
            lp.reverse();
        }
        // The innermost solid part around it.
        let mut host = *parent.get(i)?;
        while let Some(k) = host
            && outer.get(k)?.is_none()
        {
            host = *parent.get(k)?;
        }
        let Some(host) = host else { continue };
        let Some(o) = outer.get_mut(host)?.as_mut() else {
            continue;
        };
        // The shortest bridge from the hole to the outline that crosses no edge of the outline,
        // of this hole or of any other loop.
        // A bounded search: the pairs, then the crossing tests, each within a budget.
        let pair_count = o.len().saturating_mul(lp.len());
        if pair_count > BRIDGE_BUDGET {
            return None;
        }
        bridge_work = bridge_work
            .saturating_add(pair_count)
            .saturating_add(all_edges)
            .saturating_add(o.len());
        if bridge_work > HATCH_BRIDGE_WORK {
            return None;
        }
        let mut pairs: Vec<(f64, usize, usize)> = Vec::with_capacity(o.len() * lp.len());
        for (a, p) in o.iter().enumerate() {
            for (b, h) in lp.iter().enumerate() {
                pairs.push(((p.0 - h.0).hypot(p.1 - h.1), a, b));
            }
        }
        tally_work(pairs.len());
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut walls: Vec<((f64, f64), (f64, f64))> = loop_edges(o).collect();
        walls.extend(loop_edges(&lp));
        for (k, other) in loops.iter().enumerate() {
            if k != i && k != host {
                walls.extend(loop_edges(other));
            }
        }
        tally_work(walls.len());
        let tries = (BRIDGE_BUDGET * 4 / walls.len().max(1)).max(1);
        let clear = |p: (f64, f64), h: (f64, f64)| !walls.iter().any(|&(c, d)| crosses(p, h, c, d));
        // No clear bridge within the budget: leave the hatch unfilled rather than fill the hole.
        let mut found = None;
        for &(_, a, b) in pairs.iter().take(tries) {
            bridge_work = bridge_work.saturating_add(walls.len());
            if bridge_work > HATCH_BRIDGE_WORK {
                return None;
            }
            if o.get(a).zip(lp.get(b)).is_some_and(|(p, h)| clear(*p, *h)) {
                found = Some((a, b));
                break;
            }
        }
        let (a, b) = found?;
        let mut cut: Vec<(f64, f64)> = o.get(..=a)?.to_vec();
        cut.extend(lp.get(b..)?.iter().chain(lp.get(..=b)?));
        cut.extend(o.get(a..)?);
        *o = cut;
    }
    Some((outer.into_iter().flatten().collect(), kept))
}

/// One warning per entity kind that was not read.
pub(crate) fn skipped_warnings(skipped: BTreeMap<String, usize>) -> Vec<String> {
    // Inserts of missing blocks make one line together, naming a few of the blocks.
    let (missing, skipped): (Vec<_>, Vec<_>) = skipped.into_iter().partition(|(k, _)| k.starts_with(MISSING_BLOCK));
    let missing_line = (!missing.is_empty()).then(|| {
        let n: usize = missing.iter().map(|(_, n)| n).sum();
        let mut names: Vec<&str> = missing
            .iter()
            .map(|(k, _)| k.get(MISSING_BLOCK.len()..).unwrap_or_default())
            .map(|name| if name.is_empty() { "(no name)" } else { name })
            .take(MISSING_BLOCK_NAMES)
            .collect();
        if missing.len() > MISSING_BLOCK_NAMES {
            names.push("...");
        }
        let (s, its) = if n == 1 { ("", "its") } else { ("s", "their") };
        format!(
            "{n} block insert{s} not drawn: {its} block is not in the file ({})",
            names.join(", ")
        )
    });
    skipped
        .into_iter()
        .map(|(kind, n)| {
            if kind == OVER_LIMIT {
                format!(
                    "{n} entities not drawn: the drawing expands to more than {MAX_DRAWN} entities or {MAX_POINTS} points"
                )
            } else if kind == TOO_DEEP {
                let s = if n == 1 { "y" } else { "ies" };
                format!(
                    "{n} entit{s} not drawn: in blocks nested more than {MAX_NESTING} deep (or inserting themselves)"
                )
            } else if kind == PLACED_NOT_NUMBERS {
                let s = if n == 1 { "y" } else { "ies" };
                format!("{n} entit{s} placed outside the number range, left out")
            } else if kind == SPLINE_NOT_NUMBERS {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} SPLINE{s} whose points are not numbers once placed, left out")
            } else if kind == SPLINE_TOO_FEW {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} SPLINE{s} with too few points to draw, left out")
            } else if kind == SPLINE_FIT_FAILED {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} SPLINE{s} whose fit points could not be interpolated, drawn through their points")
            } else if kind == SPLINE_NOT_CURVE {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} SPLINE{s} whose knots make no curve, drawn through their points")
            } else if kind == NOT_NUMBERS_PLACED {
                let s = if n == 1 { "y" } else { "ies" };
                format!("{n} entit{s} whose size is not a number once placed, left out")
            } else if kind == TOO_FAR_OUT {
                let s = if n == 1 { "y" } else { "ies" };
                format!("{n} entit{s} more than 1000 km from the rest of the drawing, left out")
            } else if kind == LINE_NOT_NUMBERS {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} line{s} whose ends are not numbers once placed, left out")
            } else if kind == POLYLINE_NOT_NUMBERS {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} polyline{s} whose points are not numbers once placed, left out")
            } else if kind == LEADER_BAD_VERTICES {
                let (s, are) = if n == 1 { ("vertex", "is") } else { ("vertices", "are") };
                format!("{n} LEADER {s} that {are} not numbers, left out of the line")
            } else if kind == HATCH_NOT_NUMBERS {
                let s = if n == 1 { "" } else { "es" };
                format!("{n} HATCH{s} with a boundary that is not numbers: that boundary left out")
            } else if kind == POLYLINE_TOO_MANY_POINTS {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} polyline{s} whose arcs would need more than {MAX_BULGED_POINTS} points, left out")
            } else if kind == HATCH_TOO_MANY_POINTS {
                let s = if n == 1 { "" } else { "es" };
                format!(
                    "{n} HATCH{s} with a boundary whose arcs would need more than {MAX_BULGED_POINTS} points: that boundary left out"
                )
            } else if kind == HATCH_UNFILLED {
                let s = if n == 1 { "" } else { "es" };
                format!("{n} solid HATCH{s} with too many or too complex holes drawn as outline only, not filled")
            } else if kind == IMAGE_NOT_NUMBERS {
                let s = if n == 1 { "" } else { "s" };
                format!("{n} IMAGE{s} whose placement or size is not numbers, left out")
            } else if kind == IMAGE_TURNED {
                let (s, its) = if n == 1 { ("", "its") } else { ("s", "their") };
                format!("{n} IMAGE{s} at an angle placed upright over {its} bounds: page pictures do not turn")
            } else {
                format!("{n} {kind} entit{} not read", if n == 1 { "y" } else { "ies" })
            }
        })
        .chain(missing_line)
        .collect()
}

/// MTEXT carries inline formatting codes; keep only the text, with its `\U+XXXX` and `%%`
/// codes turned into characters.
fn mtext_plain(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('P') => out.push(' '),
                Some('\\') => out.push('\\'),
                Some('{') => out.push('{'),
                Some('}') => out.push('}'),
                // Codes with no argument: underline, overline and strike-through on and off,
                // and the stacked-dimension wrap. Dropped, the text after them kept.
                Some('L' | 'l' | 'O' | 'o' | 'K' | 'k' | 'X') => {}
                // A non-breaking space and a column break read as a space.
                Some('~' | 'N') => out.push(' '),
                Some('U') => {
                    // `\U+XXXX`: a character by its code. Decoded here, so an escaped backslash
                    // before `U+` (`\\U+00C5`) stays as written. Any other `\U` (no `+`, or not
                    // four hex digits) is not a formatting code and stays as written too.
                    let hex: String = match chars.peek() {
                        Some('+') => chars.clone().skip(1).take(4).collect(),
                        _ => String::new(),
                    };
                    let code = (hex.len() == 4 && hex.chars().all(|c| c.is_ascii_hexdigit()))
                        .then(|| u32::from_str_radix(&hex, 16).ok())
                        .flatten()
                        .and_then(char::from_u32);
                    match code {
                        Some(c) => {
                            out.push(c);
                            for _ in 0..5 {
                                chars.next();
                            }
                        }
                        None => out.push_str("\\U"),
                    }
                }
                Some(_) => {
                    // Formatting code: skip to ';' if it takes an argument.
                    let rest: String = chars.clone().take_while(|c| *c != ';' && *c != '\\').collect();
                    if chars.clone().nth(rest.chars().count()) == Some(';') {
                        for _ in 0..=rest.chars().count() {
                            chars.next();
                        }
                    }
                }
                None => {}
            },
            '%' if chars.peek() == Some(&'%') => {
                // `%%` codes, read from the text as written: a `%` that `\U+0025` produced
                // never starts one.
                match chars.clone().nth(1).and_then(percent_code) {
                    Some(d) => {
                        out.push_str(d);
                        chars.next();
                        chars.next();
                    }
                    None => out.push('%'),
                }
            }
            '{' | '}' => {}
            c => out.push(c),
        }
    }
    out
}

/// `\U+XXXX` (four hex digits) at the start of `s`: the character with that code, as CAD
/// programs write any character outside ASCII. The code is seven bytes long.
fn unicode_code(s: &str) -> Option<char> {
    s.strip_prefix("\\U+")?
        .get(..4)
        .filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()))
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .and_then(char::from_u32)
}

/// The `%%` code whose letter is `c`: `%%c` diameter, `%%d` degree, `%%p` plus/minus, `%%%` a
/// percent sign; `%%u` and `%%o` (underline and overline on/off) are dropped.
fn percent_code(c: char) -> Option<&'static str> {
    match c.to_ascii_lowercase() {
        'c' => Some("\u{2300}"),
        'd' => Some("\u{b0}"),
        'p' => Some("\u{b1}"),
        '%' => Some("%"),
        'u' | 'o' => Some(""),
        _ => None,
    }
}

/// The text of a TEXT or ATTRIB: its `\U+XXXX` and `%%` codes turned into characters, in one
/// pass, so a character a code produces never starts another code. Anything else is kept.
fn special_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if let Some(u) = unicode_code(rest) {
            out.push(u);
            rest = &rest[7..];
        } else if let Some(d) = rest
            .strip_prefix("%%")
            .and_then(|r| r.chars().next())
            .and_then(percent_code)
        {
            out.push_str(d);
            rest = &rest[3..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn is_pin_layer(layer: &str) -> bool {
    matches!(layer, "PIN" | "PINS" | "WC_PIN" | "CONNECTION" | "CONNECTIONS")
}

/// Import a symbol drawing. Pins are POINT entities, or circles on a pin layer (`PIN`, `PINS`,
/// `WC_PIN`, `CONNECTION`); a text on the pin layer names the nearest pin. Units are taken as mm.
pub fn symbol(text: &str, id: &str, name: &str) -> Result<wc_core::Symbol> {
    symbol_with_warnings(text, id, name).map(|(s, _)| s)
}

/// Like [`symbol`], with one warning per kind of entity that was not read.
pub fn symbol_with_warnings(text: &str, id: &str, name: &str) -> Result<(wc_core::Symbol, Vec<String>)> {
    let mut d = parse(text)?;
    // Symbols and footprints hold no pictures: an IMAGE in one is counted as not read.
    d.images.clear();
    let mut raw = Vec::new();
    let mut points = Vec::new();
    let mut skipped = BTreeMap::new();
    shapes(
        &d,
        &d.entities,
        Xf::ID,
        1.0,
        0,
        &|_| false,
        // An invisible attribute on a pin layer still names a pin; pin-layer text is never
        // kept as graphics below.
        &|l| is_pin_layer(l),
        &mut raw,
        &mut points,
        &mut skipped,
        &mut Budget::new(MAX_DRAWN),
    );
    let mut pins: Vec<(Option<String>, Point)> = points.into_iter().map(|(_, p)| (None, p)).collect();
    let mut labels = Vec::new();
    let mut graphics = Vec::new();
    for (layer, s) in raw {
        match (is_pin_layer(&layer), &s) {
            (true, Shape::Circle { center, .. }) => pins.push((None, *center)),
            (true, Shape::Text { at, text, .. }) => labels.push((*at, text.clone())),
            (true, _) => {}
            (false, _) => graphics.push(s),
        }
    }
    for (at, label) in labels {
        if let Some(pin) = pins
            .iter_mut()
            .filter(|p| p.0.is_none())
            .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)))
            && pin.1.distance(at) < 6.0
        {
            pin.0 = Some(label.trim().to_owned());
        }
    }
    // Top-to-bottom, left-to-right, so the first pin (the origin) is the top one.
    pins.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)));
    Ok((make_symbol(id, name, graphics, pins)?, skipped_warnings(skipped)))
}

/// Import a maker's outline drawing (usually the front view from its CAE data) as a part's
/// footprint for cabinet layouts (#312). Units are taken as mm at 1:1; every entity WiringCraft
/// can read is kept, moved so the drawing's top-left corner is at (0, 0), and the drawing's
/// extents become the footprint's width and height. Warnings name the kinds of entity not read.
pub fn footprint(text: &str) -> Result<(wc_core::Footprint, Vec<String>)> {
    let mut d = parse(text)?;
    // Symbols and footprints hold no pictures: an IMAGE in one is counted as not read.
    d.images.clear();
    let mut raw = Vec::new();
    let mut points = Vec::new();
    let mut skipped = BTreeMap::new();
    shapes(
        &d,
        &d.entities,
        Xf::ID,
        1.0,
        0,
        &|_| false,
        &|_| false,
        &mut raw,
        &mut points,
        &mut skipped,
        &mut Budget::new(MAX_DRAWN),
    );
    let graphics: Vec<Shape> = raw.into_iter().map(|(_, s)| s).collect();
    let warnings = skipped_warnings(skipped);
    let Some(footprint) = wc_core::Footprint::from_shapes(graphics) else {
        // Say what was left out, which is often why nothing usable is left.
        let mut why = "the drawing has no outline WiringCraft can read, or it is not a usable size".to_owned();
        if !warnings.is_empty() {
            why.push_str(&format!(" ({})", warnings.join("; ")));
        }
        return Err(Error::Format(why));
    };
    Ok((footprint, warnings))
}

/// The result of importing a drawing onto a page.
#[derive(Debug, Default)]
pub struct ImportedPage {
    pub graphics: Vec<Shape>,
    pub symbols: Vec<PlacedSymbol>,
    /// One per kind of entity that was not read: `3 3DFACE entities not read`.
    pub warnings: Vec<String>,
}

fn normalise_block_name(n: &str) -> String {
    n.trim().to_lowercase().replace([' ', '/'], "-")
}

/// Where a block reference (an INSERT, or a DIMENSION drawn by its block) places each copy of
/// block `name`: the block's base point on the insertion point, then, for an INSERT, each
/// array cell (see [`ArrayCells`]) with its scale and turn. A DIMENSION places its block once,
/// as it is. Shared by [`shapes`] and [`mask_outlines`] so a mask is checked where it is drawn
/// (#2141); each charges its own budget per copy.
struct BlockCopies {
    base: Xf,
    /// The INSERT's array; `None` for a DIMENSION, which places its block as it is.
    array: Option<ArrayCells>,
    /// The INSERT's insertion point (10, 20), scales (41, 42) and turn (50).
    at: (f64, f64),
    scale: (f64, f64),
    rot: f64,
}

impl BlockCopies {
    fn of(d: &Drawing, name: &str, e: &Entity) -> Self {
        let base = Xf::from_base(d.bases.get(name).copied().unwrap_or_default());
        if e.kind != "INSERT" {
            return BlockCopies {
                base,
                array: None,
                at: (0.0, 0.0),
                scale: (1.0, 1.0),
                rot: 0.0,
            };
        }
        // Read once: a group code is found by a scan of the entity.
        BlockCopies {
            base,
            array: Some(ArrayCells::of(e)),
            at: (e.f(10), e.f(20)),
            scale: (e.f_or(41, 1.0), e.f_or(42, 1.0)),
            rot: e.f(50),
        }
    }

    /// How many copies, stopping at `usize::MAX`.
    fn len(&self) -> usize {
        self.array.as_ref().map_or(1, ArrayCells::len)
    }

    /// The placement of copy `cell`, inside the outer placement `outer`.
    fn copy(&self, cell: usize, outer: &Xf) -> Xf {
        match &self.array {
            Some(array) => self
                .base
                .then(&Xf::insert(
                    array.at(cell, self.at),
                    self.scale.0,
                    self.scale.1,
                    self.rot,
                ))
                .then(outer),
            None => self.base.then(outer),
        }
    }
}

/// The copies of an INSERT placed as an array (MINSERT): column and row counts (codes 70 and
/// 71) and spacings (44 and 45), the spacings along the block's own axes turned by code 50 and
/// not scaled, as AutoCAD draws it. A plain INSERT is one copy.
struct ArrayCells {
    cols: usize,
    rows: usize,
    spacing: (f64, f64),
    /// Sine and cosine of the turn.
    turn: (f64, f64),
}

impl ArrayCells {
    fn of(e: &Entity) -> Self {
        let count = |code: i32| e.f_or(code, 1.0).clamp(1.0, f64::from(u32::MAX)) as usize;
        ArrayCells {
            cols: count(70),
            rows: count(71),
            spacing: (e.f(44), e.f(45)),
            turn: e.f(50).to_radians().sin_cos(),
        }
    }

    /// How many copies, stopping at `usize::MAX`.
    fn len(&self) -> usize {
        self.cols.saturating_mul(self.rows)
    }

    /// Where copy `cell` (counted along the first row, then the next) lies for an insertion
    /// point `(ix, iy)`, in the drawing's own coordinates. The column step is added to the
    /// insertion point before the row step: summed on their own first, two steps near the
    /// limit could overflow where the copy itself is in range.
    fn at(&self, cell: usize, (ix, iy): (f64, f64)) -> (f64, f64) {
        let (s, c) = self.turn;
        let col = (cell % self.cols) as f64 * self.spacing.0;
        let row = (cell / self.cols) as f64 * self.spacing.1;
        (ix + c * col - s * row, iy + s * col + c * row)
    }
}

/// Import a whole drawing. Block references whose name matches a library symbol id
/// (case-insensitive) become placed symbols, with a device tag from an attribute named TAG,
/// DEVICE, BMK or REF; everything else is kept as graphics. The drawing is moved so its top-left
/// corner sits inside the page frame.
pub fn page(text: &str, scale: f64, known_symbols: &BTreeSet<String>) -> Result<ImportedPage> {
    page_with(text, scale, known_symbols, &|_| true)
}

/// [`page`], told which picture files its IMAGEs name can be placed (`available`, given the
/// name as the image definition has it): the others are left out of choosing which entities
/// are too far away and of framing the drawing (#2120), and returned as they are, after the
/// rest, for the caller to report.
pub fn page_with(
    text: &str,
    scale: f64,
    known_symbols: &BTreeSet<String>,
    available: &dyn Fn(&str) -> bool,
) -> Result<ImportedPage> {
    check_scale(scale)?;
    page_of_with(&parse(text)?, scale, known_symbols, available)
}

pub(crate) fn check_scale(scale: f64) -> Result<()> {
    if !(scale.is_finite() && scale > 0.0) {
        return Err(Error::Format("scale must be a positive number".into()));
    }
    Ok(())
}

/// [`page_with`] for a drawing already read, from a DXF or a DWG file ([`crate::dwg::page`]).
pub(crate) fn page_of_with(
    d: &Drawing,
    scale: f64,
    known_symbols: &BTreeSet<String>,
    available: &dyn Fn(&str) -> bool,
) -> Result<ImportedPage> {
    check_scale(scale)?;
    let known: BTreeMap<String, &String> = known_symbols.iter().map(|s| (normalise_block_name(s), s)).collect();
    let mut out = ImportedPage::default();
    let mut tag_warnings = Vec::new();
    // Per symbol: how many were placed at an angle that is not a right angle, the first such
    // angle as the file gives it, and how many at an angle out of range (placed unturned).
    let mut odd_angles: BTreeMap<String, (usize, Option<f64>, usize)> = BTreeMap::new();
    let mut raw = Vec::new();
    let mut points = Vec::new();
    let mut plain = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    // Placed symbols take from the same budget as the drawn entities.
    let mut budget = Budget::new(MAX_DRAWN);
    // Where the symbols placed so far lie, in the file's coordinates ([`symbol_extent`]), and
    // where in `plain` the WIPEOUTs drawn after them that cover one are (#2085): see
    // [`covers_a_placed_symbol`]. Their masks are drawn over the symbols (#2101).
    let mut placed: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut extents = BTreeMap::new();
    let mut extent_work = Budget::new(SYMBOL_EXTENT_WORK);
    let mut masks_over: Vec<usize> = Vec::new();
    // Every mask checked (a WIPEOUT, or a block reference drawing one: #2107), with how many
    // symbols were placed before it, and the last one past the check's limit: what goes over
    // the symbols must not hide a symbol placed after it.
    let mut wipeouts: Vec<(usize, usize)> = Vec::new();
    let mut last_unchecked: Option<usize> = None;
    // Every other entity that hides what is under it, with how many symbols were placed before.
    let mut opaque: Vec<(usize, usize)> = Vec::new();
    let mut hiding_blocks: BTreeMap<String, bool> = BTreeMap::new();
    let mut mask_blocks: BTreeMap<(String, usize), bool> = BTreeMap::new();
    let mut mask_work = MASK_COVER_WORK;
    let mut cover_stopped = false;
    // Attributes follow their INSERT in the entity list.
    let mut i = 0;
    while i < d.entities.len() {
        let e = &d.entities[i];
        let mut attribs = Vec::new();
        let mut j = i + 1;
        while j < d.entities.len() && d.entities[j].kind == "ATTRIB" {
            attribs.push(&d.entities[j]);
            j += 1;
        }
        // An invisible INSERT (code 60 = 1) places no symbol and draws nothing, nor do the
        // attributes that come with it.
        if e.kind == "INSERT" && e.f(60) as i64 == 1 {
            i = j;
            continue;
        }
        let symbol = (e.kind == "INSERT")
            .then(|| e.get(2).and_then(|n| known.get(&normalise_block_name(n))))
            .flatten();
        match symbol {
            Some(id) => {
                let tag = attribs
                    .iter()
                    .find(|a| {
                        matches!(
                            a.get(2).map(str::to_uppercase).as_deref(),
                            Some("TAG" | "DEVICE" | "BMK" | "REF")
                        )
                    })
                    .and_then(|a| a.get(1))
                    .map(special_codes)
                    .filter(|v| !v.trim().is_empty())
                    .and_then(|v| {
                        DeviceTag::parse(&v)
                            .map_err(|why| {
                                tag_warnings
                                    .push(format!("{id}: device tag {v:?} not read ({why}), placed without a tag"))
                            })
                            .ok()
                    });
                // A symbol only turns in right angles: any other angle is taken to the nearest
                // one and said, so a symbol turned 45 degrees in the file is not placed
                // unturned without a word. Past a turn of a billion degrees (a damaged file) the
                // angle has no meaning left: it is placed unturned, and said as out of range.
                // Taken to a quarter turn before the cast, which a huge angle would saturate.
                let angle = e.f(50);
                let in_range = angle.abs() < 1e9;
                let turn = if in_range { angle.rem_euclid(360.0) } else { 0.0 };
                let quarter = (turn / 90.0).round();
                // A DWG angle comes in radians: a right angle can be off by a rounding error.
                let odd = !in_range || (turn - quarter * 90.0).abs() > 1e-6;
                let rotation = Rotation::from_degrees(-(quarter as i64) * 90).unwrap_or_default();
                // An array places one symbol per copy. The copies share the attributes, so
                // only the first keeps the device tag: the rest would repeat it.
                let cells = ArrayCells::of(e);
                let copies = cells.len();
                if copies > 1
                    && let Some(t) = &tag
                {
                    tag_warnings.push(format!(
                        "{id}: an array of {copies} copies, only the first keeps the device tag {t}, the others are placed without a tag"
                    ));
                }
                let (ix, iy, mirror) = (e.f(10), e.f(20), e.f_or(41, 1.0) < 0.0);
                let mut tag = tag;
                for cell in 0..copies {
                    if budget.spent() {
                        let over = skipped.entry(OVER_LIMIT.to_owned()).or_default();
                        *over = over.saturating_add(copies - cell);
                        break;
                    }
                    budget.entities -= 1;
                    if odd {
                        let entry = odd_angles.entry((*id).clone()).or_default();
                        if in_range {
                            entry.0 += 1;
                            entry.1.get_or_insert(angle);
                        } else {
                            entry.2 += 1;
                        }
                    }
                    let (x, y) = cells.at(cell, (ix, iy));
                    placed.push(symbol_extent(d, e, (x, y), &mut extents, &mut extent_work));
                    out.symbols.push(PlacedSymbol {
                        id: String::new(),
                        symbol: (*id).clone(),
                        // Past the range of numbers, it is left out and said below.
                        at: Point::new(x * scale, -y * scale),
                        rotation,
                        mirror,
                        tag: tag.take(),
                    });
                }
            }
            None => {
                if holds_a_mask(d, e, 0, &mut mask_blocks) {
                    if !cover_stopped {
                        match covers_a_placed_symbol(d, e, &placed, &mut mask_work, &mut mask_blocks) {
                            Some(true) => masks_over.push(plain.len()),
                            Some(false) => {}
                            None => cover_stopped = true,
                        }
                    }
                    if cover_stopped {
                        last_unchecked = Some(plain.len());
                    } else {
                        wipeouts.push((plain.len(), placed.len()));
                    }
                }
                // A block can hold a fill besides its masks.
                if e.f(60) as i64 != 1 && hides_under(d, e, 0, &mut hiding_blocks) {
                    opaque.push((plain.len(), placed.len()));
                }
                plain.push(e.clone());
                plain.extend(attribs.iter().map(|a| (*a).clone()));
            }
        }
        i = j;
    }
    // The graphics from the first mask over the symbols on are all drawn over the symbols, in
    // their order, so what the file draws after the mask stays over it. A WIPEOUT among them
    // that covers a symbol the file places after it would then hide that symbol, which the file
    // draws over the mask: the masks up to the last such WIPEOUT stay under the symbols.
    // Any other opaque entity there (a fill, a picture, a block holding one) is not checked by
    // its outline: one followed by any symbol keeps the masks before it under the symbols.
    let mut last_bad = last_unchecked;
    if last_bad.is_none()
        && let Some(&first) = masks_over.first()
    {
        last_bad = opaque
            .iter()
            .rev()
            .take_while(|&&(k, _)| k >= first)
            .find(|&&(_, n)| n < placed.len())
            .map(|&(k, _)| k);
        let stop = last_bad;
        for &(k, n) in wipeouts
            .iter()
            .rev()
            .take_while(|&&(k, _)| k >= first && stop.is_none_or(|b| k > b))
        {
            let Some(e) = plain.get(k) else { continue };
            match covers_a_placed_symbol(
                d,
                e,
                placed.get(n..).unwrap_or_default(),
                &mut mask_work,
                &mut mask_blocks,
            ) {
                Some(false) => continue,
                Some(true) => {}
                None => cover_stopped = true,
            }
            last_bad = Some(k);
            break;
        }
    }
    if let Some(b) = last_bad {
        let under = masks_over.iter().filter(|&&m| m <= b).count();
        masks_over.retain(|&m| m > b);
        if under > 0 {
            let (s, they) = if under == 1 { ("", "it does") } else { ("s", "they do") };
            tag_warnings.push(format!(
                "{under} mask{s} (WIPEOUT) drawn over a library symbol in the file placed below it: a symbol \
                 the file places later could lie under a mask or fill drawn after it, and symbols are drawn \
                 together, so {they} not hide the symbol"
            ));
        }
    }
    if cover_stopped {
        tag_warnings.push(
            "too many symbols and masks (WIPEOUT) to check them all: the masks after the check stopped \
             were not checked for symbols they cover, so they are drawn under the symbols"
                .to_owned(),
        );
    }
    for (id, (count, first, out_of_range)) in odd_angles {
        let mut said = Vec::new();
        if let Some(first) = first {
            let what = if count == 1 {
                "1 placed".to_owned()
            } else {
                format!("{count} placed, the first")
            };
            said.push(format!(
                "{what} at {first} degrees, turned to the nearest right angle (symbols only turn in right angles)"
            ));
        }
        if out_of_range > 0 {
            said.push(format!("{out_of_range} placed at an angle out of range, left unturned"));
        }
        tag_warnings.push(format!("{id}: {}", said.join("; ")));
    }
    // The entities in their order, each mask over a symbol on its own so its shape can be marked.
    let mut convert = |ents: &[Entity], raw: &mut Vec<(String, Shape)>| {
        shapes(
            d,
            ents,
            Xf::ID,
            scale,
            0,
            &|_| false,
            &|_| false,
            raw,
            &mut points,
            &mut skipped,
            &mut budget,
        );
    };
    let mut from = 0;
    for &k in &masks_over {
        convert(plain.get(from..k).unwrap_or_default(), &mut raw);
        let made = raw.len();
        convert(plain.get(k..=k).unwrap_or_default(), &mut raw);
        for (_, shape) in raw.iter_mut().skip(made) {
            if let Shape::Mask { over, .. } = shape {
                *over = true;
            }
        }
        from = k + 1;
    }
    convert(plain.get(from..).unwrap_or_default(), &mut raw);
    out.graphics = raw.into_iter().map(|(_, s)| s).collect();
    // Pictures whose files cannot be placed are held back: one far from the rest must not
    // make the real drawing look far away, nor move where it is framed (#2120). Each file is
    // asked about once.
    let mut placeable: BTreeMap<String, bool> = BTreeMap::new();
    let (held, kept): (Vec<Shape>, Vec<Shape>) = std::mem::take(&mut out.graphics).into_iter().partition(|s| {
        matches!(s, Shape::Picture { file, .. }
            if !*placeable.entry(file.clone()).or_insert_with(|| available(file)))
    });
    out.graphics = kept;
    out.warnings = skipped_warnings(skipped.clone());
    // Entities farther than FAR_OUT from the middle of the drawing (the median point, which a
    // few stray ones cannot move) are left out and said: moving one onto the page would drag
    // the rest out of range or overflow. A drawing far from its own origin keeps everything.
    // A symbol placed where its position is not a number (a coordinate near the limit times the
    // scale) is left out and said first, so it cannot pull the middle away.
    let placed = out.symbols.len();
    out.symbols.retain(|s| s.at.x.is_finite() && s.at.y.is_finite());
    if out.symbols.len() < placed {
        *skipped.entry(NOT_NUMBERS_PLACED.to_owned()).or_default() += placed - out.symbols.len();
        out.warnings = skipped_warnings(skipped.clone());
    }
    // An entity wider or taller than the window around the middle can never stay; leave it out
    // before the middle is found, so its centre cannot pull the middle away from the rest.
    let fits = |s: &Shape| {
        let (a, b) = s.bounds();
        b.x - a.x <= 2.0 * FAR_OUT && b.y - a.y <= 2.0 * FAR_OUT
    };
    let drawn = out.graphics.len();
    out.graphics.retain(fits);
    let oversized = drawn - out.graphics.len();
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    // One position per entity (the middle of its bounds), so a long line does not count twice.
    for p in out
        .graphics
        .iter()
        .map(|s| {
            let (a, b) = s.bounds();
            Point::new(a.x / 2.0 + b.x / 2.0, a.y / 2.0 + b.y / 2.0)
        })
        .chain(out.symbols.iter().map(|s| s.at))
    {
        xs.push(p.x);
        ys.push(p.y);
    }
    let middle = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let mid = Point::new(middle(&mut xs), middle(&mut ys));
    let near = |p: Point| (p.x - mid.x).abs() <= FAR_OUT && (p.y - mid.y).abs() <= FAR_OUT;
    let before = out.graphics.len() + out.symbols.len();
    out.graphics.retain(|s| {
        let (a, b) = s.bounds();
        near(a) && near(b)
    });
    out.symbols.retain(|s| near(s.at));
    let far = oversized + before - out.graphics.len() - out.symbols.len();
    if far > 0 {
        *skipped.entry(TOO_FAR_OUT.to_owned()).or_default() += far;
        out.warnings = skipped_warnings(skipped.clone());
    }
    out.warnings.extend(tag_warnings.iter().cloned());
    // Move into the frame: top-left at (20, 20) mm.
    let mut pts: Vec<Point> = out
        .graphics
        .iter()
        .flat_map(|s| {
            let (a, b) = s.bounds();
            [a, b]
        })
        .collect();
    pts.extend(out.symbols.iter().map(|s| s.at));
    // Only pictures that cannot be placed: nothing to frame, and the caller says why they are
    // not drawn.
    if pts.is_empty() && !held.is_empty() {
        out.graphics = held;
        return Ok(out);
    }
    if pts.is_empty() {
        // Say what was left out, which is often why nothing is left to draw.
        let mut why = "the drawing has no entities WiringCraft can read".to_owned();
        if !out.warnings.is_empty() {
            why.push_str(&format!(" ({})", out.warnings.join("; ")));
        }
        return Err(Error::Format(why));
    }
    let (min, _) = wc_core::geom::bounds_of(&pts);
    // Subtract the corner first and add the frame offset after: in one step `20 - min` would
    // round the 20 away for a drawing far from its origin.
    let back = Point::new(-min.x, -min.y);
    let frame = Point::new(20.0, 20.0);
    out.graphics = out
        .graphics
        .iter()
        .map(|s| s.translate(back).translate(frame))
        .collect();
    for s in &mut out.symbols {
        s.at = s.at + back + frame;
    }
    // The move can carry a shape far out past the range of numbers: left out and counted.
    let before = out.graphics.len() + out.symbols.len();
    out.graphics.retain(finite_shape);
    out.symbols.retain(|s| s.at.x.is_finite() && s.at.y.is_finite());
    let moved_out = before - out.graphics.len() - out.symbols.len();
    if moved_out > 0 {
        let left_out = skipped.entry(PLACED_NOT_NUMBERS.to_owned()).or_default();
        *left_out = left_out.saturating_add(moved_out);
        out.warnings = skipped_warnings(skipped);
        out.warnings.extend(tag_warnings);
    }
    out.graphics.extend(held);
    Ok(out)
}

/// Degrees in (-180, 180], 0 for anything unusable.
fn normal_angle(a: f64) -> f64 {
    if !a.is_finite() {
        return 0.0;
    }
    let r = a.rem_euclid(360.0);
    if r > 180.0 { r - 360.0 } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxf(entities: &str, blocks: &str) -> String {
        format!(
            "0\nSECTION\n2\nHEADER\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        )
    }

    #[test]
    fn symbol_with_points_and_labels() -> Result<()> {
        let ents = "0\nLINE\n8\n0\n10\n0\n20\n20\n11\n0\n21\n0\n\
                    0\nPOINT\n8\nPIN\n10\n0\n20\n20\n0\nPOINT\n8\nPIN\n10\n0\n20\n0\n\
                    0\nTEXT\n8\nPIN\n10\n1\n20\n19\n40\n2\n1\nA1\n\
                    0\nCIRCLE\n8\n0\n10\n0\n20\n10\n40\n4\n";
        let s = symbol(&dxf(ents, ""), "my.coil", "Coil")?;
        assert_eq!(s.pins.len(), 2);
        assert_eq!(s.pins[0].name, "A1", "the top pin got the label next to it");
        assert_eq!(s.pins[0].at, Point::new(0.0, 0.0));
        assert_eq!(
            s.pins[1].at,
            Point::new(0.0, 20.0),
            "y flipped: the lower pin is further down"
        );
        assert_eq!(s.graphics.len(), 2);
        Ok(())
    }

    #[test]
    fn a_file_saved_with_a_utf8_bom_is_read() -> Result<()> {
        // Some editors (Notepad, for one) put a byte order mark before the first group code.
        let text = format!("\u{feff}{}", dxf("0\nLINE\n8\n0\n10\n0\n20\n0\n11\n5\n21\n0\n", ""));
        let d = parse(&text)?;
        assert_eq!(d.entities.len(), 1, "{d:?}");
        assert_eq!(d.entities[0].kind, "LINE");
        Ok(())
    }

    #[test]
    fn an_unread_kind_named_like_a_full_count_stays_full() -> Result<()> {
        // An entity whose kind is the too-deep key, after that count reached usize::MAX.
        let d = parse(&dxf(&format!("0\n{TOO_DEEP}\n"), ""))?;
        let mut skipped = BTreeMap::from([(TOO_DEEP.to_owned(), usize::MAX)]);
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut Budget::new(MAX_DRAWN));
        assert!(shapes.is_empty());
        assert_eq!(skipped.get(TOO_DEEP), Some(&usize::MAX), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn far_pin_circles_and_shapes_moved_past_the_numbers_are_handled() -> Result<()> {
        // A pin circle whose radius overflows once scaled: the pin stays (once), the outline
        // is left out.
        let blocks = "0\nBLOCK\n2\nP\n10\n0\n20\n0\n0\nCIRCLE\n8\nPIN\n10\n1\n20\n1\n40\n1e308\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nP\n10\n0\n20\n0\n41\n2\n42\n2\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n";
        let (s, warnings) = symbol_with_warnings(&dxf(ents, blocks), "my.far", "Far")?;
        assert_eq!(s.pins.len(), 1, "{:?}", s.pins);
        // The symbol is moved so its first pin is the origin: the pin at the placed centre
        // (2, -2) puts the line's start at (-2, 2).
        assert_eq!(s.pins[0].at, Point::new(0.0, 0.0));
        assert!(
            matches!(&s.graphics[..], [Shape::Line { a, .. }] if *a == Point::new(-2.0, 2.0)),
            "{:?}",
            s.graphics
        );
        // The outline's radius is what is not a number: said as a size.
        assert!(
            warnings
                .iter()
                .any(|w| w.starts_with("1 entity whose size is not a number once placed")),
            "{warnings:?}"
        );
        // A shape far past the rest could be pushed past the numbers by the move into the
        // frame: it is left out (as too far from the rest) and said, the rest kept.
        let ents = "0\nLINE\n10\n-1e308\n20\n0\n11\n-1e308\n21\n1\n0\nLINE\n10\n1.7e308\n20\n0\n11\n1.7e308\n21\n1\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        assert_eq!(p.graphics.len(), 1, "{:?}", p.graphics);
        assert!(p.graphics.iter().all(finite_shape), "{:?}", p.graphics);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity more than 1000 km from the rest")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    #[test]
    fn an_invisible_attribute_on_the_pin_layer_still_names_a_pin() -> Result<()> {
        let ents = "0\nLINE\n8\n0\n10\n0\n20\n20\n11\n0\n21\n0\n\
                    0\nPOINT\n8\nPIN\n10\n0\n20\n20\n\
                    0\nATTRIB\n8\nPIN\n10\n1\n20\n19\n40\n2\n2\nPIN1\n1\nA1\n70\n1\n";
        let s = symbol(&dxf(ents, ""), "my.coil", "Coil")?;
        assert_eq!(s.pins.len(), 1);
        assert_eq!(s.pins[0].name, "A1");
        assert!(
            !s.graphics.iter().any(|g| matches!(g, Shape::Text { .. })),
            "{:?}",
            s.graphics
        );
        Ok(())
    }

    #[test]
    fn visible_and_invisible_pin_labels_are_matched_in_drawing_order() -> Result<()> {
        // Visible A1 on the first pin, listed before invisible A2 between the pins: A1 names the
        // first pin, and A2 the second one.
        let ents = "0\nPOINT\n8\nPIN\n10\n0\n20\n0\n0\nPOINT\n8\nPIN\n10\n8\n20\n0\n\
                    0\nTEXT\n8\nPIN\n10\n0\n20\n0\n40\n2\n1\nA1\n\
                    0\nATTRIB\n8\nPIN\n10\n3\n20\n0\n40\n2\n2\nPIN2\n1\nA2\n70\n1\n";
        let s = symbol(&dxf(ents, ""), "my.coil", "Coil")?;
        let names: Vec<(&str, Point)> = s.pins.iter().map(|p| (p.name.as_str(), p.at)).collect();
        assert_eq!(names, [("A1", Point::new(0.0, 0.0)), ("A2", Point::new(8.0, 0.0))]);
        Ok(())
    }

    #[test]
    fn an_invisible_pin_label_inside_a_block_names_its_pin() -> Result<()> {
        // A block holding a pin and an invisible attribute next to it, placed at (10, 20).
        let blocks = "0\nBLOCK\n2\nTERM\n0\nPOINT\n8\nPIN\n10\n0\n20\n0\n\
                      0\nATTRIB\n8\nPIN\n10\n1\n20\n1\n40\n2\n2\nPIN\n1\nX3\n70\n1\n0\nENDBLK\n";
        let ents = "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n20\n0\nINSERT\n2\nTERM\n10\n10\n20\n20\n";
        let s = symbol(&dxf(ents, blocks), "my.term", "Terminal")?;
        assert_eq!(s.pins.len(), 1);
        assert_eq!(s.pins[0].name, "X3");
        assert!(
            !s.graphics.iter().any(|g| matches!(g, Shape::Text { .. })),
            "{:?}",
            s.graphics
        );
        Ok(())
    }

    #[test]
    fn an_insert_of_a_block_not_in_the_file_is_said() -> Result<()> {
        let line = "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n";
        let ents = format!("{line}0\nINSERT\n2\nNOPE\n10\n5\n20\n5\n");
        let (s, warnings) = symbol_with_warnings(&dxf(&ents, ""), "my.part", "Part")?;
        assert_eq!(s.graphics.len(), 1, "the line comes in: {:?}", s.graphics);
        assert_eq!(
            warnings,
            ["1 block insert not drawn: its block is not in the file (NOPE)"]
        );

        // The block is there: drawn, and nothing said.
        let blocks = "0\nBLOCK\n2\nNOPE\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let (s, warnings) = symbol_with_warnings(&dxf(&ents, blocks), "my.part", "Part")?;
        assert_eq!(s.graphics.len(), 2);
        assert!(warnings.is_empty(), "{warnings:?}");

        // Several missing blocks make one line, naming the first few; one with no name too.
        let ents: String = ["A", "B", "B", "C", "D"]
            .iter()
            .map(|b| format!("0\nINSERT\n2\n{b}\n10\n0\n20\n0\n"))
            .chain(["0\nINSERT\n10\n0\n20\n0\n".to_owned()])
            .collect();
        let (_, warnings) = symbol_with_warnings(&dxf(&format!("{line}{ents}"), ""), "my.part", "Part")?;
        assert_eq!(
            warnings,
            ["6 block inserts not drawn: their block is not in the file ((no name), A, B, ...)"]
        );

        // A name with control characters is shown without them.
        let ents = format!("{line}0\nINSERT\n2\nX\u{1b}[2J\n10\n0\n20\n0\n");
        let (_, warnings) = symbol_with_warnings(&dxf(&ents, ""), "my.part", "Part")?;
        assert_eq!(
            warnings,
            ["1 block insert not drawn: its block is not in the file (X?[2J)"]
        );

        // A long name inside a block placed as an array: cut short, every copy counted.
        let long = "L".repeat(10_000);
        let blocks = format!("0\nBLOCK\n2\nARR\n0\nINSERT\n2\n{long}\n10\n0\n20\n0\n0\nENDBLK\n");
        let ents = format!("{line}0\nINSERT\n2\nARR\n10\n0\n20\n0\n70\n4\n71\n5\n44\n1\n45\n1\n");
        let (_, warnings) = symbol_with_warnings(&dxf(&ents, &blocks), "my.part", "Part")?;
        let short = "L".repeat(MISSING_BLOCK_NAME_LEN);
        assert_eq!(
            warnings,
            [format!(
                "20 block inserts not drawn: their block is not in the file ({short})"
            )]
        );

        // Leading spaces count toward the cut too: a name past them is not looked for.
        let spaced = format!("{}X", " ".repeat(10_000));
        let blocks = format!("0\nBLOCK\n2\nARR\n0\nINSERT\n2\n{spaced}\n10\n0\n20\n0\n0\nENDBLK\n");
        let (_, warnings) = symbol_with_warnings(&dxf(&ents, &blocks), "my.part", "Part")?;
        assert_eq!(
            warnings,
            ["20 block inserts not drawn: their block is not in the file ((no name))"]
        );
        Ok(())
    }

    #[test]
    fn page_with_known_block_and_exploded_block() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nWC.COIL\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n\
                      0\nBLOCK\n2\nLOGO\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nLINE\n10\n0\n20\n0\n11\n0\n21\n1\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n50\n20\n100\n66\n1\n0\nATTRIB\n2\nTAG\n1\n-K7\n\
                    0\nINSERT\n2\nLOGO\n10\n0\n20\n0\n41\n2\n\
                    0\nLWPOLYLINE\n90\n3\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        assert_eq!(p.symbols.len(), 1);
        assert_eq!(p.symbols[0].tag.as_ref().map(|t| t.to_string()).as_deref(), Some("-K7"));
        assert_eq!(p.graphics.len(), 3, "logo exploded into two lines plus the polyline");
        Ok(())
    }

    /// A line whose ends overflow once scaled is left out and counted, and a drawing left with
    /// nothing says why.
    #[test]
    fn a_line_that_overflows_once_placed_is_left_out_and_said() -> Result<()> {
        let ents = "0\nLINE\n10\n0\n20\n0\n11\n1e308\n21\n0\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n";
        let p = page(&dxf(ents, ""), 10.0, &BTreeSet::new())?;
        assert_eq!(p.graphics.len(), 1, "{:?}", p.graphics);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 line whose ends are not numbers")),
            "{:?}",
            p.warnings
        );
        let only = "0\nLINE\n10\n0\n20\n0\n11\n1e308\n21\n0\n";
        let Err(err) = page(&dxf(only, ""), 10.0, &BTreeSet::new()) else {
            unreachable!("nothing left to draw");
        };
        assert!(err.to_string().contains("1 line whose ends are not numbers"), "{err}");
        Ok(())
    }

    /// An entity too far out to move onto the page is left out and said; the rest is moved
    /// from where it lies, so it keeps its shape (a far-off line would drag it out of range).
    #[test]
    fn a_line_too_far_out_is_left_out_and_the_rest_keeps_its_shape() -> Result<()> {
        let ents = "0\nLINE\n10\n-1e308\n20\n0\n11\n1e308\n21\n0\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        // The ordinary line keeps its ends and length, at the frame's corner.
        let [Shape::Line { a, b }] = p.graphics.as_slice() else {
            unreachable!("{:?}", p.graphics);
        };
        assert_eq!((*a, *b), (Point::new(20.0, 20.0), Point::new(25.0, 20.0)));
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity more than 1000 km from the rest of the drawing")),
            "{:?}",
            p.warnings
        );
        let only = "0\nLINE\n10\n-1e308\n20\n0\n11\n1e308\n21\n0\n";
        let Err(err) = page(&dxf(only, ""), 1.0, &BTreeSet::new()) else {
            unreachable!("nothing left to draw");
        };
        assert!(err.to_string().contains("1000 km"), "{err}");
        Ok(())
    }

    /// A symbol whose position overflows once scaled is left out and said; the others stay.
    #[test]
    fn a_symbol_placed_out_of_range_is_left_out_and_the_rest_kept() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n0\nINSERT\n2\nWC.COIL\n10\n1e308\n20\n0\n";
        let p = page(&dxf(ents, ""), 10.0, &known)?;
        assert_eq!(p.symbols.len(), 1, "{:?}", p.symbols);
        assert_eq!(p.symbols[0].at, Point::new(20.0, 20.0));
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity whose size is not a number once placed")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// Lines too long for any window are left out before the middle is found, so they cannot
    /// pull it away from a compact drawing far out.
    #[test]
    fn lines_too_long_to_place_do_not_move_the_middle() -> Result<()> {
        let long = "0\nLINE\n10\n-1e12\n20\n0\n11\n1e12\n21\n0\n";
        let ents = format!("{long}{long}0\nLINE\n10\n2e9\n20\n0\n11\n2000000005\n21\n0\n");
        let p = page(&dxf(&ents, ""), 1.0, &BTreeSet::new())?;
        let [Shape::Line { a, b }] = p.graphics.as_slice() else {
            unreachable!("{:?}", p.graphics);
        };
        assert_eq!((*a, *b), (Point::new(20.0, 20.0), Point::new(25.0, 20.0)));
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("2 entities more than 1000 km from the rest")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// A drawing very far from its own origin still lands at the frame offset, its size kept.
    #[test]
    fn a_drawing_very_far_out_keeps_the_frame_offset_and_its_length() -> Result<()> {
        let ents = "0\nLINE\n10\n1e18\n20\n0\n11\n1000000000000000128\n21\n0\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        let [Shape::Line { a, b }] = p.graphics.as_slice() else {
            unreachable!("{:?}", p.graphics);
        };
        assert_eq!((*a, *b), (Point::new(20.0, 20.0), Point::new(148.0, 20.0)));
        Ok(())
    }

    /// One stray line far away counts once in finding the middle, not once per end, so it
    /// cannot outvote two symbols and drag the page to itself.
    #[test]
    fn a_stray_line_counts_once_and_cannot_outvote_the_symbols() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n0\nINSERT\n2\nWC.COIL\n10\n5\n20\n0\n\
                    0\nLINE\n10\n1e12\n20\n0\n11\n1000000000005\n21\n0\n";
        let p = page(&dxf(ents, ""), 1.0, &known)?;
        assert_eq!(p.symbols.len(), 2, "{:?}", p.symbols);
        assert!(p.graphics.is_empty(), "{:?}", p.graphics);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity more than 1000 km from the rest")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// A compact drawing far from its own origin (map coordinates) is moved onto the page whole.
    #[test]
    fn a_drawing_far_from_its_origin_comes_onto_the_page_whole() -> Result<()> {
        let ents = "0\nLINE\n10\n2e9\n20\n0\n11\n2000000005\n21\n0\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        let [Shape::Line { a, b }] = p.graphics.as_slice() else {
            unreachable!("{:?}", p.graphics);
        };
        assert_eq!((*a, *b), (Point::new(20.0, 20.0), Point::new(25.0, 20.0)));
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        Ok(())
    }

    /// A text whose height overflows once scaled is left out and said (its bounds are only its
    /// anchor); an ordinary text comes through unchanged and survives a save and reload.
    #[test]
    fn a_text_whose_height_overflows_once_scaled_is_left_out_and_said() -> Result<()> {
        let ents = "0\nTEXT\n10\n0\n20\n0\n40\n1e308\n1\nHUGE\n0\nTEXT\n10\n0\n20\n0\n40\n2.5\n1\nA1\n";
        let p = page(&dxf(ents, ""), 10.0, &BTreeSet::new())?;
        let [Shape::Text { text, height, .. }] = p.graphics.as_slice() else {
            unreachable!("{:?}", p.graphics);
        };
        assert_eq!((text.as_str(), *height), ("A1", 25.0));
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity whose size is not a number once placed")),
            "{:?}",
            p.warnings
        );
        let json = serde_json::to_string(&p.graphics).map_err(|e| Error::Format(e.to_string()))?;
        let back: Vec<Shape> = serde_json::from_str(&json).map_err(|e| Error::Format(e.to_string()))?;
        assert_eq!(back, p.graphics);
        Ok(())
    }

    /// A circle whose radius overflows once scaled is left out and said, never saved as a
    /// radius that is not a number.
    #[test]
    fn a_circle_whose_radius_overflows_once_scaled_is_left_out_and_said() -> Result<()> {
        let ents = "0\nCIRCLE\n10\n0\n20\n0\n40\n1e308\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n";
        let p = page(&dxf(ents, ""), 10.0, &BTreeSet::new())?;
        assert_eq!(p.graphics.len(), 1, "{:?}", p.graphics);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity whose size is not a number once placed")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// A symbol's rotation is read as a quarter turn; a huge angle (a damaged file, or a DWG
    /// angle of -1e18 radians) does not overflow.
    #[test]
    fn a_symbol_rotation_of_any_size_is_read() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        for (angle, want) in [
            ("90", Rotation::R270),
            ("-90", Rotation::R90),
            ("450", Rotation::R270),
            ("-5.7e19", Rotation::R0),
            ("1e300", Rotation::R0),
        ] {
            let ents = format!("0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n{angle}\n");
            let p = page(&dxf(&ents, ""), 1.0, &known)?;
            assert_eq!(p.symbols.len(), 1, "{angle}");
            assert_eq!(p.symbols[0].rotation, want, "{angle}");
        }
        Ok(())
    }

    /// A symbol turned by an angle that is not a right angle is placed at the nearest one, and
    /// the import says so, naming the symbol and the angle (#1793).
    #[test]
    fn a_symbol_at_an_odd_angle_is_turned_to_a_right_angle_and_said() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string(), "wc.lamp".to_string()].into();
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n45\n\
                    0\nINSERT\n2\nWC.COIL\n10\n9\n20\n0\n50\n100\n\
                    0\nINSERT\n2\nWC.LAMP\n10\n0\n20\n9\n50\n90\n";
        let p = page(&dxf(ents, ""), 1.0, &known)?;
        let rotations: Vec<Rotation> = p.symbols.iter().map(|s| s.rotation).collect();
        // 45 rounds up to a quarter turn, 100 down to one; DXF angles run the other way round.
        assert_eq!(rotations, [Rotation::R270, Rotation::R270, Rotation::R270]);
        let odd: Vec<&String> = p
            .warnings
            .iter()
            .filter(|w| w.contains("nearest right angle"))
            .collect();
        assert_eq!(odd.len(), 1, "{:?}", p.warnings);
        assert!(
            odd.iter()
                .any(|w| w.starts_with("wc.coil: 2 placed, the first at 45 degrees")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// The angle is rounded once, to the nearest quarter turn: 44.6 is nearer 0 than 90, and
    /// 89.6 is near but not at a right angle, so it is said. The warning gives the angle as the
    /// file does.
    #[test]
    fn a_fractional_angle_takes_the_nearest_quarter_turn_and_is_said() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        for (angle, want) in [
            ("44.6", Rotation::R0),
            ("45.4", Rotation::R270),
            ("89.6", Rotation::R270),
            ("-100", Rotation::R90),
        ] {
            let ents = format!("0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n{angle}\n");
            let p = page(&dxf(&ents, ""), 1.0, &known)?;
            assert_eq!(p.symbols.first().map(|s| s.rotation), Some(want), "{angle}");
            let said = format!("wc.coil: 1 placed at {angle} degrees, turned to the nearest right angle");
            assert!(
                p.warnings.iter().any(|w| w.starts_with(&said)),
                "{angle}: {:?}",
                p.warnings
            );
        }
        Ok(())
    }

    /// An angle out of range is said as left unturned, apart from the rounded ones, whichever
    /// comes first.
    #[test]
    fn an_angle_out_of_range_is_said_as_left_unturned() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let at = |angle: &str| format!("0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n{angle}\n");
        let said = |ents: &str| -> Result<Vec<String>> {
            let p = page(&dxf(ents, ""), 1.0, &known)?;
            Ok(p.warnings.into_iter().filter(|w| w.starts_with("wc.coil:")).collect())
        };
        assert_eq!(
            said(&at("1e9"))?,
            ["wc.coil: 1 placed at an angle out of range, left unturned"]
        );
        let both = "wc.coil: 1 placed at 45 degrees, turned to the nearest right angle (symbols only turn in \
                    right angles); 1 placed at an angle out of range, left unturned";
        assert_eq!(said(&format!("{}{}", at("45"), at("1e9")))?, [both]);
        assert_eq!(said(&format!("{}{}", at("1e9"), at("45")))?, [both]);
        Ok(())
    }

    /// An array counts each copy it places.
    #[test]
    fn an_array_at_an_odd_angle_counts_its_copies() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n45\n70\n3\n71\n2\n44\n10\n45\n10\n";
        let p = page(&dxf(ents, ""), 1.0, &known)?;
        assert_eq!(p.symbols.len(), 6);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.starts_with("wc.coil: 6 placed, the first at 45 degrees")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// A WIPEOUT drawn after a symbol INSERT it covers is marked to be drawn over the symbols,
    /// so it hides the symbol as in the file (#2101); one drawn before the symbol, or one beside
    /// it, stays in the graphics' order (#2085). None of them is warned about.
    #[test]
    fn a_mask_drawn_over_a_symbol_is_drawn_over_the_symbols() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let insert = "0\nINSERT\n2\nWC.COIL\n10\n20\n20\n25\n";
        // A 30 x 15 mask from (10, 20) to (40, 35): covers the insertion point (20, 25).
        let over = "0\nWIPEOUT\n10\n10\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        // The same mask moved to (100, 20): beside the symbol.
        let beside = over.replacen("10\n10\n", "10\n100\n", 1);
        let said = |p: &ImportedPage| {
            p.warnings
                .iter()
                .filter(|w| w.contains("WIPEOUT"))
                .cloned()
                .collect::<Vec<_>>()
        };
        // Each mask on the page, and whether it is drawn over the symbols.
        let masks = |p: &ImportedPage| {
            p.graphics
                .iter()
                .filter_map(|g| match g {
                    Shape::Mask { over, .. } => Some(*over),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let line = "0\nLINE\n10\n0\n20\n0\n11\n5\n21\n5\n";

        let after = page(&dxf(&format!("{insert}{over}"), ""), 1.0, &known)?;
        assert_eq!(after.symbols.len(), 1, "{after:?}");
        assert_eq!(masks(&after), [true], "{after:?}");
        assert!(said(&after).is_empty(), "{:?}", after.warnings);

        let before = page(&dxf(&format!("{over}{insert}"), ""), 1.0, &known)?;
        assert_eq!(before.symbols.len(), 1, "{before:?}");
        assert_eq!(masks(&before), [false], "{before:?}");
        assert!(said(&before).is_empty(), "{:?}", before.warnings);

        let aside = page(&dxf(&format!("{insert}{beside}"), ""), 1.0, &known)?;
        assert_eq!(masks(&aside), [false], "{aside:?}");

        // The entities around a marked mask keep their order, and only the covering masks are
        // marked.
        let mixed = page(
            &dxf(&format!("{line}{insert}{over}{line}{beside}{over}{line}"), ""),
            1.0,
            &known,
        )?;
        assert_eq!(masks(&mixed), [true, false, true], "{mixed:?}");
        let kinds: Vec<&str> = mixed
            .graphics
            .iter()
            .map(|g| match g {
                Shape::Line { .. } => "line",
                Shape::Mask { .. } => "mask",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["line", "mask", "line", "mask", "mask", "line"]);
        assert!(said(&mixed).is_empty(), "{:?}", mixed.warnings);

        // Symbol A, a mask over it, then symbol B under the same mask: the file draws B over the
        // mask, so the mask stays under the symbols (B visible, A too) and is warned about.
        let a_then_b = page(&dxf(&format!("{insert}{over}{insert}"), ""), 1.0, &known)?;
        assert_eq!(a_then_b.symbols.len(), 2, "{a_then_b:?}");
        assert_eq!(masks(&a_then_b), [false], "{a_then_b:?}");
        assert_eq!(said(&a_then_b).len(), 1, "{:?}", a_then_b.warnings);
        // A symbol placed after the mask but beside it does not keep the mask under.
        let b_aside = insert.replacen("10\n20\n", "10\n200\n", 1);
        let a_then_aside = page(&dxf(&format!("{insert}{over}{b_aside}"), ""), 1.0, &known)?;
        assert_eq!(masks(&a_then_aside), [true], "{a_then_aside:?}");
        assert!(said(&a_then_aside).is_empty(), "{:?}", a_then_aside.warnings);
        // A later mask over B keeps the earlier mask under too (it would be drawn over B with
        // the later one), and only the later one goes over the symbols.
        let both = page(&dxf(&format!("{insert}{over}{insert}{over}"), ""), 1.0, &known)?;
        assert_eq!(masks(&both), [false, true], "{both:?}");
        assert_eq!(said(&both).len(), 1, "{:?}", both.warnings);
        // A fill after the mask, with symbol B placed after the fill away from the mask: the
        // fill would be drawn over B with the mask, so the mask stays under and is warned about.
        let solid = "0\nSOLID\n10\n190\n20\n20\n11\n210\n21\n20\n12\n190\n22\n30\n13\n210\n23\n30\n";
        let a_fill_b = page(&dxf(&format!("{insert}{over}{solid}{b_aside}"), ""), 1.0, &known)?;
        assert_eq!(masks(&a_fill_b), [false], "{a_fill_b:?}");
        assert_eq!(said(&a_fill_b).len(), 1, "{:?}", a_fill_b.warnings);
        // The same with the fill inside a dimension's block.
        let dim = "0\nDIMENSION\n2\n*D1\n10\n0\n20\n0\n";
        let d1 = format!("0\nBLOCK\n2\n*D1\n10\n0\n20\n0\n{solid}0\nENDBLK\n");
        let a_dim_b = page(&dxf(&format!("{insert}{over}{dim}{b_aside}"), &d1), 1.0, &known)?;
        assert_eq!(masks(&a_dim_b), [false], "{a_dim_b:?}");
        assert_eq!(said(&a_dim_b).len(), 1, "{:?}", a_dim_b.warnings);
        // A fill and a line after the mask with no symbol after them keep the mask over.
        let a_fill = page(&dxf(&format!("{b_aside}{insert}{over}{solid}{line}"), ""), 1.0, &known)?;
        assert_eq!(masks(&a_fill), [true], "{a_fill:?}");
        assert!(said(&a_fill).is_empty(), "{:?}", a_fill.warnings);
        Ok(())
    }

    /// A mask is checked against where a symbol's block draws, not only its insertion point
    /// (#2134): a WIPEOUT over part of symbol A away from its insertion point hides A, and a
    /// symbol B placed after an over-mask that it overlaps only by its drawing (turned or not)
    /// keeps the mask under the symbols, with the warning. A symbol whose block is not in the
    /// file still stands for its insertion point.
    #[test]
    fn a_mask_is_checked_against_a_symbol_s_drawing() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        // The symbol's block draws a line 50 long to the right of its insertion point.
        let block = "0\nBLOCK\n2\nWC.COIL\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n50\n21\n0\n0\nENDBLK\n";
        let a = "0\nINSERT\n2\nWC.COIL\n10\n20\n20\n25\n";
        // A 30 x 15 mask from (50, 20) to (80, 35): over A's line from (20, 25) to (70, 25),
        // not over its insertion point.
        let part = "0\nWIPEOUT\n10\n50\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        // The same mask from (10, 20) to (40, 35): over A's insertion point.
        let over = part.replacen("10\n50\n", "10\n10\n", 1);
        let said = |p: &ImportedPage| p.warnings.iter().filter(|w| w.contains("WIPEOUT")).count();
        let masks = |p: &ImportedPage| {
            p.graphics
                .iter()
                .filter_map(|g| match g {
                    Shape::Mask { over, .. } => Some(*over),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let p = page(&dxf(&format!("{a}{part}"), block), 1.0, &known)?;
        assert_eq!(masks(&p), [true], "the mask over A's drawing hides A: {p:?}");
        assert_eq!(said(&p), 0, "{:?}", p.warnings);
        // Without the block in the file, only the insertion point is known.
        let p = page(&dxf(&format!("{a}{part}"), ""), 1.0, &known)?;
        assert_eq!(masks(&p), [false], "{p:?}");
        // Mirrored, A's line runs to the left, away from the mask.
        let mirrored = a.replacen("20\n25\n", "20\n25\n41\n-1\n", 1);
        let p = page(&dxf(&format!("{mirrored}{part}"), block), 1.0, &known)?;
        assert_eq!(masks(&p), [false], "{p:?}");

        // B at (0, 30): its line from (0, 30) to (50, 30) runs under the mask over A, its
        // insertion point does not.
        let b = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n30\n";
        // B at (25, 0) turned a quarter: its line runs up from (25, 0) to (25, 50).
        let b_turned = "0\nINSERT\n2\nWC.COIL\n10\n25\n20\n0\n50\n90\n";
        // B at (0, 100): nowhere near the mask.
        let b_away = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n100\n";
        for (name, b, want, warned) in [
            ("under by its drawing", b, [false], 1),
            ("turned", b_turned, [false], 1),
            ("away", b_away, [true], 0),
        ] {
            let p = page(&dxf(&format!("{a}{over}{b}"), block), 1.0, &known)?;
            assert_eq!(p.symbols.len(), 2, "{name}: {p:?}");
            assert_eq!(masks(&p), want, "{name}: {p:?}");
            assert_eq!(said(&p), warned, "{name}: {:?}", p.warnings);
        }
        Ok(())
    }

    /// A block of POINTs alone, or one drawn only in part before the work ran out, stands for
    /// its insertion point; a block drawn in full with exactly the work left is measured
    /// (#2146 review).
    #[test]
    fn a_symbol_extent_falls_back_to_the_insertion_point() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nP\n10\n0\n20\n0\n0\nPOINT\n10\n50\n20\n0\n0\nENDBLK\n\
            0\nBLOCK\n2\nL\n10\n0\n20\n0\n0\nLINE\n10\n100\n20\n100\n11\n110\n21\n100\n\
            0\nLINE\n10\n-10\n20\n0\n11\n10\n21\n0\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nP\n10\n0\n20\n0\n0\nINSERT\n2\nL\n10\n0\n20\n0\n";
        let d = parse(&dxf(ents, blocks))?;
        let [points, lines] = d.entities.as_slice() else {
            unreachable!("two inserts: {:?}", d.entities.len())
        };
        let mut budget = Budget::new(SYMBOL_EXTENT_WORK);
        assert_eq!(
            symbol_extent(&d, points, (0.0, 0.0), &mut BTreeMap::new(), &mut budget),
            [(0.0, 0.0)]
        );
        // One of the two lines drawn: not measured, and not remembered as measured.
        let mut extents = BTreeMap::new();
        let mut budget = Budget::new(1);
        assert_eq!(
            symbol_extent(&d, lines, (0.0, 0.0), &mut extents, &mut budget),
            [(0.0, 0.0)]
        );
        assert_eq!(extents.get("L"), Some(&None), "{extents:?}");
        // Both lines with exactly the work left.
        let mut budget = Budget::new(2);
        assert_eq!(
            symbol_extent(&d, lines, (0.0, 0.0), &mut BTreeMap::new(), &mut budget),
            [(-10.0, 0.0), (110.0, 0.0), (110.0, 100.0), (-10.0, 100.0)]
        );
        assert_eq!(budget.entities, 0);
        Ok(())
    }

    /// The cover check stops once its work runs out, instead of testing every symbol against
    /// every edge of every mask (#2085).
    #[test]
    fn the_mask_cover_check_is_bounded() -> Result<()> {
        let ents = "0\nWIPEOUT\n10\n10\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        let d = parse(&dxf(ents, ""))?;
        let Some(e) = d.entities.first() else {
            unreachable!("no entity read")
        };
        // Four steps to place the outline's points, one for the symbol and four for the edges.
        let mut work = 8;
        assert_eq!(
            covers_a_placed_symbol(&d, e, &[vec![(20.0, 25.0)]], &mut work, &mut BTreeMap::new()),
            None,
            "9 steps, 8 left"
        );
        // A check that takes exactly the steps left is complete.
        let mut work = 9;
        assert_eq!(
            covers_a_placed_symbol(&d, e, &[vec![(20.0, 25.0)]], &mut work, &mut BTreeMap::new()),
            Some(true)
        );
        assert_eq!(work, 0);
        // Symbols outside the mask's box cost a step each, too (#2100 review).
        let far = vec![vec![(500.0, 500.0)]; 10];
        let mut work = 14;
        assert_eq!(
            covers_a_placed_symbol(&d, e, &far, &mut work, &mut BTreeMap::new()),
            Some(false)
        );
        assert_eq!(work, 0);
        let mut work = 13;
        assert_eq!(
            covers_a_placed_symbol(&d, e, &far, &mut work, &mut BTreeMap::new()),
            None
        );
        Ok(())
    }

    /// A mask inside a block drawn after a symbol it covers is checked like a WIPEOUT of its
    /// own, where the block reference places it (#2107): marked to be drawn over the symbols, or
    /// kept under and warned about when a symbol placed after it lies under it too. A block mask
    /// placed before the symbol, or beside it, is not.
    #[test]
    fn a_mask_in_a_block_is_checked_where_it_is_placed() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let insert = "0\nINSERT\n2\nWC.COIL\n10\n20\n20\n25\n";
        // In the block, a 30 x 15 mask from (110, 20) to (140, 35); the block placed 100 to the
        // left puts it from (10, 20) to (40, 35), over the symbol's insertion point (20, 25).
        let wipeout = "0\nWIPEOUT\n10\n110\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        let blocks = format!(
            "0\nBLOCK\n2\nM\n10\n0\n20\n0\n{wipeout}0\nENDBLK\n\
             0\nBLOCK\n2\nOUTER\n10\n0\n20\n0\n0\nINSERT\n2\nM\n10\n0\n20\n0\n0\nENDBLK\n"
        );
        let mask = "0\nINSERT\n2\nM\n10\n-100\n20\n0\n";
        let unplaced = "0\nINSERT\n2\nM\n10\n0\n20\n0\n";
        let nested = "0\nINSERT\n2\nOUTER\n10\n-100\n20\n0\n";
        let said = |p: &ImportedPage| p.warnings.iter().filter(|w| w.contains("WIPEOUT")).count();
        let masks = |p: &ImportedPage| {
            p.graphics
                .iter()
                .filter_map(|g| match g {
                    Shape::Mask { over, .. } => Some(*over),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        for (name, ents, want, warned) in [
            ("after", format!("{insert}{mask}"), vec![true], 0),
            ("nested after", format!("{insert}{nested}"), vec![true], 0),
            ("before", format!("{mask}{insert}"), vec![false], 0),
            ("beside", format!("{insert}{unplaced}"), vec![false], 0),
            (
                "a symbol after it under it",
                format!("{insert}{mask}{insert}"),
                vec![false],
                1,
            ),
            (
                "a symbol after it, under a later block mask",
                format!("{insert}{mask}{insert}{mask}"),
                vec![false, true],
                1,
            ),
            // A block mask is checked against later symbols only by their insertion point, so
            // one drawn after a mask over the symbols and before any later symbol keeps the
            // masks before it under the symbols, as a fill does (#2107 review).
            (
                "a block mask beside, then a symbol elsewhere",
                format!("{insert}{mask}{unplaced}0\nINSERT\n2\nWC.COIL\n10\n500\n20\n500\n"),
                vec![false, false],
                1,
            ),
        ] {
            let p = page(&dxf(&ents, &blocks), 1.0, &known)?;
            assert_eq!(masks(&p), want, "{name}: {p:?}");
            assert_eq!(said(&p), warned, "{name}: {:?}", p.warnings);
        }

        // A mask in a huge array of copies takes the check's work, which stops and says so
        // instead of placing every copy.
        let array = "0\nINSERT\n2\nM\n10\n5000\n20\n0\n70\n100000\n71\n100000\n44\n1\n45\n1\n";
        let d = parse(&dxf(&format!("{insert}{array}"), &blocks))?;
        let Some(e) = d.entities.get(1) else {
            unreachable!("no array read")
        };
        let mut work = 1_000;
        assert_eq!(
            covers_a_placed_symbol(&d, e, &[vec![(20.0, 25.0)]], &mut work, &mut BTreeMap::new()),
            None
        );
        Ok(())
    }

    /// A block's mask is checked where each placement puts it (#2107 review): a block base
    /// point, a scale, a turn, a copy of an array other than the first, and a DIMENSION's block.
    #[test]
    fn a_block_mask_is_checked_under_each_placement() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        // In block M, a 30 x 15 mask from (110, 20) to (140, 35); block B is M with its base
        // point at (100, 0).
        let wipeout = "0\nWIPEOUT\n10\n110\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        let blocks = format!(
            "0\nBLOCK\n2\nM\n10\n0\n20\n0\n{wipeout}0\nENDBLK\n0\nBLOCK\n2\nB\n10\n100\n20\n0\n{wipeout}0\nENDBLK\n"
        );
        for (name, ent, at, covered) in [
            ("base point", "0\nINSERT\n2\nB\n10\n0\n20\n0\n", (20.0, 25.0), true),
            (
                "base point, not where unmoved",
                "0\nINSERT\n2\nB\n10\n0\n20\n0\n",
                (120.0, 25.0),
                false,
            ),
            // Twice the size: (220, 40) to (280, 70), moved 200 left.
            (
                "scaled",
                "0\nINSERT\n2\nM\n10\n-200\n20\n0\n41\n2\n42\n2\n",
                (50.0, 50.0),
                true,
            ),
            (
                "scaled, not at the unscaled place",
                "0\nINSERT\n2\nM\n10\n-200\n20\n0\n41\n2\n42\n2\n",
                (-75.0, 25.0),
                false,
            ),
            // A quarter turn: (-35, 110) to (-20, 140).
            (
                "turned",
                "0\nINSERT\n2\nM\n10\n0\n20\n0\n50\n90\n",
                (-25.0, 125.0),
                true,
            ),
            (
                "turned, not unturned",
                "0\nINSERT\n2\nM\n10\n0\n20\n0\n50\n90\n",
                (120.0, 25.0),
                false,
            ),
            // Three copies 450 apart from -1000: the third is 100 to the left.
            (
                "third copy of an array",
                "0\nINSERT\n2\nM\n10\n-1000\n20\n0\n70\n3\n44\n450\n",
                (20.0, 25.0),
                true,
            ),
            (
                "no third copy",
                "0\nINSERT\n2\nM\n10\n-1000\n20\n0\n70\n2\n44\n450\n",
                (20.0, 25.0),
                false,
            ),
            (
                "dimension block",
                "0\nDIMENSION\n2\nM\n10\n0\n20\n0\n",
                (120.0, 25.0),
                true,
            ),
        ] {
            let d = parse(&dxf(ent, &blocks))?;
            let Some(e) = d.entities.first() else {
                unreachable!("{name}: nothing read")
            };
            let mut work = MASK_COVER_WORK;
            assert_eq!(
                covers_a_placed_symbol(&d, e, &[vec![at]], &mut work, &mut BTreeMap::new()),
                Some(covered),
                "{name}"
            );
            // On the page: a symbol placed there, then the block. Its mask is drawn over the
            // symbols when it covers the symbol, else under them; nothing is warned about.
            let symbol = format!("0\nINSERT\n2\nWC.COIL\n10\n{}\n20\n{}\n", at.0, at.1);
            let p = page(&dxf(&format!("{symbol}{ent}"), &blocks), 1.0, &known)?;
            let over: Vec<bool> = p
                .graphics
                .iter()
                .filter_map(|g| match g {
                    Shape::Mask { over, .. } => Some(*over),
                    _ => None,
                })
                .collect();
            assert!(!over.is_empty(), "{name}: the mask is drawn: {p:?}");
            assert!(over.iter().all(|&o| o == covered), "{name}: {over:?}");
            assert!(
                p.warnings.iter().all(|w| !w.contains("WIPEOUT")),
                "{name}: {:?}",
                p.warnings
            );
        }
        Ok(())
    }

    /// Whether a block holds a mask is known per depth it is reached at: a block first reached
    /// so deep that its mask is past the nesting limit still holds one when reached from the
    /// top (#2107 review).
    #[test]
    fn a_block_reached_deep_first_still_holds_its_mask_from_the_top() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nM\n10\n0\n20\n0\n0\nWIPEOUT\n10\n0\n20\n0\n11\n1\n21\n0\n12\n0\n22\n1\n\
            13\n1\n23\n1\n71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n0\nENDBLK\n\
            0\nBLOCK\n2\nP\n10\n0\n20\n0\n0\nINSERT\n2\nM\n10\n0\n20\n0\n0\nENDBLK\n";
        let d = parse(&dxf("0\nINSERT\n2\nP\n10\n0\n20\n0\n", blocks))?;
        let Some(e) = d.entities.first() else {
            unreachable!("nothing read")
        };
        let mut seen = BTreeMap::new();
        assert!(
            !holds_a_mask(&d, e, MAX_NESTING - 1, &mut seen),
            "M is past the limit there"
        );
        assert!(holds_a_mask(&d, e, 0, &mut seen), "from the top, M is within it");
        Ok(())
    }

    /// A WIPEOUT whose extrusion points down (230 = -1) is drawn mirrored, and is checked
    /// against the symbols where it is drawn (#2100 review).
    #[test]
    fn a_mirrored_mask_is_checked_where_it_is_drawn() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        // The mask of the test above, from (10, 20) to (40, 35), mirrored to (-40, 20)..(-10, 35).
        let over = "0\nWIPEOUT\n10\n10\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n230\n-1\n";
        let marked = |p: &ImportedPage| p.graphics.iter().any(|g| matches!(g, Shape::Mask { over: true, .. }));
        let mirrored = page(
            &dxf(&format!("0\nINSERT\n2\nWC.COIL\n10\n-20\n20\n25\n{over}"), ""),
            1.0,
            &known,
        )?;
        assert!(marked(&mirrored), "{mirrored:?}");
        let unmirrored = page(
            &dxf(&format!("0\nINSERT\n2\nWC.COIL\n10\n20\n20\n25\n{over}"), ""),
            1.0,
            &known,
        )?;
        assert!(!marked(&unmirrored), "{unmirrored:?}");
        Ok(())
    }

    /// Right angles are placed as they are, without a warning.

    #[test]
    fn a_symbol_at_a_right_angle_is_not_warned_about() -> Result<()> {
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        for angle in ["0", "90", "180", "270", "-90", "450"] {
            let ents = format!("0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n50\n{angle}\n");
            let p = page(&dxf(&ents, ""), 1.0, &known)?;
            assert!(
                p.warnings.iter().all(|w| !w.contains("nearest right angle")),
                "{angle}: {:?}",
                p.warnings
            );
        }
        Ok(())
    }

    #[test]
    fn invisible_entities_are_not_drawn() -> Result<()> {
        // A visible and an invisible (60 = 1) line, and a visible and an invisible insert of a
        // block with one line: only the visible ones are drawn, and nothing is said.
        let blocks = "0\nBLOCK\n2\nBOX\n0\nLINE\n10\n0\n20\n0\n11\n0\n21\n7\n0\nENDBLK\n";
        let ents = "0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n\
                    0\nLINE\n60\n1\n10\n0\n20\n0\n11\n9\n21\n0\n\
                    0\nINSERT\n2\nBOX\n10\n20\n20\n0\n\
                    0\nINSERT\n2\nBOX\n60\n1\n10\n40\n20\n0\n";
        let (shapes, skipped) = drawn(ents, blocks)?;
        let lines: Vec<(Point, Point)> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Line { a, b } => Some((*a, *b)),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            [
                (Point::new(0.0, 0.0), Point::new(5.0, 0.0)),
                (Point::new(20.0, 0.0), Point::new(20.0, -7.0))
            ],
            "{shapes:?}"
        );
        assert!(skipped.is_empty(), "{skipped:?}");
        // On a symbol's pin layer an invisible point still marks a pin.
        let sym = symbol(
            &dxf(
                "0\nPOINT\n8\nPIN\n60\n1\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n",
                "",
            ),
            "s",
            "S",
        )?;
        assert_eq!(sym.pins.len(), 1);
        // So does an invisible point on any other layer: a POINT marks a pin wherever it is.
        let sym = symbol(
            &dxf(
                "0\nPOINT\n8\n0\n60\n1\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n",
                "",
            ),
            "s",
            "S",
        )?;
        assert_eq!(sym.pins.len(), 1);
        // An invisible INSERT on a pin layer is left out with its whole block: neither the
        // line nor the pin inside it is kept.
        let blocks = "0\nBLOCK\n2\nPINBOX\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n0\n21\n7\n\
                      0\nPOINT\n8\nPIN\n10\n0\n20\n7\n0\nENDBLK\n";
        let ents = "0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n\
                    0\nINSERT\n8\nPIN\n2\nPINBOX\n60\n1\n10\n20\n20\n0\n";
        let sym = symbol(&dxf(ents, blocks), "s", "S")?;
        assert_eq!(sym.pins.len(), 0);
        let lines = sym.graphics.iter().filter(|s| matches!(s, Shape::Line { .. })).count();
        assert_eq!(lines, 1, "{:?}", sym.graphics);
        // On a page an invisible INSERT of a known symbol places nothing, and its attributes
        // are not drawn; the visible one is placed as before.
        let blocks = "0\nBLOCK\n2\nWC.COIL\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nWC.COIL\n60\n1\n10\n0\n20\n0\n66\n1\n\
                    0\nATTRIB\n2\nTAG\n1\n-K1\n10\n0\n20\n5\n\
                    0\nATTRIB\n2\nNOTE\n1\nHidden\n10\n0\n20\n9\n\
                    0\nINSERT\n2\nWC.COIL\n10\n50\n20\n0\n66\n1\n0\nATTRIB\n2\nTAG\n1\n-K2\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        assert_eq!(p.symbols.len(), 1, "{:?}", p.symbols);
        assert_eq!(p.symbols[0].tag.as_ref().map(|t| t.to_string()).as_deref(), Some("-K2"));
        assert!(p.graphics.is_empty(), "{:?}", p.graphics);
        // Inside a visible block, an invisible INSERT's attributes are left out with it, while
        // a visible INSERT's attribute is still drawn.
        let blocks = "0\nBLOCK\n2\nINNER\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n\
                      0\nBLOCK\n2\nOUTER\n\
                      0\nINSERT\n2\nINNER\n60\n1\n10\n0\n20\n0\n66\n1\n\
                      0\nATTRIB\n2\nNOTE\n1\nHidden\n10\n0\n20\n5\n70\n0\n\
                      0\nINSERT\n2\nINNER\n10\n0\n20\n20\n66\n1\n\
                      0\nATTRIB\n2\nNOTE\n1\nShown\n10\n0\n20\n25\n70\n0\n\
                      0\nENDBLK\n";
        let (shapes, skipped) = drawn("0\nINSERT\n2\nOUTER\n10\n0\n20\n0\n", blocks)?;
        let texts: Vec<&str> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Shown"], "{shapes:?}");
        assert!(skipped.is_empty(), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn invisible_attributes_are_not_drawn() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nWC.COIL\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n\
                      0\nBLOCK\n2\nBOX\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n";
        // A plain block with a visible and an invisible (70 bit 1) attribute, and a known
        // symbol whose tag is invisible.
        let ents = "0\nINSERT\n2\nBOX\n10\n0\n20\n0\n66\n1\n\
                    0\nATTRIB\n2\nNOTE\n1\nShown\n10\n0\n20\n5\n70\n0\n\
                    0\nATTRIB\n2\nPART\n1\nHidden 123\n10\n0\n20\n10\n70\n9\n\
                    0\nINSERT\n2\nWC.COIL\n10\n50\n20\n100\n66\n1\n0\nATTRIB\n2\nTAG\n1\n-K7\n70\n1\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        let texts: Vec<&str> = p
            .graphics
            .iter()
            .filter_map(|s| match s {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Shown"], "{:?}", p.graphics);
        assert!(
            p.warnings.is_empty(),
            "an invisible attribute is not a skipped entity: {:?}",
            p.warnings
        );
        assert_eq!(p.symbols.len(), 1);
        assert_eq!(p.symbols[0].tag.as_ref().map(|t| t.to_string()).as_deref(), Some("-K7"));
        Ok(())
    }

    #[test]
    fn a_maker_outline_becomes_a_footprint_at_its_real_size() -> Result<()> {
        // A 22.5 x 100 mm module drawn with its lower-left corner at (500, 300), a screw circle
        // near the top, and a 3D face that is not read.
        let ents = "0\nLWPOLYLINE\n8\nOUTLINE\n90\n4\n70\n1\n10\n500\n20\n300\n10\n522.5\n20\n300\n10\n522.5\n20\n400\n10\n500\n20\n400\n\
                    0\nCIRCLE\n8\n0\n10\n511.25\n20\n395\n40\n2\n\
                    0\n3DFACE\n8\n0\n10\n0\n20\n0\n30\n0\n";
        let (f, warnings) = footprint(&dxf(ents, ""))?;
        assert!((f.width - 22.5).abs() < 1e-9, "{}", f.width);
        assert!((f.height - 100.0).abs() < 1e-9, "{}", f.height);
        assert_eq!(f.shapes.len(), 2);
        let Shape::Circle { center, .. } = &f.shapes[1] else {
            unreachable!("the screw is a circle")
        };
        assert!(
            (center.x - 11.25).abs() < 1e-9 && (center.y - 5.0).abs() < 1e-9,
            "{center:?}"
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(footprint(&dxf("", "")).is_err(), "an empty drawing is refused");
        // Only entities it cannot read: the error names them.
        let Err(e) = footprint(&dxf("0\n3DFACE\n8\n0\n10\n0\n20\n0\n30\n0\n", "")) else {
            unreachable!("nothing readable is refused")
        };
        assert!(e.to_string().contains("3DFACE"), "{e}");
        // A bulged side is an arc: a half circle over a 10 mm chord stands 5 mm high.
        let half = "0\nLWPOLYLINE\n8\n0\n90\n2\n70\n1\n10\n0\n20\n0\n42\n1\n10\n10\n20\n0\n";
        let (f, _) = footprint(&dxf(half, ""))?;
        assert!(
            (f.width - 10.0).abs() < 1e-6 && (f.height - 5.0).abs() < 1e-6,
            "{} x {}",
            f.width,
            f.height
        );
        // A block referenced in another case than it is defined in is still drawn.
        let blocks = "0\nBLOCK\n2\nOUTLINE\n0\nLWPOLYLINE\n90\n4\n70\n1\n10\n0\n20\n0\n10\n20\n20\n0\n10\n20\n20\n40\n10\n0\n20\n40\n0\nENDBLK\n";
        let (f, _) = footprint(&dxf("0\nINSERT\n2\noutline\n10\n0\n20\n0\n", blocks))?;
        assert_eq!((f.width, f.height), (20.0, 40.0));
        // The old POLYLINE/VERTEX form keeps its bulges too.
        let old_form = "0\nPOLYLINE\n8\n0\n70\n1\n0\nVERTEX\n8\n0\n10\n0\n20\n0\n42\n1\n\
                        0\nVERTEX\n8\n0\n10\n10\n20\n0\n0\nSEQEND\n";
        let (f, _) = footprint(&dxf(old_form, ""))?;
        assert!((f.height - 5.0).abs() < 1e-6, "{}", f.height);
        // A polyline scaled past the number range is left out and said, the rest still drawn.
        let huge = "0\nBLOCK\n2\nHUGE\n0\nLWPOLYLINE\n90\n2\n70\n0\n10\n0\n20\n0\n10\n1e308\n20\n0\n0\nENDBLK\n";
        let ents = format!("{half}0\nINSERT\n2\nHUGE\n10\n0\n20\n0\n41\n10\n42\n10\n");
        let (f, warnings) = footprint(&dxf(&ents, huge))?;
        assert!((f.width - 10.0).abs() < 1e-6, "{}", f.width);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("polyline whose points are not numbers")),
            "{warnings:?}"
        );
        assert!(footprint("not a dxf").is_err());
        Ok(())
    }

    #[test]
    fn hostile_input() {
        assert!(symbol("not a dxf", "x", "x").is_err());
        assert!(symbol("AutoCAD Binary DXF\r\n", "x", "x").is_err());
        assert!(symbol(&dxf("", ""), "x", "x").is_err());
        assert!(page(&dxf("", ""), 0.0, &BTreeSet::new()).is_err());
        // A block that inserts itself must not recurse forever.
        let blocks = "0\nBLOCK\n2\nA\n0\nINSERT\n2\nA\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDBLK\n";
        let r = page(&dxf("0\nINSERT\n2\nA\n", blocks), 1.0, &BTreeSet::new());
        assert!(r.is_ok());
        // Truncated pair list and garbage numbers.
        let _ = symbol("0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nNaN\n20", "x", "x");
    }

    #[test]
    fn a_leader_is_drawn_with_its_arrow_head() -> Result<()> {
        let leader = |arrow: u8| {
            format!("0\nLEADER\n8\n0\n71\n{arrow}\n72\n0\n76\n3\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n")
        };
        let near = |a: Point, x: f64, y: f64| (a.x - x).abs() < 1e-9 && (a.y - y).abs() < 1e-9;
        for arrow in [0, 1] {
            let d = parse(&dxf(&leader(arrow), ""))?;
            let mut skipped = BTreeMap::new();
            let mut budget = Budget::new(MAX_DRAWN);
            let (shapes, _) = draw_mapped(&d, &d.entities, [1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
            assert!(skipped.is_empty(), "{skipped:?}");
            assert_eq!(shapes.len(), 1 + arrow as usize, "{shapes:?}");
            // The line through the vertices, y down on the page.
            let Shape::Polyline { points, closed, filled } = &shapes[0].1 else {
                unreachable!("the leader line is a polyline: {shapes:?}")
            };
            assert!(!*closed && !*filled);
            assert_eq!(points.len(), 3);
            assert!(near(points[0], 0.0, 0.0) && near(points[1], 10.0, 0.0) && near(points[2], 10.0, -10.0));
            if arrow == 1 {
                let Shape::Polyline { points, closed, filled } = &shapes[1].1 else {
                    unreachable!("the arrow head is a polyline: {shapes:?}")
                };
                assert!(*closed && *filled);
                // Tip on the first vertex, base 2.5 along the first segment, 0.83 wide.
                assert!(near(points[0], 0.0, 0.0), "{points:?}");
                assert!(
                    near(points[1], 2.5, -0.415) && near(points[2], 2.5, 0.415),
                    "{points:?}"
                );
            }
            let (_, warnings) = footprint(&dxf(&leader(arrow), ""))?;
            assert!(!warnings.iter().any(|w| w.contains("LEADER")), "{warnings:?}");
        }
        // A vertex that is not numbers is left out, the rest drawn, and the leader says so.
        let (f, warnings) = footprint(&dxf(
            "0\nLEADER\n71\n0\n76\n3\n10\n0\n20\n0\n10\nbad\n20\n5\n10\n10\n20\n10\n",
            "",
        ))?;
        assert_eq!(f.shapes.len(), 1, "{:?}", f.shapes);
        assert!((f.width - 10.0).abs() < 1e-9 && (f.height - 10.0).abs() < 1e-9);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("1 LEADER vertex that is not numbers")),
            "{warnings:?}"
        );
        // One vertex draws nothing and is still said.
        let (_, warnings) = footprint(&dxf(
            "0\nLINE\n10\n0\n20\n0\n11\n5\n21\n5\n0\nLEADER\n71\n1\n76\n1\n10\n0\n20\n0\n",
            "",
        ))?;
        assert!(warnings.iter().any(|w| w.contains("LEADER")), "{warnings:?}");
        Ok(())
    }

    #[test]
    fn a_turned_block_inside_a_mirrored_one_is_placed_by_both() -> Result<()> {
        // INNER: a line and a quarter arc, inserted turned by 90 degrees; the whole drawn
        // mirrored in x (#231).
        let blocks = "0\nBLOCK\n2\nINNER\n0\nLINE\n10\n0\n20\n0\n11\n10\n21\n0\n\
                      0\nARC\n10\n0\n20\n0\n40\n2\n50\n0\n51\n90\n0\nENDBLK\n";
        let d = parse(&dxf("0\nINSERT\n2\nINNER\n10\n0\n20\n0\n50\n90\n", blocks))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let (shapes, _) = draw_mapped(&d, &d.entities, [-1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
        let near = |a: Point, b: Point| a.distance(b) < 1e-9;
        // (10, 0) turns to (0, 10), stays there when mirrored in x, and is (0, -10) on the page.
        assert!(
            shapes
                .iter()
                .any(|(_, s)| matches!(s, Shape::Line { a, b } if near(*a, Point::new(0.0, 0.0)) && near(*b, Point::new(0.0, -10.0)))),
            "{shapes:?}"
        );
        // The arc 0..90 turns to 90..180, mirrored in x to 0..90: -90..0 on the y-down page.
        assert!(
            shapes.iter().any(|(_, s)| matches!(s, Shape::Arc { start, end, .. }
                if (*start + 90.0).abs() < 1e-9 && end.abs() < 1e-9)),
            "{shapes:?}"
        );
        Ok(())
    }

    #[test]
    fn a_circle_scaled_differently_along_x_and_y_is_an_ellipse() -> Result<()> {
        // A radius-10 circle and a quarter arc, inserted at scale (4, 1) and at scale 2 (#307).
        let blocks = "0\nBLOCK\n2\nB\n0\nCIRCLE\n10\n0\n20\n0\n40\n10\n\
                      0\nARC\n10\n0\n20\n0\n40\n10\n50\n0\n51\n90\n0\nENDBLK\n";
        let d = parse(&dxf(
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n4\n42\n1\n0\nINSERT\n2\nB\n10\n100\n20\n0\n41\n2\n42\n2\n",
            blocks,
        ))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let (shapes, _) = draw_mapped(&d, &d.entities, [1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
        let polylines: Vec<(&Vec<Point>, bool)> = shapes
            .iter()
            .filter_map(|(_, s)| match s {
                Shape::Polyline { points, closed, .. } => Some((points, *closed)),
                _ => None,
            })
            .collect();
        assert_eq!(polylines.len(), 2, "{shapes:?}");
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // The circle: 80 x 20 around the insertion point, closed.
        let (circle, closed) = polylines[0];
        assert!(closed);
        let (min_x, max_x) = circle
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (min_y, max_y) = circle
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        assert!(
            near(min_x, -40.0) && near(max_x, 40.0) && near(min_y, -10.0) && near(max_y, 10.0),
            "{circle:?}"
        );
        // The arc runs from (40, 0) to (0, 10), which is (0, -10) on the y-down page.
        let (arc, closed) = polylines[1];
        assert!(!closed);
        let (first, last) = (arc[0], arc[arc.len() - 1]);
        assert!(near(first.x, 40.0) && near(first.y, 0.0), "{first:?}");
        assert!(near(last.x, 0.0) && near(last.y, -10.0), "{last:?}");
        // A uniform scale keeps them a circle and an arc.
        assert!(
            shapes
                .iter()
                .any(|(_, s)| matches!(s, Shape::Circle { radius, .. } if near(*radius, 20.0))),
            "{shapes:?}"
        );
        assert!(
            shapes
                .iter()
                .any(|(_, s)| matches!(s, Shape::Arc { radius, .. } if near(*radius, 20.0))),
            "{shapes:?}"
        );
        Ok(())
    }

    #[test]
    fn a_pin_circle_in_a_stretched_block_is_still_a_pin() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nP\n0\nCIRCLE\n8\nPIN\n10\n0\n20\n5\n40\n1\n\
                      0\nLINE\n8\n0\n10\n0\n20\n0\n11\n0\n21\n5\n0\nENDBLK\n";
        // A closed outline drawn on the pin layer is not a pin.
        let ents = "0\nINSERT\n2\nP\n10\n0\n20\n0\n41\n4\n42\n1\n0\nPOINT\n8\nPIN\n10\n0\n20\n0\n\
                    0\nLWPOLYLINE\n8\nPIN\n70\n1\n10\n10\n20\n10\n10\n12\n20\n10\n10\n12\n20\n12\n";
        let s = symbol(&dxf(ents, blocks), "my.stretched", "Stretched")?;
        assert_eq!(s.pins.len(), 2, "{:?}", s.pins);
        assert_eq!(s.pins[0].at.distance(s.pins[1].at), 5.0, "{:?}", s.pins);
        Ok(())
    }

    #[test]
    fn a_huge_stretched_circle_that_places_in_range_is_drawn() -> Result<()> {
        // Centre and radius 1e308 at scale (0.5, 0.25): adding them in the block overflows, but
        // the placed ellipse is in range.
        let blocks = "0\nBLOCK\n2\nB\n0\nCIRCLE\n10\n1e308\n20\n0\n40\n1e308\n\
                      0\nARC\n10\n1e308\n20\n0\n40\n1e308\n50\n0\n51\n90\n0\nENDBLK\n";
        let d = parse(&dxf("0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n0.5\n42\n0.25\n", blocks))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let (shapes, _) = draw_mapped(&d, &d.entities, [1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
        assert_eq!(shapes.len(), 2, "{shapes:?} {skipped:?}");
        for (_, s) in &shapes {
            assert!(
                matches!(s, Shape::Polyline { points, .. } if points.iter().all(|p| p.x.is_finite() && p.y.is_finite())),
                "{s:?}"
            );
        }
        // One whose placed points are out of range is left out and counted.
        let d = parse(&dxf("0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n4\n42\n1\n", blocks))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let (shapes, _) = draw_mapped(&d, &d.entities, [1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
        assert!(shapes.is_empty(), "{shapes:?}");
        assert_eq!(skipped.get(STRETCHED_NOT_NUMBERS), Some(&2), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn stretched_circles_on_a_page_tiny_scales_and_lost_arcs() -> Result<()> {
        type Drawn = (Vec<(String, Shape)>, BTreeMap<String, usize>);
        let draw = |blocks: &str, insert: &str| -> Result<Drawn> {
            let d = parse(&dxf(insert, blocks))?;
            let mut skipped = BTreeMap::new();
            let mut budget = Budget::new(MAX_DRAWN);
            let (shapes, _) = draw_mapped(&d, &d.entities, [1.0, 0.0, 0.0, 1.0], 0.0, &mut skipped, &mut budget);
            Ok((shapes, skipped))
        };
        // On a page, a circle on a pin layer is drawn like any other: stretched to 80 x 20.
        let (shapes, _) = draw(
            "0\nBLOCK\n2\nB\n0\nCIRCLE\n8\nPIN\n10\n0\n20\n0\n40\n10\n0\nENDBLK\n",
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n4\n42\n1\n",
        )?;
        let width = |s: &Shape| match s {
            Shape::Polyline { points, .. } => {
                let xs = points.iter().map(|p| p.x);
                xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min)
            }
            _ => 0.0,
        };
        assert_eq!(shapes.len(), 1, "{shapes:?}");
        assert!((width(&shapes[0].1) - 80.0).abs() < 1e-9, "{shapes:?}");
        // Scales (1e-200, 2e-200) on a radius of 1e200: an ellipse 2 x 4, not a circle of radius 0.
        let (shapes, _) = draw(
            "0\nBLOCK\n2\nB\n0\nCIRCLE\n10\n0\n20\n0\n40\n1e200\n0\nENDBLK\n",
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n1e-200\n42\n2e-200\n",
        )?;
        assert_eq!(shapes.len(), 1, "{shapes:?}");
        assert!((width(&shapes[0].1) - 2.0).abs() < 1e-9, "{shapes:?}");
        // A uniform scale of 1e200 on a radius of 1e-200: a circle and an arc of radius 1.
        let (shapes, _) = draw(
            "0\nBLOCK\n2\nB\n0\nCIRCLE\n10\n0\n20\n0\n40\n1e-200\n\
             0\nARC\n10\n0\n20\n0\n40\n1e-200\n50\n0\n51\n90\n0\nENDBLK\n",
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n1e200\n42\n1e200\n",
        )?;
        assert_eq!(shapes.len(), 2, "{shapes:?}");
        assert!(
            shapes.iter().all(|(_, s)| matches!(s,
                Shape::Circle { radius, .. } | Shape::Arc { radius, .. } if (*radius - 1.0).abs() < 1e-9)),
            "{shapes:?}"
        );
        // Scales (1e200, 1e-200) keep a text's mean scale of 1, not a height of 0.
        let (shapes, _) = draw(
            "0\nBLOCK\n2\nB\n0\nTEXT\n10\n0\n20\n0\n40\n2.5\n1\nT\n0\nENDBLK\n",
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n1e200\n42\n1e-200\n",
        )?;
        assert!(
            matches!(&shapes[..], [(_, Shape::Text { height, .. })] if (*height - 2.5).abs() < 1e-9),
            "{shapes:?}"
        );
        // Mirrored at scales (-1e-200, 1e-200), a quarter arc of radius 1e200 runs like one of
        // radius 1 mirrored at (-1, 1), not the other way round.
        let arc = |r: &str, sx: &str, sy: &str| {
            draw(
                &format!("0\nBLOCK\n2\nB\n0\nARC\n10\n0\n20\n0\n40\n{r}\n50\n0\n51\n90\n0\nENDBLK\n"),
                &format!("0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n{sx}\n42\n{sy}\n"),
            )
            .map(|(s, _)| s)
        };
        let (tiny, plain) = (arc("1e200", "-1e-200", "1e-200")?, arc("1", "-1", "1")?);
        assert!(
            matches!((&tiny[..], &plain[..]), (
                [(_, Shape::Arc { radius: r1, start: s1, end: e1, .. })],
                [(_, Shape::Arc { radius: r2, start: s2, end: e2, .. })],
            ) if (r1 - r2).abs() < 1e-9 && (s1 - s2).abs() < 1e-9 && (e1 - e2).abs() < 1e-9),
            "{tiny:?} {plain:?}"
        );
        // An arc whose angles give no points is left out and said, next to a line that is drawn.
        let (shapes, skipped) = draw(
            "0\nBLOCK\n2\nB\n0\nARC\n10\n0\n20\n0\n40\n1\n50\n-1e308\n51\n1e308\n\
             0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n",
            "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n4\n42\n1\n",
        )?;
        assert_eq!(shapes.len(), 1, "{shapes:?}");
        assert_eq!(skipped.get(STRETCHED_NOT_NUMBERS), Some(&1), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn text_rotation_is_kept() -> Result<()> {
        let ents = "0\nTEXT\n8\n0\n10\n5\n20\n5\n40\n2\n50\n450\n1\nUP\n\
                    0\nTEXT\n8\n0\n10\n5\n20\n9\n40\n2\n50\n270\n1\nDOWN\n\
                    0\nTEXT\n8\n0\n10\n9\n20\n9\n40\n2\n1\nFLAT\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        let angles: Vec<f64> = p
            .graphics
            .iter()
            .filter_map(|g| {
                if let Shape::Text { angle, .. } = g {
                    Some(*angle)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(angles, [90.0, -90.0, 0.0]);
        assert_eq!(normal_angle(f64::NAN), 0.0);
        Ok(())
    }

    #[test]
    fn mtext_formatting_is_stripped() {
        assert_eq!(mtext_plain(r"{\fArial|b1;Motor}\PM1"), "Motor M1");
    }

    #[test]
    fn mtext_codes_without_an_argument_keep_the_text_after_them() {
        assert_eq!(mtext_plain(r"\LMotor 1\l; Pump"), "Motor 1; Pump");
        assert_eq!(mtext_plain(r"\OTop\o \KOld\k; New"), "Top Old; New");
        assert_eq!(mtext_plain(r"A\~B; C"), "A B; C");
        assert_eq!(mtext_plain(r"Col 1\NCol 2; x"), "Col 1 Col 2; x");
        assert_eq!(mtext_plain(r"12\X3; y"), "123; y");
        // Codes that take an argument still drop it.
        assert_eq!(mtext_plain(r"{\H2.5;\C1;\LBig}"), "Big");
    }

    #[test]
    fn text_codes_become_characters() -> Result<()> {
        assert_eq!(
            special_codes(r"\U+00C5lesund 3%%c 20%%D %%p1 50%%% %%uline%%u"),
            "\u{c5}lesund 3\u{2300} 20\u{b0} \u{b1}1 50% line"
        );
        // Malformed codes stay as written.
        assert_eq!(special_codes(r"\U+00G1 \U+12 100%% %%x"), r"\U+00G1 \U+12 100%% %%x");
        let ents = "0\nTEXT\n8\n0\n10\n5\n20\n5\n40\n2\n1\n\\U+00C5lesund %%c6\n\
                    0\nMTEXT\n8\n0\n10\n5\n20\n9\n40\n2\n1\n{\\fArial;\\U+00D8st}\\P20%%d\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        let texts: Vec<&str> = p
            .graphics
            .iter()
            .filter_map(|g| match g {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["\u{c5}lesund \u{2300}6", "\u{d8}st 20\u{b0}"]);
        // The form WiringCraft's own DXF export writes reads back as drawn.
        assert_eq!(special_codes(r"\U+00C5lesund"), "\u{c5}lesund");
        // In MTEXT an escaped backslash before U+ stays literal; a lone one is a code.
        assert_eq!(mtext_plain(r"\\U+00C5"), r"\U+00C5");
        assert_eq!(mtext_plain(r"\U+00C5"), "\u{c5}");
        assert_eq!(mtext_plain(r"\U+00G1 \U+"), r"\U+00G1 \U+");
        assert_eq!(mtext_plain(r"\U1234"), r"\U1234");
        assert_eq!(mtext_plain(r"\U1234;tail"), r"\U1234;tail");
        // A `%` written as `\U+0025` never starts a `%%` code.
        assert_eq!(special_codes(r"\U+0025%%c"), "%\u{2300}");
        assert_eq!(mtext_plain(r"\U+0025%%c"), "%\u{2300}");
        assert_eq!(mtext_plain(r"{\fArial;50%%%}%%D %%x"), "50%\u{b0} %%x");
        // A known symbol's TAG attribute is decoded before it is read as a device tag.
        let blocks = "0\nBLOCK\n2\nWC.COIL\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n50\n20\n100\n66\n1\n0\nATTRIB\n2\nTAG\n1\n-K\\U+00C51\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        assert_eq!(
            p.symbols
                .first()
                .and_then(|s| s.tag.as_ref())
                .map(|t| t.to_string())
                .as_deref(),
            Some("-K\u{c5}1")
        );
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        Ok(())
    }

    #[test]
    fn a_long_mtext_keeps_its_first_chunks() -> Result<()> {
        // Over 250 characters: code 3 chunks first, the last part as code 1; a `\U+00C5`
        // split across two chunks.
        let ents = "0\nMTEXT\n8\n0\n10\n5\n20\n9\n40\n2\n3\nMotor M1 feeds the pump\\U+0\n\
                    3\n0C5 in hall\\P\n1\nB2\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        let texts: Vec<&str> = p
            .graphics
            .iter()
            .filter_map(|g| match g {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Motor M1 feeds the pump\u{c5} in hall B2"]);
        Ok(())
    }

    #[test]
    fn a_page_exported_to_dxf_reads_back_its_accents() -> Result<()> {
        let mut project = wc_core::Project::new("Round trip");
        let mut drawn = wc_core::Page::new("p1", "1", "Page");
        drawn.graphics.push(Shape::Text {
            at: Point::new(120.0, 80.0),
            text: "\u{c5}lesund".into(),
            height: 3.0,
            align: Align::Left,
            angle: 0.0,
        });
        project.pages = vec![drawn];
        let (pages, _) = wc_pdf::page_lines(&project, &BTreeMap::new(), &wc_pdf::Options::default());
        let Some(exported) = pages.first().map(wc_pdf::dxf) else {
            unreachable!("one page is exported");
        };
        assert!(exported.contains("\\U+00C5lesund"), "the export writes the code");
        let p = page(&exported, 1.0, &BTreeSet::new())?;
        assert!(
            p.graphics
                .iter()
                .any(|g| matches!(g, Shape::Text { text, .. } if text == "\u{c5}lesund")),
            "the import reads the character back"
        );
        Ok(())
    }

    #[test]
    fn a_page_exported_to_dxf_reads_back_its_wide_wires() -> Result<()> {
        let mut project = wc_core::Project::new("Round trip");
        let mut drawn = wc_core::Page::new("p1", "1", "Page");
        let at = |x: f64, y: f64| wc_core::Endpoint::Point { at: Point::new(x, y) };
        drawn.wires.push(wc_core::Wire {
            id: "w1".into(),
            from: at(100.0, 50.0),
            to: at(160.0, 50.0),
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        });
        project.pages = vec![drawn];
        let (pages, _) = wc_pdf::page_lines(&project, &BTreeMap::new(), &wc_pdf::Options::default());
        let Some(exported) = pages.first().map(wc_pdf::dxf) else {
            unreachable!("one page is exported");
        };
        assert!(exported.contains("40\n0.35\n41\n0.35\n"), "the wire keeps its width");
        let p = page(&exported, 1.0, &BTreeSet::new())?;
        // The import moves the drawing to the page corner, so look for the wire by its shape:
        // an open two-point polyline, level and 60 mm long.
        let wire = p.graphics.iter().any(|g| match g {
            Shape::Polyline {
                points, closed: false, ..
            } => match points.as_slice() {
                [a, b] => (a.y - b.y).abs() < 1e-6 && ((a.x - b.x).abs() - 60.0).abs() < 1e-6,
                _ => false,
            },
            _ => false,
        });
        assert!(wire, "the wide wire reads back as a line: {:?}", p.graphics);
        Ok(())
    }

    #[test]
    fn a_tag_that_is_not_a_device_tag_is_said() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nWC.COIL\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nWC.COIL\n10\n50\n20\n100\n66\n1\n0\nATTRIB\n2\nTAG\n1\nK\\U+00C51\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        assert_eq!(p.symbols.len(), 1);
        assert!(p.symbols[0].tag.is_none());
        assert_eq!(p.warnings.len(), 1, "{:?}", p.warnings);
        let w = &p.warnings[0];
        assert!(
            w.contains("wc.coil") && w.contains("\"K\u{c5}1\"") && w.contains("must start with"),
            "{w}"
        );
        Ok(())
    }

    /// Every graphic of a drawing in DXF coordinates turned to page ones (y down, scale 1).
    fn drawn(entities: &str, blocks: &str) -> Result<(Vec<Shape>, BTreeMap<String, usize>)> {
        let d = parse(&dxf(entities, blocks))?;
        let (mut raw, mut points, mut skipped) = (Vec::new(), Vec::new(), BTreeMap::new());
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1.0,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut points,
            &mut skipped,
            &mut Budget::new(MAX_DRAWN),
        );
        Ok((raw.into_iter().map(|(_, s)| s).collect(), skipped))
    }

    fn poly(s: &Shape) -> (&[Point], bool, bool) {
        match s {
            Shape::Polyline { points, closed, filled } => (points, *closed, *filled),
            _ => (&[], false, false),
        }
    }

    fn near(a: Point, b: Point) -> bool {
        a.distance(b) < 1e-6
    }

    #[test]
    fn a_spline_fitted_polyline_leaves_out_its_frame_control_points() -> Result<()> {
        // PEDIT > Spline: the frame control point (flag 16) at (5, 50) is off the curve; the
        // curve-fit vertices (flag 8) are the line that is drawn.
        // The header carries the usual dummy point at the origin, which is not a vertex.
        let ents = "0\nPOLYLINE\n8\n0\n66\n1\n10\n0\n20\n0\n30\n0\n70\n4\n\
                    0\nVERTEX\n8\n0\n10\n0\n20\n0\n70\n16\n\
                    0\nVERTEX\n8\n0\n10\n5\n20\n50\n70\n16\n\
                    0\nVERTEX\n8\n0\n10\n10\n20\n0\n70\n16\n\
                    0\nVERTEX\n8\n0\n10\n0\n20\n0\n70\n8\n\
                    0\nVERTEX\n8\n0\n10\n5\n20\n10\n70\n8\n\
                    0\nVERTEX\n8\n0\n10\n10\n20\n0\n70\n8\n\
                    0\nSEQEND\n";
        let (shapes, _) = drawn(ents, "")?;
        let [s] = shapes.as_slice() else {
            unreachable!("one polyline: {shapes:?}")
        };
        let (points, closed, _) = poly(s);
        assert!(!closed);
        let want = [Point::new(0.0, 0.0), Point::new(5.0, -10.0), Point::new(10.0, 0.0)];
        assert_eq!(points.len(), want.len(), "{points:?}");
        assert!(points.iter().zip(want).all(|(a, b)| near(*a, b)), "{points:?}");
        Ok(())
    }

    #[test]
    fn mtext_and_justified_text_are_placed_by_their_alignment() -> Result<()> {
        // MTEXT: 71 is the attachment point, 72 = 1 is the drawing direction (left to right).
        let ents = "0\nMTEXT\n8\n0\n10\n5\n20\n5\n40\n2\n71\n1\n72\n1\n1\nLeft\n\
                    0\nMTEXT\n8\n0\n10\n5\n20\n5\n40\n2\n71\n5\n72\n1\n1\nMiddle\n\
                    0\nMTEXT\n8\n0\n10\n5\n20\n5\n40\n2\n71\n9\n11\n0\n21\n1\n1\nTurned\n\
                    0\nTEXT\n8\n0\n10\n0\n20\n0\n11\n50\n21\n20\n40\n2\n72\n2\n1\nRight\n\
                    0\nTEXT\n8\n0\n10\n3\n20\n4\n11\n50\n21\n20\n40\n2\n1\nPlain\n\
                    0\nATTRIB\n8\n0\n10\n0\n20\n0\n11\n50\n21\n20\n40\n2\n72\n0\n74\n2\n1\nMiddle tag\n\
                    0\nATTRIB\n8\n0\n10\n3\n20\n4\n11\n50\n21\n20\n40\n2\n73\n8\n1\nField\n";
        let (g, _) = drawn(ents, "")?;
        let placed: Vec<(&str, Point, Align, f64)> = g
            .iter()
            .filter_map(|s| match s {
                Shape::Text {
                    text, at, align, angle, ..
                } => Some((text.as_str(), *at, *align, *angle)),
                _ => None,
            })
            .collect();
        let want = [
            ("Left", Point::new(5.0, -5.0), Align::Left, 0.0),
            ("Middle", Point::new(5.0, -5.0), Align::Center, 0.0),
            // No code 50: the direction 11/21 turns it a quarter.
            ("Turned", Point::new(5.0, -5.0), Align::Right, 90.0),
            // Justified: on its second point, not the 0,0 start.
            ("Right", Point::new(50.0, -20.0), Align::Right, 0.0),
            // Left aligned: on 10/20 even with an 11/21.
            ("Plain", Point::new(3.0, -4.0), Align::Left, 0.0),
            // ATTRIB: 74 is the vertical alignment, so this one sits on 11/21.
            ("Middle tag", Point::new(50.0, -20.0), Align::Left, 0.0),
            // ATTRIB: 73 is the field length, not an alignment; it stays on 10/20.
            ("Field", Point::new(3.0, -4.0), Align::Left, 0.0),
        ];
        assert_eq!(placed.len(), want.len(), "{placed:?}");
        for (got, want) in placed.iter().zip(&want) {
            assert!(
                got.0 == want.0 && near(got.1, want.1) && got.2 == want.2 && (got.3 - want.3).abs() < 1e-9,
                "{got:?} != {want:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn full_and_half_ellipses_are_sampled_on_the_curve() -> Result<()> {
        // Centre (10, 10), major axis 5 along x, ratio 0.5: the minor half axis is 2.5.
        let ents = "0\nELLIPSE\n8\n0\n10\n10\n20\n10\n11\n5\n21\n0\n40\n0.5\n41\n0\n42\n6.283185307179586\n\
                    0\nELLIPSE\n8\n0\n10\n10\n20\n10\n11\n5\n21\n0\n40\n0.5\n41\n0\n42\n3.141592653589793\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(skipped.is_empty());
        assert_eq!(g.len(), 2);
        let on = |q: &Point| (((q.x - 10.0) / 5.0).powi(2) + ((-q.y - 10.0) / 2.5).powi(2) - 1.0).abs() < 1e-9;
        let (full, closed, _) = poly(&g[0]);
        assert!(closed && full.len() > 30 && full.iter().all(on));
        assert!(full.iter().any(|q| near(*q, Point::new(15.0, -10.0))));
        assert!(
            full.iter().any(|q| near(*q, Point::new(10.0, -12.5))),
            "top of the ellipse, y flipped"
        );
        let (half, closed, _) = poly(&g[1]);
        assert!(!closed && half.iter().all(on));
        assert!(near(half[0], Point::new(15.0, -10.0)));
        assert!(near(
            *half.last().unwrap_or(&Point::new(0.0, 0.0)),
            Point::new(5.0, -10.0)
        ));
        assert!(half.iter().all(|q| q.y <= -10.0 + 1e-9), "the upper half only");
        Ok(())
    }

    #[test]
    fn a_rotated_ellipse_and_a_spline_inside_a_block_follow_the_insert() -> Result<()> {
        // Block: ellipse at the origin, major 5 along x, ratio 0.5; a quadratic spline from
        // (0,0) over (10,0) to (10,10). Inserted at (100, 0), turned 90 degrees.
        let blocks = "0\nBLOCK\n2\nB\n\
            0\nELLIPSE\n10\n0\n20\n0\n11\n5\n21\n0\n40\n0.5\n\
            0\nSPLINE\n71\n2\n72\n6\n73\n3\n40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n40\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n\
            0\nENDBLK\n";
        let (g, _) = drawn("0\nINSERT\n2\nB\n10\n100\n20\n0\n50\n90\n", blocks)?;
        assert_eq!(g.len(), 2);
        // Turned 90 degrees the major axis runs along y: x within 2.5 of 100, y within 5.
        let (e, closed, _) = poly(&g[0]);
        assert!(closed);
        assert!(
            e.iter()
                .all(|q| (((q.x - 100.0) / 2.5).powi(2) + (q.y / 5.0).powi(2) - 1.0).abs() < 1e-9)
        );
        assert!(e.iter().any(|q| near(*q, Point::new(100.0, -5.0))));
        // The spline: block (x, y) lands on page (100 - y, -x).
        let (s, closed, _) = poly(&g[1]);
        assert!(!closed);
        assert!(near(s[0], Point::new(100.0, 0.0)));
        assert!(near(
            *s.last().unwrap_or(&Point::new(0.0, 0.0)),
            Point::new(90.0, -10.0)
        ));
        // u = 0.5 of the quadratic: (7.5, 2.5) in the block.
        assert!(s.iter().any(|q| near(*q, Point::new(97.5, -7.5))), "{s:?}");
        Ok(())
    }

    #[test]
    fn a_spline_without_knots_goes_through_its_fit_points() -> Result<()> {
        let ents = "0\nSPLINE\n71\n3\n74\n3\n11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n";
        let (g, _) = drawn(ents, "")?;
        let (s, _, _) = poly(&g[0]);
        // A smooth curve through the three points, not two straight segments.
        let near = |a: &Point, b: Point| a.distance(b) < 1e-6;
        assert!(s.len() > 10, "{s:?}");
        assert!(near(&s[0], Point::new(0.0, 0.0)) && s.last().is_some_and(|q| near(q, Point::new(10.0, 0.0))));
        assert!(
            s.iter().any(|q| near(q, Point::new(5.0, -5.0))),
            "through the middle: {s:?}"
        );
        // Above the straight segment (0, 0)-(5, 5) at x = 2.5 (page y is down).
        let quarter = s.iter().min_by(|a, b| (a.x - 2.5).abs().total_cmp(&(b.x - 2.5).abs()));
        assert!(quarter.is_some_and(|q| -q.y > 2.5 + 0.3), "{quarter:?}");
        Ok(())
    }

    #[test]
    fn interpolation_through_fit_points_holds_them_all() {
        // A wave of 50 points: the curve passes through each one.
        let fit: Vec<(f64, f64)> = (0..50).map(|i| (i as f64, (i as f64 * 0.4).sin() * 3.0)).collect();
        let pts = through_fit_points(&fit, 3, (None, None)).unwrap_or_default();
        assert!(!pts.is_empty(), "a wave can be interpolated");
        for f in &fit {
            let d = pts
                .iter()
                .map(|q| (q.0 - f.0).hypot(q.1 - f.1))
                .fold(f64::MAX, f64::min);
            assert!(d < 0.05, "{f:?} is {d} away");
        }
        // Two distinct points, a repeated point and points that are not numbers give none.
        assert!(through_fit_points(&[(0.0, 0.0), (1.0, 1.0)], 3, (None, None)).is_none());
        assert!(through_fit_points(&[(0.0, 0.0), (0.0, 0.0), (0.0, 0.0)], 3, (None, None)).is_none());
        assert!(through_fit_points(&[(0.0, 0.0), (f64::NAN, 1.0), (2.0, 0.0)], 3, (None, None)).is_none());
        // Straight points stay on their line.
        let line = through_fit_points(&[(0.0, 0.0), (1.0, 1.0), (3.0, 3.0), (4.0, 4.0)], 3, (None, None));
        assert!(line.is_some_and(|l| l.iter().all(|q| (q.0 - q.1).abs() < 1e-9)));
    }

    #[test]
    fn a_closed_spline_by_fit_points_closes_without_a_corner() -> Result<()> {
        // Four points on a circle of radius 10, closed (70 bit 1): a round loop.
        let ents = "0\nSPLINE\n70\n1\n71\n3\n74\n4\n11\n10\n21\n0\n11\n0\n21\n10\n11\n-10\n21\n0\n11\n0\n21\n-10\n";
        let (g, _) = drawn(ents, "")?;
        let (s, closed, _) = poly(&g[0]);
        assert!(closed);
        assert!(s.len() > 20, "{s:?}");
        let near = |a: &Point, b: Point| a.distance(b) < 1e-6;
        // It passes through all four points and ends where it starts.
        for (x, y) in [(10.0, 0.0), (0.0, -10.0), (-10.0, 0.0), (0.0, 10.0)] {
            assert!(s.iter().any(|q| near(q, Point::new(x, y))), "through ({x}, {y})");
        }
        let (first, last) = (s[0], s[s.len() - 1]);
        assert!(near(&first, last), "{first:?} {last:?}");
        // The direction turns at the start no more than between any two samples elsewhere:
        // a smooth loop, not a corner (sampling alone turns a few degrees per step).
        let dir = |a: Point, b: Point| (b.y - a.y).atan2(b.x - a.x);
        let turn = |a: f64, b: f64| {
            ((b - a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI)
                .abs()
                .to_degrees()
        };
        let seam = turn(dir(s[s.len() - 2], last), dir(first, s[1]));
        let most = s
            .windows(3)
            .map(|w| turn(dir(w[0], w[1]), dir(w[1], w[2])))
            .fold(0.0, f64::max);
        assert!(
            seam < most * 1.1 + 0.1 && seam < 6.0,
            "{seam} degrees at the start, {most} elsewhere"
        );
        // Symmetric points give a round curve: never far from the circle.
        assert!(s.iter().all(|q| (q.x.hypot(q.y) - 10.0).abs() < 0.6), "{s:?}");
        Ok(())
    }

    #[test]
    fn closed_interpolation_in_any_degree() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        for degree in [0, 2, 3, 4, 5] {
            // The first point repeated at the end is the same loop.
            let mut repeated = square.to_vec();
            repeated.push(square[0]);
            let a = through_fit_points_closed(&square, degree).unwrap_or_default();
            let b = through_fit_points_closed(&repeated, degree).unwrap_or_default();
            assert!(a.len() > 10, "degree {degree}");
            assert_eq!(a, b, "degree {degree}");
            assert_eq!(a.first(), a.last(), "degree {degree}");
            for f in square {
                let d = a.iter().map(|q| (q.0 - f.0).hypot(q.1 - f.1)).fold(f64::MAX, f64::min);
                assert!(d < 0.05, "degree {degree}: {f:?} is {d} away");
            }
        }
        // Degree 1 is the closed polygon, every vertex kept, even ones closer than the
        // repeat tolerance.
        assert_eq!(
            through_fit_points_closed(&square, 1),
            Some(vec![square[0], square[1], square[2], square[3], square[0]])
        );
        let tiny = [(0.0, 0.0), (0.0, 5e-13), (2e-12, 0.0), (4e-12, 0.0)];
        assert_eq!(
            through_fit_points_closed(&tiny, 1),
            Some(vec![tiny[0], tiny[1], tiny[2], tiny[3], tiny[0]])
        );
        // Degrees 4 and 5 need more than four points to be used as asked: eight on a circle.
        let ring: Vec<(f64, f64)> = (0..8)
            .map(|k| {
                let t = k as f64 * std::f64::consts::TAU / 8.0;
                (10.0 * t.cos(), 10.0 * t.sin())
            })
            .collect();
        for degree in [4, 5] {
            let a = through_fit_points_closed(&ring, degree).unwrap_or_default();
            assert!(a.len() > 10, "degree {degree}");
            assert_eq!(a.first(), a.last(), "degree {degree}");
            for f in &ring {
                let d = a.iter().map(|q| (q.0 - f.0).hypot(q.1 - f.1)).fold(f64::MAX, f64::min);
                assert!(d < 0.05, "degree {degree}: {f:?} is {d} away");
            }
            // A round curve: close to the circle everywhere.
            assert!(a.iter().all(|q| (q.0.hypot(q.1) - 10.0).abs() < 0.2), "degree {degree}");
        }
        // Too few distinct points, or points that are not numbers, give none.
        assert!(through_fit_points_closed(&[(0.0, 0.0), (1.0, 1.0), (0.0, 0.0)], 3).is_none());
        assert!(through_fit_points_closed(&[(0.0, 0.0), (f64::NAN, 1.0), (2.0, 0.0)], 3).is_none());
    }

    #[test]
    fn solid_hatches_become_filled_outlines() -> Result<()> {
        // A polyline loop (square) and an edge loop (triangle of lines with one arc edge).
        let ents = "0\nHATCH\n8\n0\n10\n0\n20\n0\n30\n0\n2\nSOLID\n70\n1\n71\n0\n91\n2\n\
            92\n2\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n10\n0\n20\n10\n97\n0\n\
            92\n1\n93\n3\n72\n1\n10\n20\n20\n0\n11\n30\n21\n0\n72\n2\n10\n25\n20\n0\n40\n5\n50\n0\n51\n180\n73\n1\n72\n1\n10\n20\n20\n0\n11\n20\n21\n0\n97\n0\n\
            75\n0\n76\n1\n98\n0\n\
            0\nHATCH\n8\n0\n2\nANSI31\n70\n0\n91\n1\n92\n2\n72\n0\n73\n1\n93\n3\n10\n0\n20\n0\n10\n5\n20\n0\n10\n0\n20\n5\n97\n0\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(g.len(), 3);
        let (sq, closed, filled) = poly(&g[0]);
        assert!(closed && filled);
        assert_eq!(
            sq,
            [
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, -10.0),
                Point::new(0.0, -10.0)
            ]
        );
        let (half_disc, _, filled) = poly(&g[1]);
        assert!(filled);
        assert!(
            half_disc.iter().any(|q| near(*q, Point::new(25.0, -5.0))),
            "top of the arc edge"
        );
        assert!(half_disc.iter().all(|q| q.x >= 20.0 - 1e-9 && q.x <= 30.0 + 1e-9));
        let (_, closed, filled) = poly(&g[2]);
        assert!(closed && !filled, "a patterned hatch keeps its outline");
        Ok(())
    }

    #[test]
    fn a_bulge_in_a_hatch_loop_is_an_arc() {
        // From (0,0) to (10,0) with bulge 1: a half circle turning counter-clockwise around
        // (5,0), so it passes (5,-5).
        let pts = bulged(&[((0.0, 0.0), 1.0), ((10.0, 0.0), 0.0)], false).unwrap_or_default();
        assert!(
            pts.iter().any(|p| (p.0 - 5.0).abs() < 1e-9 && (p.1 + 5.0).abs() < 1e-9),
            "{pts:?}"
        );
        assert!(pts.iter().all(|p| ((p.0 - 5.0).hypot(p.1) - 5.0).abs() < 1e-9));
    }

    #[test]
    fn bulges_that_would_give_too_many_points_are_left_out() -> Result<()> {
        // 6000 vertices each bulged 1 (a half circle, 36 steps) would give about 222 000 points.
        let n = 6000;
        let vertices: String = (0..n).map(|i| format!("10\n{i}\n20\n0\n42\n1\n")).collect();
        let many = format!("0\nLWPOLYLINE\n8\n0\n90\n{n}\n70\n0\n{vertices}");
        let loop_vertices: String = (0..n).map(|i| format!("10\n{i}\n20\n0\n42\n1\n")).collect();
        let hatch = format!(
            "0\nHATCH\n8\n0\n2\nSOLID\n70\n1\n91\n2\n\
             92\n2\n72\n1\n73\n1\n93\n{n}\n{loop_vertices}97\n0\n\
             92\n2\n72\n0\n73\n1\n93\n3\n10\n0\n20\n0\n10\n5\n20\n0\n10\n0\n20\n5\n97\n0\n"
        );
        // An ordinary bulged polyline still draws its arc.
        let half = "0\nLWPOLYLINE\n8\n0\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1\n10\n10\n20\n0\n";
        let (g, skipped) = drawn(&format!("{many}{hatch}{half}"), "")?;
        assert_eq!(skipped.get(POLYLINE_TOO_MANY_POINTS), Some(&1), "{skipped:?}");
        assert_eq!(skipped.get(HATCH_TOO_MANY_POINTS), Some(&1), "{skipped:?}");
        assert!(!skipped.contains_key(POLYLINE_NOT_NUMBERS), "{skipped:?}");
        assert!(!skipped.contains_key(HATCH_NOT_NUMBERS), "{skipped:?}");
        // The hatch keeps its other loop, as an outline (the lost one may have been a hole);
        // the half circle is drawn.
        assert_eq!(g.len(), 2, "{g:?}");
        let (triangle, closed, filled) = poly(&g[0]);
        assert!(closed && !filled);
        assert_eq!(triangle.len(), 3);
        let (arc, _, _) = poly(&g[1]);
        assert!(arc.iter().any(|q| near(*q, Point::new(5.0, 5.0))), "{arc:?}");
        // The warnings name the limit.
        let warnings = skipped_warnings(skipped);
        assert!(
            warnings
                .iter()
                .any(|w| w == "1 polyline whose arcs would need more than 200000 points, left out"),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.starts_with("1 HATCH with a boundary whose arcs")),
            "{warnings:?}"
        );
        // Just under the limit, a polyline is still sampled: 5500 closed half circles make
        // 5500 * 36 = 198 000 points.
        let ok: Vec<((f64, f64), f64)> = (0..5500).map(|i| ((f64::from(i), 0.0), 1.0)).collect();
        assert!(bulged(&ok, true).is_ok_and(|pts| pts.len() == 198_000));
        // Far from the origin rounding can put an arc's centre on its end, so each side comes
        // out a full turn: the limit holds for the points actually made, not the bulges' count.
        let far: Vec<((f64, f64), f64)> = (0..8000)
            .map(|i| ((1e16 + if i % 2 == 0 { 0.0 } else { 2.0 }, 1e16), 0.5))
            .collect();
        assert_eq!(bulged(&far, true), Err(BulgeError::TooManyPoints));
        // A hatch loop of 6000 half-circle arc edges (37 points each) is left out the same way.
        let arcs: String = (0..n)
            .map(|i| {
                let c = 2 * i + 1;
                format!("72\n2\n10\n{c}\n20\n0\n40\n1\n50\n180\n51\n0\n73\n0\n")
            })
            .collect();
        let edge_hatch = format!("0\nHATCH\n8\n0\n2\nSOLID\n70\n1\n91\n1\n92\n1\n93\n{n}\n{arcs}97\n0\n");
        let (g, skipped) = drawn(&format!("{edge_hatch}{half}"), "")?;
        assert_eq!(skipped.get(HATCH_TOO_MANY_POINTS), Some(&1), "{skipped:?}");
        assert_eq!(g.len(), 1, "only the half circle is drawn");
        // A page with nothing else to draw says why in its error.
        let Err(e) = page(&dxf(&many, ""), 1.0, &BTreeSet::new()) else {
            unreachable!("a page with nothing drawn is refused")
        };
        assert!(e.to_string().contains("more than 200000 points"), "{e}");
        let Err(e) = page(&dxf("", ""), 1.0, &BTreeSet::new()) else {
            unreachable!("an empty page is refused")
        };
        assert!(e.to_string().ends_with("WiringCraft can read"), "{e}");
        Ok(())
    }

    #[test]
    fn entities_not_read_are_counted_per_kind() -> Result<()> {
        let ents = "0\n3DFACE\n8\n0\n0\n3DFACE\n8\n0\n0\nMLINE\n8\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n";
        let p = page(&dxf(ents, ""), 1.0, &BTreeSet::new())?;
        assert_eq!(p.warnings, ["2 3DFACE entities not read", "1 MLINE entity not read"]);
        Ok(())
    }

    #[test]
    fn a_text_in_a_turned_block_turns_with_it() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nB\n0\nTEXT\n10\n0\n20\n0\n40\n2\n1\nK1\n0\nENDBLK\n";
        let turned = "0\nINSERT\n2\nB\n10\n0\n20\n0\n50\n90\n";
        let (g, _) = drawn(turned, blocks)?;
        assert!(
            matches!(&g[..], [Shape::Text { angle, .. }] if (*angle - 90.0).abs() < 1e-9),
            "{g:?}"
        );
        let (g, _) = drawn("0\nINSERT\n2\nB\n10\n0\n20\n0\n", blocks)?;
        assert!(matches!(&g[..], [Shape::Text { angle, .. }] if *angle == 0.0), "{g:?}");
        Ok(())
    }

    #[test]
    fn an_arrayed_insert_draws_every_copy() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let starts = |g: &[Shape]| -> Vec<(f64, f64)> {
            g.iter()
                .filter_map(|s| match s {
                    Shape::Line { a, .. } => Some((a.x, a.y)),
                    _ => None,
                })
                .collect()
        };
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        // 3 columns 10 apart, 2 rows 5 apart (y flipped on the page).
        let (g, _) = drawn("0\nINSERT\n2\nB\n10\n1\n20\n2\n70\n3\n71\n2\n44\n10\n45\n5\n", blocks)?;
        let want = [
            (1.0, -2.0),
            (11.0, -2.0),
            (21.0, -2.0),
            (1.0, -7.0),
            (11.0, -7.0),
            (21.0, -7.0),
        ];
        let got = starts(&g);
        assert_eq!(got.len(), 6, "{g:?}");
        for w in want {
            assert!(got.iter().any(|p| near(*p, w)), "{w:?} not in {got:?}");
        }
        // Turned by 90 degrees: the columns run up, the rows run left; the spacing is not scaled.
        let turned = "0\nINSERT\n2\nB\n10\n0\n20\n0\n41\n2\n42\n2\n50\n90\n70\n2\n71\n2\n44\n10\n45\n5\n";
        let (g, _) = drawn(turned, blocks)?;
        let got = starts(&g);
        assert_eq!(got.len(), 4, "{g:?}");
        for w in [(0.0, 0.0), (0.0, -10.0), (-5.0, 0.0), (-5.0, -10.0)] {
            assert!(got.iter().any(|p| near(*p, w)), "{w:?} not in {got:?}");
        }
        // A huge array stops at the budget and counts the copies left out.
        let d = parse(&dxf("0\nINSERT\n2\nB\n70\n30000\n71\n30000\n44\n1\n", blocks))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(10);
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut budget);
        assert_eq!(shapes.len(), 9);
        assert_eq!(skipped.get(OVER_LIMIT), Some(&(30_000 * 30_000 - 9)), "{skipped:?}");
        // A small block of one long polyline in a large array stays far under the entity
        // budget, but stops at the points budget: the copies after it are counted (#2150).
        let mut long = String::from("0\nBLOCK\n2\nP\n10\n0\n20\n0\n0\nLWPOLYLINE\n90\n10000\n");
        for i in 0..10_000 {
            long.push_str(&format!("10\n{i}\n20\n{}\n", i % 2));
        }
        long.push_str("0\nENDBLK\n");
        let d = parse(&dxf("0\nINSERT\n2\nP\n70\n1000\n71\n1000\n44\n1\n45\n1\n", &long))?;
        let started = std::time::Instant::now();
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut budget);
        let made: usize = shapes.iter().map(|(_, s)| shape_points(s)).sum();
        assert!(made <= MAX_POINTS, "{made}");
        assert_eq!(shapes.len(), MAX_POINTS / 10_000);
        assert_eq!(budget.points, 0);
        assert!(
            budget.entities > MAX_DRAWN - 2 * MAX_POINTS / 10_000,
            "the entity budget is barely used"
        );
        // The copy that did not fit, and every copy after it.
        assert_eq!(
            skipped.get(OVER_LIMIT),
            Some(&(1 + 1_000_000 - MAX_POINTS / 10_000 - 1)),
            "{skipped:?}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "{:?}",
            started.elapsed()
        );
        // A count already there and a bulk count past usize::MAX stop at usize::MAX.
        let two = "0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nLINE\n10\n0\n20\n0\n11\n0\n21\n1\n0\nENDBLK\n";
        let d = parse(&dxf("0\nINSERT\n2\nB\n70\n1e12\n71\n1e12\n", two))?;
        let mut skipped = BTreeMap::from([(OVER_LIMIT.to_owned(), 5)]);
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut Budget::new(1));
        assert!(shapes.is_empty());
        assert_eq!(skipped.get(OVER_LIMIT), Some(&usize::MAX), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn array_copies_too_deep_or_past_the_numbers_are_counted() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let big = "0\nINSERT\n2\nB\n70\n30000\n71\n30000\n44\n1\n45\n1\n";
        // At the nesting limit every copy would be turned away: counted without visiting them.
        let d = parse(&dxf(big, blocks))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(MAX_DRAWN);
        let mut out = Vec::new();
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1.0,
            MAX_NESTING,
            &|_| false,
            &|_| false,
            &mut out,
            &mut Vec::new(),
            &mut skipped,
            &mut budget,
        );
        assert!(out.is_empty());
        assert_eq!(skipped.get(TOO_DEEP), Some(&(30_000 * 30_000)), "{skipped:?}");
        assert_eq!(budget.entities, MAX_DRAWN - 1);
        // Spacing so large the third copy lands past the numbers: its line is left out with a
        // warning, the first two are drawn.
        let (g, skipped) = drawn("0\nINSERT\n2\nB\n70\n3\n71\n1\n44\n1e308\n", blocks)?;
        assert_eq!(g.len(), 2, "{g:?}");
        assert_eq!(skipped.get(LINE_NOT_NUMBERS), Some(&1), "{skipped:?}");
        assert!(skipped_warnings(skipped)[0].starts_with("1 line whose ends are not numbers"));
        // In range on its own, but past the numbers once inside a block scaled by 2.
        let nested =
            format!("{blocks}0\nBLOCK\n2\nOUTER\n10\n0\n20\n0\n0\nINSERT\n2\nB\n70\n2\n44\n1e308\n0\nENDBLK\n");
        let (g, skipped) = drawn("0\nINSERT\n2\nOUTER\n41\n2\n42\n2\n", &nested)?;
        assert_eq!(g.len(), 1, "{g:?}");
        assert!(g.iter().all(finite_shape), "{g:?}");
        assert_eq!(skipped.get(LINE_NOT_NUMBERS), Some(&1), "{skipped:?}");
        // A block whose base point is far out: the line drawn from it is in range and kept.
        let based = "0\nBLOCK\n2\nFAR\n10\n1e308\n20\n0\n0\nLINE\n10\n1e308\n20\n0\n11\n1e308\n21\n1\n0\nENDBLK\n";
        for ents in [
            "0\nINSERT\n2\nFAR\n10\n0\n20\n0\n",
            "0\nINSERT\n2\nFAR\n10\n0\n20\n0\n70\n2\n44\n5\n",
        ] {
            let d = parse(&dxf(ents, based))?;
            let (mut raw, mut skipped) = (Vec::new(), BTreeMap::new());
            shapes(
                &d,
                &d.entities,
                Xf::ID,
                2.0,
                0,
                &|_| false,
                &|_| false,
                &mut raw,
                &mut Vec::new(),
                &mut skipped,
                &mut Budget::new(MAX_DRAWN),
            );
            assert!(skipped.is_empty(), "{skipped:?}");
            assert!(!raw.is_empty(), "{raw:?}");
            assert!(
                raw.iter()
                    .all(|(_, s)| finite_shape(s) && s.bounds().0.x.abs() <= 10.0 + 1e-9),
                "{raw:?}"
            );
        }
        // A copy at 1e308 is a number, but a line end at 1e308 in it is not once placed: that
        // line is left out and counted, the one that stays in range is drawn. A single INSERT
        // alike.
        let far = "0\nBLOCK\n2\nF\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1e308\n21\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nPOINT\n10\n1e308\n20\n0\n0\nENDBLK\n";
        for (ents, kept) in [
            ("0\nINSERT\n2\nF\n10\n0\n20\n0\n70\n2\n44\n1e308\n", 3),
            ("0\nINSERT\n2\nF\n10\n1e308\n20\n0\n", 1),
        ] {
            let (g, skipped) = drawn(ents, far)?;
            assert_eq!(g.len(), kept, "{g:?}");
            assert!(g.iter().all(finite_shape), "{g:?}");
            // The far line, and the far POINT.
            assert_eq!(skipped.get(LINE_NOT_NUMBERS), Some(&1), "{skipped:?}");
            assert_eq!(skipped.get(PLACED_NOT_NUMBERS), Some(&1), "{skipped:?}");
        }
        Ok(())
    }

    #[test]
    fn an_arrayed_known_symbol_places_every_copy() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nWC.COIL\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDBLK\n";
        let known: BTreeSet<String> = ["wc.coil".to_string()].into();
        let at = |p: &ImportedPage| -> Vec<(f64, f64)> { p.symbols.iter().map(|s| (s.at.x, s.at.y)).collect() };
        // 3 columns 10 apart, 2 rows 5 apart (y flipped on the page), moved so the lowest
        // left copy sits at the frame corner (20, 20).
        let ents = "0\nINSERT\n66\n1\n2\nWC.COIL\n10\n1\n20\n2\n70\n3\n71\n2\n44\n10\n45\n5\n0\nATTRIB\n2\nTAG\n1\n-K1\n0\nSEQEND\n";
        let p = page(&dxf(ents, blocks), 1.0, &known)?;
        assert_eq!(
            at(&p),
            [
                (20.0, 25.0),
                (30.0, 25.0),
                (40.0, 25.0),
                (20.0, 20.0),
                (30.0, 20.0),
                (40.0, 20.0)
            ]
        );
        assert!(p.symbols.iter().all(|s| s.symbol == "wc.coil"));
        // Only the first copy keeps the tag, and that is said.
        let tags: Vec<_> = p
            .symbols
            .iter()
            .map(|s| s.tag.as_ref().map(|t| t.to_string()))
            .collect();
        assert_eq!(tags[0].as_deref(), Some("-K1"));
        assert!(tags[1..].iter().all(Option::is_none), "{tags:?}");
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("an array of 6 copies, only the first keeps the device tag -K1")),
            "{:?}",
            p.warnings
        );
        // Turned by 90 degrees: the columns run up, the rows run left; the spacing is not scaled.
        let turned = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n41\n2\n42\n2\n50\n90\n70\n2\n71\n2\n44\n10\n45\n5\n";
        let p = page(&dxf(turned, blocks), 1.0, &known)?;
        assert_eq!(at(&p), [(25.0, 30.0), (25.0, 20.0), (20.0, 30.0), (20.0, 20.0)]);
        assert!(p.symbols.iter().all(|s| s.rotation == p.symbols[0].rotation));
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        // A copy whose position is not a number once scaled is left out and said.
        let far = "0\nINSERT\n2\nWC.COIL\n10\n0\n20\n0\n70\n2\n44\n1e308\n";
        let p = page(&dxf(far, blocks), 10.0, &known)?;
        assert_eq!(p.symbols.len(), 1);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("1 entity whose size is not a number once placed")),
            "{:?}",
            p.warnings
        );
        // A huge array stops at the shared limit and counts the copies left out. The symbols
        // use up the budget the drawn entities share, so the line after them is left out too.
        let huge = "0\nINSERT\n2\nWC.COIL\n70\n2000\n71\n1001\n44\n1e-9\n45\n1e-9\n\
                    0\nLINE\n10\n0\n20\n0\n11\n1e-9\n21\n0\n";
        let p = page(&dxf(huge, blocks), 1.0, &known)?;
        assert_eq!(p.symbols.len(), MAX_DRAWN);
        assert!(p.graphics.is_empty(), "{:?}", p.graphics);
        // 2000 x 1001 copies, 2000 of them past the limit, plus the line.
        assert!(
            p.warnings
                .iter()
                .any(|w| w.starts_with("2001 entities not drawn: the drawing expands")),
            "{:?}",
            p.warnings
        );
        Ok(())
    }

    /// A copy in range whose column and row steps would overflow summed on their own is kept:
    /// the steps are added to the insertion point one at a time.
    #[test]
    fn an_array_copy_in_range_past_two_large_steps_is_kept() -> Result<()> {
        let ins = "0\nINSERT\n2\nB\n10\n-1e308\n20\n0\n50\n45\n70\n2\n71\n2\n44\n1.5e308\n45\n-1.5e308\n";
        let d = parse(&dxf(ins, ""))?;
        let cells = ArrayCells::of(&d.entities[0]);
        let (x, y) = cells.at(3, (-1e308, 0.0));
        assert!(x.is_finite() && y.is_finite() && x > 1e308, "{x} {y}");
        // Drawn: all four copies of the line are kept, the last one included.
        let blocks = "0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let (g, skipped) = drawn(ins, blocks)?;
        assert_eq!(g.len(), 4, "{g:?} {skipped:?}");
        assert!(g.iter().all(finite_shape), "{g:?}");
        assert!(
            g.iter().any(|s| matches!(s, Shape::Line { a, .. } if a.x > 1e308)),
            "{g:?}"
        );
        Ok(())
    }

    #[test]
    fn every_entity_past_the_budget_is_counted() -> Result<()> {
        let line = "0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n";
        let d = parse(&dxf(&line.repeat(5), ""))?;
        let mut skipped = BTreeMap::new();
        let mut budget = Budget::new(2);
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut budget);
        assert_eq!(shapes.len(), 2);
        assert_eq!(skipped.get(OVER_LIMIT), Some(&3), "{skipped:?}");
        assert_eq!(budget.entities, 0);
        Ok(())
    }

    #[test]
    fn attributes_of_an_invisible_insert_use_the_budget() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nIN\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let attribs = "0\nATTRIB\n2\nA\n1\nx\n0\nATTRIB\n2\nB\n1\ny\n0\nATTRIB\n2\nC\n1\nz\n";
        let hidden = format!("0\nINSERT\n2\nIN\n10\n0\n20\n0\n60\n1\n66\n1\n{attribs}");
        // The INSERT and two of its attributes take the budget of 3; the third attribute and
        // the two lines after it are counted as over the limit, and nothing is drawn.
        let line = "0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n";
        let d = parse(&dxf(&format!("{hidden}{line}{line}"), blocks))?;
        let (mut skipped, mut budget) = (BTreeMap::new(), Budget::new(3));
        let (shapes, _) = draw(&d, &d.entities, &mut skipped, &mut budget);
        assert!(shapes.is_empty(), "{shapes:?}");
        assert_eq!(skipped.get(OVER_LIMIT), Some(&3), "{skipped:?}");
        assert_eq!(budget.entities, 0);
        // A block holding such an INSERT, placed as a 4 x 5 array: each copy walks the
        // attributes again and pays for them, so the budget runs out instead of being walked free.
        let rep = format!("0\nBLOCK\n2\nREP\n{hidden}0\nENDBLK\n");
        let arr = "0\nINSERT\n2\nREP\n10\n0\n20\n0\n70\n4\n71\n5\n44\n1\n45\n1\n";
        let d = parse(&dxf(arr, &format!("{blocks}{rep}")))?;
        let (mut skipped, mut budget) = (BTreeMap::new(), Budget::new(50));
        draw(&d, &d.entities, &mut skipped, &mut budget);
        assert_eq!(budget.entities, 0, "20 copies of 4 entities need more than 50");
        assert!(skipped.get(OVER_LIMIT).is_some_and(|n| *n > 0), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn a_solid_is_a_filled_outline() -> Result<()> {
        // A triangle (third and fourth corner the same) and a square, corners in "Z" order.
        let ents = "0\nSOLID\n10\n0\n20\n0\n11\n4\n21\n0\n12\n0\n22\n3\n13\n0\n23\n3\n\
            0\nSOLID\n10\n0\n20\n0\n11\n1\n21\n0\n12\n0\n22\n1\n13\n1\n23\n1\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(skipped.is_empty());
        assert_eq!(poly(&g[0]).0.len(), 3);
        let (square, closed, filled) = poly(&g[1]);
        assert!(closed && filled);
        assert_eq!(square[2], Point::new(1.0, -1.0), "the fourth corner comes third");
        Ok(())
    }

    /// A WIPEOUT becomes a mask over its clip boundary (#2044): one of a single pixel with a
    /// rectangle boundary, one of 100 x 50 pixels with the same rectangle as four points. Both
    /// cover (10, 20) to (40, 35).
    #[test]
    fn a_wipeout_is_a_mask() -> Result<()> {
        let ents = "0\nWIPEOUT\n10\n10\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n\
            0\nWIPEOUT\n10\n10\n20\n20\n11\n0.3\n21\n0\n12\n0\n22\n0.3\n13\n100\n23\n50\n\
            71\n2\n91\n4\n14\n-0.5\n24\n-0.5\n14\n99.5\n24\n-0.5\n14\n99.5\n24\n49.5\n14\n-0.5\n24\n49.5\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(g.len(), 2, "{g:?}");
        for shape in &g {
            let Shape::Mask { points, .. } = shape else {
                unreachable!("not a mask: {shape:?}")
            };
            assert_eq!(points.len(), 4, "{points:?}");
            let (min, max) = shape.bounds();
            let close = |a: Point, b: Point| a.distance(b) < 1e-9;
            assert!(close(min, Point::new(10.0, -35.0)), "{points:?}");
            assert!(close(max, Point::new(40.0, -20.0)), "{points:?}");
        }
        Ok(())
    }

    /// A DXF with an OBJECTS section holding image definitions after the entities.
    fn dxf_with_images(entities: &str, objects: &str) -> String {
        format!("0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n{objects}0\nENDSEC\n0\nEOF\n")
    }

    /// An upright IMAGE inside a block placed at a quarter turn is turned on the page, and said;
    /// the same block placed unturned says nothing.
    #[test]
    fn an_image_in_a_turned_block_is_said() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nB\n10\n0\n20\n0\n\
            0\nIMAGE\n10\n0\n20\n0\n11\n1\n21\n0\n12\n0\n22\n1\n13\n20\n23\n10\n340\n2A\n0\nENDBLK\n";
        let objects = "0\nDICTIONARY\n5\nC\n0\nIMAGEDEF\n5\n2A\n1\nlogo.png\n10\n20\n20\n10\n";
        let file = |rot: &str| {
            format!(
                "0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
                 0\nINSERT\n2\nB\n10\n0\n20\n0\n50\n{rot}\n0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n{objects}0\nENDSEC\n0\nEOF\n"
            )
        };
        let turned = |rot: &str| -> Result<bool> {
            let out = page(&file(rot), 1.0, &BTreeSet::new())?;
            assert!(
                out.graphics.iter().any(|g| matches!(g, Shape::Picture { .. })),
                "{out:?}"
            );
            Ok(out.warnings.iter().any(|w| w.contains("at an angle")))
        };
        assert!(turned("90")?);
        assert!(!turned("0")?);
        Ok(())
    }

    /// An IMAGE whose definition is in the file becomes a picture over its rectangle, named by
    /// the definition's file path (#2061); one without a definition is counted as not read, and
    /// one at an angle is placed upright over its bounds and said.
    #[test]
    fn an_image_becomes_a_picture_named_by_its_definition() -> Result<()> {
        let ents = "0\nIMAGE\n10\n10\n20\n20\n11\n0.5\n21\n0\n12\n0\n22\n0.25\n13\n60\n23\n40\n340\n2a\n\
            0\nIMAGE\n10\n0\n20\n0\n11\n1\n21\n0\n12\n0\n22\n1\n13\n5\n23\n5\n340\nFF\n\
            0\nIMAGE\n10\n0\n20\n0\n11\n0.7071\n21\n0.7071\n12\n-0.7071\n22\n0.7071\n13\n10\n23\n10\n340\n2A\n\
            0\nIMAGE\n10\n0\n20\n0\n11\n0\n21\n1\n12\n-1\n22\n0\n13\n20\n23\n10\n340\n2A\n\
            0\nIMAGE\n10\n0\n20\n0\n11\n-1\n21\n0\n12\n0\n22\n-1\n13\n20\n23\n10\n340\n2A\n";
        let objects = "0\nDICTIONARY\n5\nC\n0\nIMAGEDEF\n5\n2A\n1\nC:\\Drawings\\logo.png\n10\n60\n20\n40\n";
        let d = parse(&dxf_with_images(ents, objects))?;
        assert_eq!(d.images.get("2A").map(String::as_str), Some("C:\\Drawings\\logo.png"));
        let (mut raw, mut points, mut skipped) = (Vec::new(), Vec::new(), BTreeMap::new());
        let mut budget = Budget::new(MAX_DRAWN);
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1.0,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut points,
            &mut skipped,
            &mut budget,
        );
        let g: Vec<Shape> = raw.into_iter().map(|(_, s)| s).collect();
        assert_eq!(g.len(), 4, "{g:?}");
        let close = |a: Point, b: Point| a.distance(b) < 1e-3;
        let Some(Shape::Picture { min, max, file }) = g.first() else {
            unreachable!("not a picture: {g:?}")
        };
        assert!(
            close(*min, Point::new(10.0, -30.0)) && close(*max, Point::new(40.0, -20.0)),
            "{g:?}"
        );
        assert_eq!(file, "C:\\Drawings\\logo.png");
        let Some(Shape::Picture { min, max, .. }) = g.get(1) else {
            unreachable!("not a picture: {g:?}")
        };
        assert!(
            close(*min, Point::new(-7.071, -14.142)) && close(*max, Point::new(7.071, 0.0)),
            "{g:?}"
        );
        assert_eq!(skipped.get("IMAGE"), Some(&1), "{skipped:?}");
        // The 45-degree one, the quarter turn and the half turn; the upright one is not said.
        assert_eq!(skipped.get(IMAGE_TURNED), Some(&3), "{skipped:?}");
        let warnings = skipped_warnings(skipped);
        assert!(warnings.contains(&"1 IMAGE entity not read".to_owned()), "{warnings:?}");
        assert!(
            warnings
                .iter()
                .any(|w| w.starts_with("3 IMAGEs at an angle placed upright")),
            "{warnings:?}"
        );
        // A symbol holds no pictures: there the IMAGE is not read.
        let (sym, _) = symbol_with_warnings(
            &dxf_with_images(&format!("0\nLINE\n10\n0\n20\n0\n11\n5\n21\n0\n{ents}"), objects),
            "s",
            "S",
        )
        .unwrap_or_else(|why| unreachable!("{why}"));
        assert!(!sym.graphics.iter().any(|g| matches!(g, Shape::Picture { .. })));
        Ok(())
    }

    /// An IMAGE whose placement or size is not numbers is left out and counted.
    #[test]
    fn an_image_that_is_not_numbers_is_left_out() -> Result<()> {
        let ents = "0\nIMAGE\n10\nbad\n20\n0\n11\n1\n21\n0\n12\n0\n22\n1\n13\n5\n23\n5\n340\n2A\n";
        let objects = "0\nIMAGEDEF\n5\n2A\n1\nlogo.png\n";
        let d = parse(&dxf_with_images(ents, objects))?;
        let (mut raw, mut points, mut skipped) = (Vec::new(), Vec::new(), BTreeMap::new());
        let mut budget = Budget::new(MAX_DRAWN);
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1.0,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut points,
            &mut skipped,
            &mut budget,
        );
        assert!(raw.is_empty(), "{raw:?}");
        assert_eq!(skipped.get(IMAGE_NOT_NUMBERS), Some(&1), "{skipped:?}");
        Ok(())
    }

    /// A WIPEOUT with a corner that is not a number, or an insertion point that is not a
    /// number, is left out and counted, not drawn as a triangle or at 0,0 (#2062 review).
    #[test]
    fn a_wipeout_that_is_not_numbers_is_left_out() -> Result<()> {
        let ents = "0\nWIPEOUT\n10\n10\n20\n20\n11\n0.3\n21\n0\n12\n0\n22\n0.3\n13\n100\n23\n50\n\
            71\n2\n91\n4\n14\n-0.5\n24\n-0.5\n14\n99.5\n24\n-0.5\n14\nnan\n24\n49.5\n14\n-0.5\n24\n49.5\n\
            0\nWIPEOUT\n10\nbad\n20\n20\n11\n30\n21\n0\n12\n0\n22\n15\n13\n1\n23\n1\n\
            71\n1\n91\n2\n14\n-0.5\n24\n-0.5\n14\n0.5\n24\n0.5\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(g.is_empty(), "{g:?}");
        assert_eq!(skipped.get(WIPEOUT_NOT_NUMBERS), Some(&2), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn a_hole_in_a_solid_hatch_stays_open() -> Result<()> {
        // Outer square 0..10 and an island square 4..6, both as polyline loops.
        let ents = "0\nHATCH\n2\nSOLID\n70\n1\n91\n2\n\
            92\n3\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n10\n0\n20\n10\n97\n0\n\
            92\n18\n72\n0\n73\n1\n93\n4\n10\n4\n20\n4\n10\n6\n20\n4\n10\n6\n20\n6\n10\n4\n20\n6\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        assert_eq!(g.len(), 1, "one outline with the hole cut in");
        let (pts, _, filled) = poly(&g[0]);
        assert!(filled);
        let lp: Vec<(f64, f64)> = pts.iter().map(|q| (q.x, -q.y)).collect();
        assert!(
            (area2(&lp).abs() / 2.0 - 96.0).abs() < 1e-9,
            "100 minus the 4 of the hole"
        );
        assert!(!inside((5.0, 5.0), &lp), "the island is not filled");
        assert!(inside((1.0, 1.0), &lp));
        Ok(())
    }

    #[test]
    fn hatch_edges_stored_backwards_and_clockwise_still_make_the_outline() -> Result<()> {
        // Square 0..10 with its second edge stored end to start, and a clockwise ellipse edge
        // (a circle of radius 5 round (5, 10)) from 0 down to -180, stored as 0 and 180.
        let ents = "0\nHATCH\n2\nSOLID\n70\n1\n91\n1\n92\n1\n93\n4\n\
            72\n1\n10\n0\n20\n0\n11\n10\n21\n0\n\
            72\n1\n10\n10\n20\n10\n11\n10\n21\n0\n\
            72\n3\n10\n5\n20\n10\n11\n5\n21\n0\n40\n1\n50\n0\n51\n180\n73\n0\n\
            72\n1\n10\n0\n20\n10\n11\n0\n21\n0\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        let (pts, _, _) = poly(&g[0]);
        let lp: Vec<(f64, f64)> = pts.iter().map(|q| (q.x, -q.y)).collect();
        // The clockwise half circle from (10,10) to (0,10) dips down to (5,5).
        assert!(
            lp.iter().any(|p| (p.0 - 5.0).abs() < 1e-9 && (p.1 - 5.0).abs() < 1e-9),
            "{lp:?}"
        );
        assert!(
            lp.iter().all(|p| p.1 <= 10.0 + 1e-9),
            "nothing above the square: {lp:?}"
        );
        // No zig-zag: the outline never crosses itself back along the bottom.
        assert!((area2(&lp).abs() / 2.0 - (100.0 - std::f64::consts::PI * 12.5)).abs() < 0.5);
        Ok(())
    }

    #[test]
    fn an_old_spline_edge_without_fit_points_keeps_the_next_loop() -> Result<()> {
        // Loop 1: a straight degree-1 spline edge and a line back; no fit-point count. Loop 2:
        // a triangle. Both must come in.
        let ents = "0\nHATCH\n2\nSOLID\n70\n1\n91\n2\n\
            92\n1\n93\n3\n\
            72\n4\n94\n1\n73\n0\n74\n0\n95\n4\n96\n2\n40\n0\n40\n0\n40\n1\n40\n1\n10\n0\n20\n0\n10\n10\n20\n0\n\
            72\n1\n10\n10\n20\n0\n11\n5\n21\n5\n\
            72\n1\n10\n5\n20\n5\n11\n0\n21\n0\n97\n0\n\
            92\n2\n72\n0\n73\n1\n93\n3\n10\n20\n20\n0\n10\n30\n20\n0\n10\n25\n20\n5\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        assert_eq!(g.len(), 2, "{g:?}");
        Ok(())
    }

    #[test]
    fn a_mirrored_arc_and_ellipse_land_on_the_other_side() -> Result<()> {
        // Extrusion (0, 0, -1): x of the entity's own coordinates runs the other way.
        let ents = "0\nARC\n10\n10\n20\n0\n40\n5\n50\n0\n51\n90\n230\n-1\n\
                    0\nELLIPSE\n10\n0\n20\n0\n11\n5\n21\n0\n40\n0.5\n41\n0\n42\n1.5707963267948966\n230\n-1\n\
                    0\nVIEWPORT\n";
        let (g, skipped) = drawn(ents, "")?;
        assert!(skipped.is_empty(), "a viewport is no loss: {skipped:?}");
        // The arc's centre is mirrored to (-10, 0); 0..90 becomes 90..180.
        assert_eq!(
            g[0],
            Shape::Arc {
                center: Point::new(-10.0, 0.0),
                radius: 5.0,
                start: -180.0,
                end: -90.0
            }
        );
        // The quarter ellipse runs from (5, 0) to (0, -2.5) instead of (0, 2.5).
        let (e, _, _) = poly(&g[1]);
        assert!(near(e[0], Point::new(5.0, 0.0)));
        assert!(
            near(*e.last().unwrap_or(&Point::new(0.0, 0.0)), Point::new(0.0, 2.5)),
            "{e:?}"
        );
        Ok(())
    }

    #[test]
    fn a_mirrored_text_and_attrib_land_on_the_other_side() -> Result<()> {
        // Extrusion (0, 0, -1): the insertion point and rotation are in mirrored coordinates.
        let ents = "0\nTEXT\n10\n10\n20\n5\n40\n2\n50\n30\n230\n-1\n1\nK1\n\
                    0\nATTRIB\n10\n0\n20\n0\n11\n4\n21\n3\n72\n2\n40\n2\n230\n-1\n1\nX\n2\nTAG\n\
                    0\nTEXT\n10\n10\n20\n5\n40\n2\n50\n30\n1\nPLAIN\n\
                    0\nMTEXT\n10\n10\n20\n5\n40\n2\n230\n-1\n1\nM\n";
        let (g, _) = drawn(ents, "")?;
        let placed: Vec<(Point, f64)> = g
            .iter()
            .filter_map(|s| match s {
                Shape::Text { at, angle, .. } => Some((*at, *angle)),
                _ => None,
            })
            .collect();
        assert_eq!(
            placed,
            [
                (Point::new(-10.0, -5.0), 150.0),
                (Point::new(-4.0, -3.0), 180.0),
                (Point::new(10.0, -5.0), 30.0),
                (Point::new(10.0, -5.0), 0.0),
            ]
        );
        Ok(())
    }

    fn filled_area(lp: &[(f64, f64)]) -> f64 {
        area2(lp).abs() / 2.0
    }

    #[test]
    fn a_bridge_never_crosses_another_hole_or_the_outline() {
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        // A small hole sits between the big hole's corner and the outline's corner.
        let out = with_holes(
            &[sq(0.0, 0.0, 10.0, 10.0), sq(3.0, 3.0, 9.0, 9.0), sq(9.3, 9.3, 9.6, 9.6)],
            0,
        )
        .unwrap_or_default();
        assert_eq!(out.len(), 1);
        let want = 100.0 - 36.0 - 0.09;
        assert!((filled_area(&out[0]) - want).abs() < 1e-9, "{}", filled_area(&out[0]));
        // Every bridge leaves the hole without crossing any edge of the result.
        let lp = &out[0];
        let n = lp.len();
        for i in 0..n {
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                assert!(
                    !crosses(lp[i], lp[(i + 1) % n], lp[j], lp[(j + 1) % n]),
                    "edges {i} and {j} cross"
                );
            }
        }
        // An outline with a slot: the hole must not bridge across the slot.
        let slotted = vec![
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (5.5, 10.0),
            (5.05, 6.0),
            (5.5, 2.0),
            (4.9, 2.0),
            (4.9, 10.0),
            (0.0, 10.0),
        ];
        let out = with_holes(&[slotted.clone(), sq(4.6, 5.9, 4.8, 6.1)], 0).unwrap_or_default();
        let want = filled_area(&slotted) - 0.04;
        assert!((filled_area(&out[0]) - want).abs() < 1e-9);
        let lp = &out[0];
        let n = lp.len();
        for i in 0..n {
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                assert!(
                    !crosses(lp[i], lp[(i + 1) % n], lp[j], lp[(j + 1) % n]),
                    "edges {i} and {j} cross"
                );
            }
        }
    }

    #[test]
    fn a_new_spline_edge_with_no_fit_points_keeps_the_edges_after_it() -> Result<()> {
        // R2010: spline edge with `97 0`, then two line edges closing the triangle.
        let ents = "0\nHATCH\n2\nSOLID\n70\n1\n91\n1\n92\n1\n93\n3\n\
            72\n4\n94\n1\n73\n0\n74\n0\n95\n4\n96\n2\n40\n0\n40\n0\n40\n1\n40\n1\n10\n0\n20\n0\n10\n10\n20\n0\n97\n0\n\
            72\n1\n10\n10\n20\n0\n11\n5\n21\n5\n\
            72\n1\n10\n5\n20\n5\n11\n0\n21\n0\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        assert_eq!(g.len(), 1);
        let (pts, _, _) = poly(&g[0]);
        assert!(
            pts.iter().any(|q| near(*q, Point::new(5.0, -5.0))),
            "the line edges came in: {pts:?}"
        );
        Ok(())
    }

    #[test]
    fn huge_or_odd_angles_give_a_bounded_curve() -> Result<()> {
        let ents = "0\nELLIPSE\n10\n0\n20\n0\n11\n5\n21\n0\n40\n0.5\n41\n0\n42\n1e300\n\
            0\nELLIPSE\n10\n0\n20\n0\n11\n5\n21\n0\n40\n0.5\n41\n0\n42\n-20\n\
            0\nHATCH\n2\nSOLID\n70\n1\n91\n1\n92\n1\n93\n2\n\
            72\n2\n10\n0\n20\n0\n40\n5\n50\n0\n51\n1e12\n73\n1\n72\n1\n10\n5\n20\n0\n11\n5\n21\n0\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        for s in &g {
            let (pts, _, _) = poly(s);
            assert!(!pts.is_empty() && pts.len() <= 80, "{}", pts.len());
            assert!(pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        }
        // -20 radians is the same as -20 + 4 turns: about 5.13 rad of sweep, not 4 points.
        let (p, _, _) = poly(&g[1]);
        assert!(p.len() > 50);
        assert_eq!(turn(f64::NAN, 360.0), None);
        assert_eq!(turn(720.0, 360.0), Some(360.0));
        Ok(())
    }

    #[test]
    fn spline_points_that_are_not_numbers_are_left_out() -> Result<()> {
        let ents = "0\nSPLINE\n71\n3\n11\n0\n21\n0\n11\nNaN\n21\n1\n11\n5\n21\n1e999\n11\n10\n21\n0\n";
        let (g, skipped) = drawn(ents, "")?;
        let (s, _, _) = poly(&g[0]);
        assert_eq!(s, [Point::new(0.0, 0.0), Point::new(10.0, 0.0)]);
        // Joined straight because points were left out: said.
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        // Also when a coordinate is not read as a number at all.
        let ents = "0\nSPLINE\n71\n3\n11\n0\n21\n0\n11\nbad\n21\n1\n11\n10\n21\n0\n";
        let (g, skipped) = drawn(ents, "")?;
        assert_eq!(g.len(), 1);
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        // Three points left: still joined straight, and each x keeps its own y.
        let ents = "0\nSPLINE\n71\n3\n11\n0\n21\n0\n11\nbad\n21\n9\n11\n10\n21\n0\n11\n10\n21\n10\n";
        let (g, skipped) = drawn(ents, "")?;
        let (s, _, _) = poly(&g[0]);
        assert_eq!(
            s,
            [Point::new(0.0, 0.0), Point::new(10.0, 0.0), Point::new(10.0, -10.0)]
        );
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn a_clockwise_arc_edge_and_a_counter_clockwise_ellipse_edge() -> Result<()> {
        // Square 0..10 whose top is a clockwise arc edge round (5, 10) radius 5 (stored mirrored:
        // 0 and 180 stand for 0 and -180), and a second loop with a counter-clockwise ellipse
        // edge (half ellipse above the x axis) closed by a line.
        let ents = "0\nHATCH\n2\nSOLID\n70\n1\n91\n2\n\
            92\n1\n93\n4\n72\n1\n10\n0\n20\n0\n11\n10\n21\n0\n72\n1\n10\n10\n20\n0\n11\n10\n21\n10\n\
            72\n2\n10\n5\n20\n10\n40\n5\n50\n0\n51\n180\n73\n0\n72\n1\n10\n0\n20\n10\n11\n0\n21\n0\n97\n0\n\
            92\n1\n93\n2\n72\n3\n10\n30\n20\n0\n11\n5\n21\n0\n40\n0.5\n50\n0\n51\n180\n73\n1\n72\n1\n10\n25\n20\n0\n11\n35\n21\n0\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        assert_eq!(g.len(), 2);
        let (a, _, _) = poly(&g[0]);
        assert!(
            a.iter().any(|q| near(*q, Point::new(5.0, -5.0))),
            "the clockwise arc dips into the square"
        );
        let (b, _, _) = poly(&g[1]);
        assert!(
            b.iter().any(|q| near(*q, Point::new(30.0, -2.5))),
            "the top of the half ellipse"
        );
        Ok(())
    }

    #[test]
    fn hatch_styles_decide_which_islands_are_filled() {
        let sq = |a: f64, b: f64| vec![(a, a), (b, a), (b, b), (a, b)];
        let loops = || vec![sq(0.0, 10.0), sq(2.0, 8.0), sq(4.0, 6.0)];
        let area = |style| {
            with_holes(&loops(), style)
                .unwrap_or_default()
                .iter()
                .map(|l| area2(l).abs() / 2.0)
                .sum::<f64>()
        };
        // Normal: ring, hole, island again.
        assert!((area(0) - (100.0 - 36.0 + 4.0)).abs() < 1e-9);
        // Outer: the outermost ring only.
        assert!((area(1) - 64.0).abs() < 1e-9);
        // Ignore: the whole outer loop.
        assert!((area(2) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn a_huge_start_angle_still_gives_a_curve() {
        let (pts, closed) = ellipse_points((0.0, 0.0), (5.0, 0.0), 0.5, 1e300, 1e300);
        assert!(closed);
        let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
        let spread = xs.iter().cloned().fold(f64::MIN, f64::max) - xs.iter().cloned().fold(f64::MAX, f64::min);
        assert!(spread > 9.0, "a real ellipse, not one point: {spread}");
        let arc = arc_points((0.0, 0.0), 1.0, 1e20, 1e20 + 90.0, true);
        let first = arc[0];
        assert!(arc.iter().any(|p| (p.0 - first.0).hypot(p.1 - first.1) > 1.0));
    }

    #[test]
    fn a_spline_of_huge_degree_is_not_evaluated() {
        let n = 1001;
        let ctrl: Vec<(f64, f64)> = (0..n).map(|i| (i as f64, 0.0)).collect();
        let mut knots = vec![0.0; n];
        knots.extend(vec![1.0; n]);
        let started = std::time::Instant::now();
        assert!(bspline_points(&ctrl, &knots, &[], n - 1).is_none());
        assert!(started.elapsed().as_secs() < 1);
        // A normal degree still works.
        let k3 = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        assert!(bspline_points(&ctrl[..4], &k3, &[], 3).is_some());
    }

    #[test]
    fn a_hole_too_big_to_search_leaves_the_hatch_unfilled_not_hung_on() {
        let ring = |r: f64, n: usize| -> Vec<(f64, f64)> {
            (0..n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    (r * t.cos(), r * t.sin())
                })
                .collect()
        };
        let started = std::time::Instant::now();
        let out = with_holes(&[ring(10.0, 3000), ring(5.0, 3000)], 0);
        assert!(out.is_none(), "no fill over the hole");
        assert!(started.elapsed().as_secs() < 5);
    }

    #[test]
    fn many_nested_loops_stop_at_the_budget() {
        // 5000 nested squares: each inside the one before.
        let loops: Vec<Vec<(f64, f64)>> = (0..5000)
            .map(|i| {
                let (a, b) = (i as f64, 20_000.0 - i as f64);
                vec![(a, a), (b, a), (b, b), (a, b)]
            })
            .collect();
        // The work each call really does (vertices visited, pairs and walls collected, crossing
        // tests), counted rather than timed: a timing bound fails on a busy machine, a count
        // does not. Each call must stay within the nesting budget plus the bridge budget.
        let work_of = |loops: &[Vec<(f64, f64)>], style: i64| {
            HOLE_WORK.with(|w| w.set(0));
            let out = with_holes(loops, style);
            (out, HOLE_WORK.with(std::cell::Cell::get))
        };
        let limit = NESTING_BUDGET + HATCH_BRIDGE_WORK;
        // Nesting found walking out from the smallest loop around: cheap for proper nesting.
        let (out, work) = work_of(&loops[..40], 1);
        assert!(out.is_some());
        assert!(work < 10_000, "{work}");
        // Side by side loops need every pair compared; that many stop at the budget.
        let apart: Vec<Vec<(f64, f64)>> = (0..5000)
            .map(|i| {
                let a = i as f64 * 3.0;
                vec![(a, 0.0), (a + 1.0, 0.0), (a + 1.0, 1.0), (a, 1.0)]
            })
            .collect();
        let (out, work) = work_of(&apart, 0);
        assert!(out.is_none());
        assert!(work <= NESTING_BUDGET, "{work}");
        // Deep nesting with normal style: every other loop is a hole to bridge, and all the
        // bridges together stop at the hatch's budget.
        let deep: Vec<Vec<(f64, f64)>> = (0..20_000)
            .map(|i| {
                let (a, b) = (i as f64, 50_000.0 - i as f64);
                vec![(a, a), (b, a), (b, b), (a, b)]
            })
            .collect();
        let (out, work) = work_of(&deep, 0);
        assert!(out.is_none());
        assert!(work <= limit, "{work}");
    }

    #[test]
    fn a_hole_far_from_the_origin_keeps_its_winding() {
        let c = f64::from(1u32 << 30);
        let sq = |a: f64, b: f64| vec![(c + a, c + a), (c + b, c + a), (c + b, c + b), (c + a, c + b)];
        assert!((area2(&sq(0.0, 4.0)) - 32.0).abs() < 1e-6);
        let out = with_holes(&[sq(0.0, 4.0), sq(1.0, 2.0)], 0).unwrap_or_default();
        assert_eq!(out.len(), 1);
        assert!((area2(&out[0]) / 2.0 - 15.0).abs() < 1e-6, "{}", area2(&out[0]) / 2.0);
    }

    #[test]
    fn spline_weights_pull_the_curve() {
        // A rational quadratic with these weights is an exact quarter circle.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let ctrl = [(1.0, 0.0, 1.0), (h, h, h), (0.0, 1.0, 1.0)];
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let mid = de_boor(&ctrl, &knots, 2, 0.5).unwrap_or((f64::NAN, f64::NAN));
        assert!((mid.0 - h).abs() < 1e-9 && (mid.1 - h).abs() < 1e-9, "{mid:?}");
        // And bspline_points applies the weights it is given: every sample on the unit circle.
        let pts = bspline_points(&[(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], &knots, &[1.0, h, 1.0], 2).unwrap_or_default();
        assert!(!pts.is_empty());
        assert!(pts.iter().all(|p| (p.0.hypot(p.1) - 1.0).abs() < 1e-9));
        let plain = bspline_points(&[(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], &knots, &[], 2).unwrap_or_default();
        assert!(
            plain.iter().any(|p| (p.0.hypot(p.1) - 1.0).abs() > 0.01),
            "unweighted is no circle"
        );
    }

    #[test]
    fn a_block_is_placed_by_its_base_point() -> Result<()> {
        let blocks = "0\nBLOCK\n2\nB\n10\n5\n20\n5\n0\nLINE\n10\n5\n20\n5\n11\n10\n21\n5\n0\nENDBLK\n";
        let (g, _) = drawn("0\nINSERT\n2\nB\n10\n0\n20\n0\n", blocks)?;
        // (0, 0) to (5, 0) in DXF coordinates; page coordinates flip y.
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(5.0, 0.0)
            }]
        );
        // Turned and scaled about the base point too: (5, 5) stays on the insertion point.
        let (g, _) = drawn("0\nINSERT\n2\nB\n10\n100\n20\n0\n41\n2\n50\n90\n", blocks)?;
        let placed = |s: &Shape| match s {
            Shape::Line { a, b } => {
                a.distance(Point::new(100.0, 0.0)) < 1e-9 && b.distance(Point::new(100.0, -10.0)) < 1e-9
            }
            _ => false,
        };
        assert!(g.len() == 1 && g.iter().all(placed), "{g:?}");
        Ok(())
    }

    #[test]
    fn array_copies_of_a_block_with_a_far_base_point_stay_apart() -> Result<()> {
        // The base point is far past the column spacing: the spacing must not be lost to it.
        let blocks = "0\nBLOCK\n2\nFAR\n10\n1e308\n20\n0\n0\nLINE\n10\n1e308\n20\n0\n11\n1e308\n21\n1\n0\nENDBLK\n";
        let d = parse(&dxf("0\nINSERT\n2\nFAR\n10\n0\n20\n0\n70\n2\n44\n5\n", blocks))?;
        let (mut raw, mut skipped) = (Vec::new(), BTreeMap::new());
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            2.0,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut Vec::new(),
            &mut skipped,
            &mut Budget::new(MAX_DRAWN),
        );
        assert!(skipped.is_empty(), "{skipped:?}");
        let lines: Vec<(Point, Point)> = raw
            .iter()
            .filter_map(|(_, s)| match s {
                Shape::Line { a, b } => Some((*a, *b)),
                _ => None,
            })
            .collect();
        // At page scale 2: the copies start at x = 0 and x = 10 and run 2 up the page.
        assert_eq!(
            lines,
            [
                (Point::new(0.0, 0.0), Point::new(0.0, -2.0)),
                (Point::new(10.0, 0.0), Point::new(10.0, -2.0)),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_point_far_from_a_far_base_point_is_placed_when_shrunk() -> Result<()> {
        // The point minus the base point is past the numbers, but halved it is in range.
        let blocks = "0\nBLOCK\n2\nFAR\n10\n1e308\n20\n0\n0\nLINE\n10\n-1e308\n20\n0\n11\n-1e308\n21\n1\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nFAR\n10\n0\n20\n0\n41\n0.5\n42\n0.5\n";
        let (g, skipped) = drawn(ents, blocks)?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(-1e308, 0.0),
                b: Point::new(-1e308, -0.5)
            }]
        );
        let imported = page(&dxf(ents, blocks), 1.0, &BTreeSet::new());
        assert!(imported.is_ok(), "{:?}", imported.err());
        Ok(())
    }

    #[test]
    fn a_far_block_on_a_far_insertion_point_keeps_its_small_lengths() -> Result<()> {
        // Base point and insertion point alike far out: the line keeps its length of 1.
        let blocks = "0\nBLOCK\n2\nFAR\n10\n1e308\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
        let (g, skipped) = drawn("0\nINSERT\n2\nFAR\n10\n1e308\n20\n0\n", blocks)?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(1.0, 0.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn a_point_whose_placed_difference_overflows_is_placed_another_way() -> Result<()> {
        // The point less the base point is a number, doubled it is not; placed each on their
        // own, the line comes back in range.
        let blocks = "0\nBLOCK\n2\nFAR\n10\n5e307\n20\n0\n0\nLINE\n10\n-5e307\n20\n0\n11\n-5e307\n21\n1\n0\nENDBLK\n";
        let (g, skipped) = drawn("0\nINSERT\n2\nFAR\n10\n1e308\n20\n0\n41\n2\n42\n2\n", blocks)?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(-1e308, 0.0),
                b: Point::new(-1e308, -2.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn a_scaled_far_difference_keeps_the_block_length() -> Result<()> {
        // Base point 2^54, insertion point 3 * 2^54, scale 3: the line of length 3 is 9 long,
        // from 3 * 2^54 + 3 * (0 - 2^54) = 0 to 3 * 2^54 + 3 * (3 - 2^54) = 9.
        let blocks = "0\nBLOCK\n2\nFAR\n10\n18014398509481984\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n3\n21\n0\n0\nENDBLK\n";
        let ents = "0\nINSERT\n2\nFAR\n10\n54043195528445952\n20\n0\n41\n3\n42\n3\n50\n0\n";
        let (g, skipped) = drawn(ents, blocks)?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(9.0, 0.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn a_far_block_inside_a_far_block_is_drawn() -> Result<()> {
        // OUTER's base point is far out one way, INNER's origin and base point far out the
        // other: placed one after the other they cancel, and the line lands at x = 0.
        let blocks = "0\nBLOCK\n2\nINNER\n10\n-1e308\n20\n0\n0\nLINE\n10\n1e308\n20\n0\n11\n1e308\n21\n1\n0\nENDBLK\n\
                      0\nBLOCK\n2\nOUTER\n10\n1e308\n20\n0\n0\nINSERT\n2\nINNER\n10\n-1e308\n20\n0\n0\nENDBLK\n";
        let (g, skipped) = drawn("0\nINSERT\n2\nOUTER\n10\n0\n20\n0\n", blocks)?;
        assert_eq!(skipped.get(LINE_NOT_NUMBERS), None, "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, -1.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn a_dimension_block_with_a_far_base_point_in_a_scaled_block_is_placed() -> Result<()> {
        // The dimension's base point doubled is past the numbers; its line placed is not.
        let blocks = "0\nBLOCK\n2\n*D1\n10\n1e308\n20\n0\n0\nLINE\n10\n1e308\n20\n0\n11\n1e308\n21\n1\n0\nENDBLK\n\
                      0\nBLOCK\n2\nOUTER\n10\n0\n20\n0\n0\nDIMENSION\n2\n*D1\n0\nENDBLK\n";
        let (g, skipped) = drawn("0\nINSERT\n2\nOUTER\n41\n2\n42\n2\n", blocks)?;
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, -2.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn a_dimension_is_drawn_by_its_block() -> Result<()> {
        let blocks = "0\nBLOCK\n2\n*D1\n0\nLINE\n10\n0\n20\n0\n11\n0\n21\n5\n0\nENDBLK\n";
        // The second refers to the block in other letters; the third to a missing one.
        let (g, skipped) = drawn(
            "0\nDIMENSION\n2\n*D1\n10\n7\n20\n7\n0\nDIMENSION\n2\n*d1\n0\nDIMENSION\n2\n*D9\n",
            blocks,
        )?;
        let line = Shape::Line {
            a: Point::new(0.0, 0.0),
            b: Point::new(0.0, -5.0),
        };
        assert_eq!(g, [line.clone(), line]);
        assert_eq!(skipped.get("DIMENSION"), Some(&1));
        Ok(())
    }

    #[test]
    fn a_dimension_past_the_nesting_limit_is_counted() -> Result<()> {
        // B0 .. B6 each insert the next; B7, at the deepest level drawn, holds a dimension whose
        // block would be one level deeper. An empty block at the limit counts nothing.
        let mut blocks = String::new();
        for b in 0..7 {
            blocks += &format!("0\nBLOCK\n2\nB{b}\n0\nINSERT\n2\nB{}\n0\nENDBLK\n", b + 1);
        }
        blocks += "0\nBLOCK\n2\nB7\n0\nDIMENSION\n2\n*D1\n0\nINSERT\n2\nEMPTY\n0\nENDBLK\n";
        blocks += "0\nBLOCK\n2\n*D1\n0\nLINE\n10\n0\n20\n0\n11\n0\n21\n5\n0\nENDBLK\n";
        blocks += "0\nBLOCK\n2\nEMPTY\n0\nENDBLK\n";
        let (g, skipped) = drawn("0\nINSERT\n2\nB0\n", &blocks)?;
        assert!(g.is_empty(), "{g:?}");
        assert_eq!(skipped.get(TOO_DEEP), Some(&1), "{skipped:?}");
        assert!(!skipped.contains_key("DIMENSION"), "{skipped:?}");
        let warnings = skipped_warnings(skipped);
        assert_eq!(
            warnings,
            ["1 entity not drawn: in blocks nested more than 8 deep (or inserting themselves)"]
        );
        Ok(())
    }

    #[test]
    fn a_dimension_block_is_placed_by_its_base_point() -> Result<()> {
        let blocks = "0\nBLOCK\n2\n*D2\n10\n5\n20\n5\n0\nLINE\n10\n5\n20\n5\n11\n10\n21\n5\n0\nENDBLK\n";
        let (g, _) = drawn("0\nDIMENSION\n2\n*D2\n", blocks)?;
        assert_eq!(
            g,
            [Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(5.0, 0.0)
            }]
        );
        Ok(())
    }

    #[test]
    fn end_tangents_set_the_directions_and_degree_1_is_the_points() {
        // Through (0, 0), (5, 5), (10, 0) leaving along +x and arriving along +x.
        let pts = through_fit_points(
            &[(0.0, 0.0), (5.0, 5.0), (10.0, 0.0)],
            3,
            (Some((1.0, 0.0)), Some((1.0, 0.0))),
        )
        .unwrap_or_default();
        assert!(pts.len() > 10, "{pts:?}");
        // The slope of the first and last sampled chords: near flat along the tangents, steep
        // (about 2) without them.
        let slope = |a: (f64, f64), b: (f64, f64)| ((b.1 - a.1) / (b.0 - a.0)).abs();
        let free = through_fit_points(&[(0.0, 0.0), (5.0, 5.0), (10.0, 0.0)], 3, (None, None)).unwrap_or_default();
        assert!(slope(pts[0], pts[1]) < 0.15, "leaves along x: {:?}", &pts[..2]);
        assert!(slope(pts[pts.len() - 2], pts[pts.len() - 1]) < 0.15, "arrives along x");
        assert!(slope(free[0], free[1]) > 1.0, "without tangents it leaves steeply");
        // And along +x, not -x, at both ends.
        assert!(
            pts[1].0 > pts[0].0 && pts[pts.len() - 1].0 > pts[pts.len() - 2].0,
            "towards +x"
        );
        let d = pts
            .iter()
            .map(|q| (q.0 - 5.0).hypot(q.1 - 5.0))
            .fold(f64::MAX, f64::min);
        assert!(d < 0.05, "through the middle point: {d}");
        // Two points with tangents make a curve; degree 1 is the points themselves.
        assert!(through_fit_points(&[(0.0, 0.0), (10.0, 0.0)], 3, (Some((0.0, 1.0)), Some((0.0, -1.0)))).is_some());
        let corner = [(0.0, 0.0), (1.0, 1.0), (100.0, 0.0)];
        assert_eq!(through_fit_points(&corner, 1, (None, None)), Some(corner.to_vec()));
        // Degree 1 keeps points closer than the repeat tolerance.
        let tiny = [(0.0, 0.0), (0.0, 5e-13), (2e-12, 0.0), (4e-12, 0.0)];
        assert_eq!(through_fit_points(&tiny, 1, (None, None)), Some(tiny.to_vec()));
        // A start tangent alone still sets the start direction.
        let one =
            through_fit_points(&[(0.0, 0.0), (5.0, 5.0), (10.0, 0.0)], 3, (Some((1.0, 0.0)), None)).unwrap_or_default();
        assert!(
            one.len() > 10 && slope(one[0], one[1]) < 0.15 && one[1].0 > one[0].0,
            "{:?}",
            &one[..2]
        );
    }

    #[test]
    fn a_tangent_that_is_not_a_number_is_ignored() -> Result<()> {
        // Fit points (0, 0), (5, 5), (10, 0); start tangent (NaN, 1), end tangent (1, 0).
        let ents = "0\nSPLINE\n71\n3\n12\nNaN\n22\n1\n13\n1\n23\n0\n\
                    11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n";
        let (g, _) = drawn(ents, "")?;
        let (s, _, _) = poly(&g[0]);
        // The start tangent is ignored, so the start follows the first fit chord (slope 1, page y
        // down: -1), not the vertical a tangent (0, 1) would give; the end follows (1, 0).
        let slope = |a: &Point, b: &Point| (b.y - a.y) / (b.x - a.x);
        let n = s.len();
        assert!((slope(&s[0], &s[1]) + 1.0).abs() < 0.3, "{:?}", &s[..2]);
        assert!(
            slope(&s[n - 2], &s[n - 1]).abs() < 0.15 && s[n - 1].x > s[n - 2].x,
            "{:?}",
            &s[n - 2..]
        );
        Ok(())
    }

    #[test]
    fn a_hatch_spline_edge_by_fit_points_is_a_curve_unless_one_is_not_a_number() -> Result<()> {
        // One loop: a spline edge by fit points (0, 0), (5, 5), (10, 0), closed by a line.
        let hatch = |mid: &str| {
            format!(
                "0\nHATCH\n2\nANSI31\n70\n0\n91\n1\n92\n1\n93\n2\n\
                 72\n4\n94\n3\n73\n0\n74\n0\n95\n0\n96\n0\n97\n3\n11\n0\n21\n0\n11\n5\n21\n{mid}\n11\n10\n21\n0\n\
                 72\n1\n10\n10\n20\n0\n11\n0\n21\n0\n97\n0\n"
            )
        };
        let (g, _) = drawn(&hatch("5"), "")?;
        let (s, _, _) = poly(&g[0]);
        assert!(s.len() > 10, "a curve: {s:?}");
        // A fit point that is not a number: joined straight, not interpolated through 0.
        let (g, _) = drawn(&hatch("NaN"), "")?;
        let (s, _, _) = poly(&g[0]);
        assert!(s.len() <= 4, "straight: {s:?}");
        Ok(())
    }

    #[test]
    fn a_spline_whose_knots_make_no_curve_says_so() -> Result<()> {
        // A quadratic over three points whose knots leave no interval.
        let ents = "0\nSPLINE\n71\n2\n40\n0\n40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n\
                    10\n0\n20\n0\n10\n5\n20\n10\n10\n10\n20\n0\n";
        let (g, skipped) = drawn(ents, "")?;
        assert_eq!(g.len(), 1, "drawn through its points");
        assert_eq!(
            skipped_warnings(skipped),
            ["1 SPLINE whose knots make no curve, drawn through their points"]
        );
        Ok(())
    }

    #[test]
    fn fit_points_that_cannot_be_interpolated_are_joined_and_said() -> Result<()> {
        // Chords of 1e16 and 1 round two parameters to the same value: no curve through them,
        // open or closed.
        let fit = "11\n0\n21\n0\n11\n1e16\n21\n0\n11\n1e16\n21\n1\n11\n0\n21\n1\n";
        for flags in ["0", "1"] {
            let (g, skipped) = drawn(&format!("0\nSPLINE\n70\n{flags}\n71\n3\n{fit}"), "")?;
            assert_eq!(g.len(), 1, "drawn through its points (flags {flags})");
            let (s, _, _) = poly(&g[0]);
            assert!(s.len() <= 5, "a polygon, not a curve: {s:?}");
            assert_eq!(
                skipped_warnings(skipped),
                ["1 SPLINE whose fit points could not be interpolated, drawn through their points"],
                "flags {flags}"
            );
        }
        // Fit points that interpolate fine, and two that need no curve, are not said.
        for ents in [
            "0\nSPLINE\n71\n3\n11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n",
            "0\nSPLINE\n70\n1\n71\n3\n11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n",
            "0\nSPLINE\n71\n3\n11\n0\n21\n0\n11\n10\n21\n0\n",
        ] {
            let (g, skipped) = drawn(ents, "")?;
            assert_eq!(g.len(), 1, "{ents:?}");
            assert!(skipped.is_empty(), "{ents:?}: {skipped:?}");
        }
        Ok(())
    }

    #[test]
    fn a_hatch_spline_edge_whose_fit_points_cannot_be_interpolated_is_said() -> Result<()> {
        // One loop: a spline edge by fit points that cannot be interpolated, closed by a line.
        let hatch = |mid: &str| {
            format!(
                "0\nHATCH\n2\nANSI31\n70\n0\n91\n1\n92\n1\n93\n2\n\
                 72\n4\n94\n3\n73\n0\n74\n0\n95\n0\n96\n0\n97\n4\n\
                 11\n0\n21\n0\n11\n1e16\n21\n0\n11\n1e16\n21\n{mid}\n11\n0\n21\n1\n\
                 72\n1\n10\n0\n20\n1\n11\n0\n21\n0\n97\n0\n"
            )
        };
        let (g, skipped) = drawn(&hatch("1"), "")?;
        assert_eq!(g.len(), 1);
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        // A fit point that is not a number is joined straight too, and said.
        let (_, skipped) = drawn(&hatch("NaN"), "")?;
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        // At a scale where the loop overflows once placed, the loop is left out: only that is
        // said, not a spline drawn through its points.
        let d = parse(&dxf(&hatch("1"), ""))?;
        let (mut raw, mut points, mut skipped, mut budget) =
            (Vec::new(), Vec::new(), BTreeMap::new(), Budget::new(MAX_DRAWN));
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1e300,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut points,
            &mut skipped,
            &mut budget,
        );
        assert_eq!(skipped.get(HATCH_NOT_NUMBERS), Some(&1), "{skipped:?}");
        assert!(!skipped.contains_key(SPLINE_FIT_FAILED), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn a_failed_spline_edge_on_an_island_the_style_ignores_is_not_said() -> Result<()> {
        // A solid hatch: a big square, and inside it an island made of a spline edge whose fit
        // points cannot be interpolated, closed by a line.
        let hatch = |style: &str| {
            format!(
                "0\nHATCH\n2\nSOLID\n70\n1\n75\n{style}\n91\n2\n\
                 92\n3\n72\n0\n73\n1\n93\n4\n10\n-1e17\n20\n-1e17\n10\n1e17\n20\n-1e17\n\
                 10\n1e17\n20\n1e17\n10\n-1e17\n20\n1e17\n97\n0\n\
                 92\n16\n93\n2\n72\n4\n94\n3\n73\n0\n74\n0\n95\n0\n96\n0\n97\n4\n\
                 11\n1\n21\n1\n11\n1e16\n21\n1\n11\n1e16\n21\n2\n11\n1\n21\n2\n\
                 72\n1\n10\n1\n20\n2\n11\n1\n21\n1\n97\n0\n"
            )
        };
        // Normal style: the island is a hole in the fill, and its spline is said.
        let (_, skipped) = drawn(&hatch("0"), "")?;
        assert_eq!(skipped.get(SPLINE_FIT_FAILED), Some(&1), "{skipped:?}");
        // Ignore style: the island is not drawn, so neither is its spline.
        let (g, skipped) = drawn(&hatch("2"), "")?;
        assert_eq!(g.len(), 1, "only the outer square");
        assert!(!skipped.contains_key(SPLINE_FIT_FAILED), "{skipped:?}");
        Ok(())
    }

    #[test]
    fn a_hatch_spline_edge_follows_its_start_tangent() -> Result<()> {
        // A spline edge by fit points (0, 0), (5, 5), (10, 0) with start and end tangents (1, 0)
        // (the fit chords rise and fall at 45 degrees), then two lines back through (5, -5): the
        // edge leaves and arrives flat, and the lines after it are kept.
        let ents = "0\nHATCH\n2\nANSI31\n70\n0\n91\n1\n92\n1\n93\n3\n\
                    72\n4\n94\n3\n73\n0\n74\n0\n95\n0\n96\n0\n97\n3\n11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n\
                    12\n1\n22\n0\n13\n1\n23\n0\n\
                    72\n1\n10\n10\n20\n0\n11\n5\n21\n-5\n72\n1\n10\n5\n20\n-5\n11\n0\n21\n0\n97\n0\n";
        let (g, _) = drawn(ents, "")?;
        let (s, _, _) = poly(&g[0]);
        assert!(s.len() > 10, "{s:?}");
        let slope = (s[1].y - s[0].y) / (s[1].x - s[0].x);
        assert!(slope.abs() < 0.15 && s[1].x > s[0].x, "leaves flat: {:?}", &s[..2]);
        // It arrives at (10, 0) flat too, towards +x.
        let end = s
            .iter()
            .position(|q| (q.x - 10.0).abs() < 1e-6 && q.y.abs() < 1e-6)
            .unwrap_or(0);
        let (a, b) = (s[end.saturating_sub(1)], s[end]);
        assert!(
            end > 0 && ((b.y - a.y) / (b.x - a.x)).abs() < 0.15 && b.x > a.x,
            "{a:?} {b:?}"
        );
        // The two line edges back through (5, -5) (page (5, 5)), below the spline: that vertex
        // is in the outline, so no edge after the spline was skipped.
        assert!(
            s.iter().any(|q| (q.x - 5.0).abs() < 1e-6 && (q.y - 5.0).abs() < 1e-6),
            "the line edges are kept: {s:?}"
        );
        Ok(())
    }

    #[test]
    fn the_last_fit_point_is_kept_and_an_overflowing_curve_is_left_out() -> Result<()> {
        // The last point is within the repeat tolerance of the one before: the curve still ends
        // on it.
        let fit = [(0.0, 0.0), (2e-12, 1e-12), (4e-12, 0.0), (4e-12, 5e-13)];
        let pts = through_fit_points(&fit, 2, (None, None)).unwrap_or_default();
        assert_eq!(pts.last(), Some(&(4e-12, 5e-13)), "{pts:?}");
        // A curve that bulges past its points by a little overflows when placed at a huge
        // scale; its points alone would not.
        let ents = "0\nSPLINE\n71\n2\n11\n0\n21\n0\n11\n0.5\n21\n1\n11\n1\n21\n1\n";
        let d = parse(&format!("0\nSECTION\n2\nENTITIES\n{ents}0\nENDSEC\n0\nEOF\n"))?;
        let (mut raw, mut points, mut skipped, mut budget) =
            (Vec::new(), Vec::new(), BTreeMap::new(), Budget::new(MAX_DRAWN));
        shapes(
            &d,
            &d.entities,
            Xf::ID,
            1.75e308,
            0,
            &|_| false,
            &|_| false,
            &mut raw,
            &mut points,
            &mut skipped,
            &mut budget,
        );
        assert!(raw.is_empty(), "{raw:?}");
        assert_eq!(skipped.get(SPLINE_NOT_NUMBERS), Some(&1), "{skipped:?}");
        Ok(())
    }
}
