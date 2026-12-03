//! Editing several items at once: move, delete, rotate, mirror, copy and paste.

use std::collections::{BTreeMap, BTreeSet};

use wc_core::geom::{Align, Point, Rotation, Shape};
use wc_core::{Device, DeviceTag, Endpoint, Page, PlacedSymbol, RevisionCloud, Wire};

use crate::state::{Open, Selection};

/// Copied items, kept in the app between pages (and projects).
#[derive(Debug, Clone, Default)]
pub struct Clipboard {
    pub symbols: Vec<PlacedSymbol>,
    pub wires: Vec<Wire>,
    /// Devices of the copied symbols, so a paste into another project keeps descriptions and parts.
    pub devices: BTreeMap<DeviceTag, Device>,
    /// Free drawings (lines, rectangles, texts).
    pub graphics: Vec<Shape>,
    /// Top-left corner of what was copied; a paste puts this corner at the pointer.
    pub anchor: Point,
    /// The device data above wins over the project's for the same tag: set for a macro, whose
    /// values were chosen when it was inserted. A copy within a project keeps the project's.
    pub own_devices: bool,
    /// The folder of the project it was copied in; a paste into another project takes the
    /// copied device data first.
    pub from: Option<std::path::PathBuf>,
}

impl From<wc_core::macros::Macro> for Clipboard {
    fn from(m: wc_core::macros::Macro) -> Self {
        Self {
            symbols: m.symbols,
            wires: m.wires,
            devices: m.devices,
            graphics: m.graphics,
            anchor: m.anchor,
            own_devices: true,
            from: None,
        }
    }
}

impl Clipboard {
    /// The copied group as a macro to save.
    pub fn to_macro(&self, name: &str, description: &str) -> wc_core::macros::Macro {
        wc_core::macros::Macro {
            name: name.trim().to_owned(),
            description: description.trim().to_owned(),
            symbols: self.symbols.clone(),
            wires: self
                .wires
                .iter()
                .cloned()
                .map(|mut w| {
                    // Numbers belong to a drawing, not to the reusable group.
                    w.number = None;
                    w
                })
                .collect(),
            graphics: self.graphics.clone(),
            devices: self.devices.clone(),
            anchor: self.anchor,
            placeholders: Vec::new(),
            value_sets: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty() && self.wires.is_empty() && self.graphics.is_empty()
    }

    /// How many items were copied, in words: "1 item", "3 items". Drawings count too.
    pub fn count(&self) -> String {
        plural(
            self.symbols.len() + self.wires.len() + self.graphics.len(),
            "item",
            "items",
        )
    }

    /// A plain-text line for the system clipboard: what was copied and the copied device tags.
    pub fn summary(&self) -> String {
        let tags: Vec<String> = self
            .symbols
            .iter()
            .filter_map(|s| s.tag.as_ref().map(ToString::to_string))
            .collect();
        let mut what = format!(
            "{}, {}",
            plural(self.symbols.len(), "symbol", "symbols"),
            plural(self.wires.len(), "wire", "wires")
        );
        if !self.graphics.is_empty() {
            what += &format!(", {}", plural(self.graphics.len(), "drawing", "drawings"));
        }
        format!("WiringCraft: {what} {}", tags.join(" ")).trim_end().to_owned()
    }
}

/// Move the items of `sel` on page `p` by `d`: symbols, the wires they carry along, drawings,
/// revision clouds and the revision table. Items not on the page are skipped.
pub(crate) fn move_items(p: &mut Page, sel: &[Selection], d: Point) {
    let (syms, wires) = ids(sel);
    let carried: BTreeSet<String> = carried_wires(p, &syms, &wires)
        .into_iter()
        .map(|w| w.id.clone())
        .collect();
    for s in &mut p.symbols {
        if syms.contains(s.id.as_str()) {
            s.at = s.at + d;
        }
    }
    for w in &mut p.wires {
        if !carried.contains(&w.id) {
            continue;
        }
        for v in &mut w.via {
            *v = *v + d;
        }
        for e in [&mut w.from, &mut w.to] {
            if let Endpoint::Point { at } = e {
                *at = *at + d;
            }
        }
    }
    for i in graphic_ids(sel) {
        if let Some(g) = p.graphics.get_mut(i) {
            *g = g.translate(d);
        }
    }
    for i in cloud_ids(sel) {
        if let Some(c) = p.clouds.get_mut(i) {
            c.min = c.min + d;
            c.max = c.max + d;
        }
    }
    if sel.contains(&Selection::RevisionTable)
        && let Some(at) = &mut p.revision_table
    {
        *at = *at + d;
    }
}

/// `n` with the word for one or for many.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn ids(sel: &[Selection]) -> (BTreeSet<&str>, BTreeSet<&str>) {
    let mut syms = BTreeSet::new();
    let mut wires = BTreeSet::new();
    for s in sel {
        match s {
            Selection::Symbol(id) => syms.insert(id.as_str()),
            Selection::Wire(id) => wires.insert(id.as_str()),
            Selection::Graphic(_) | Selection::Cloud(_) | Selection::RevisionTable => false,
        };
    }
    (syms, wires)
}

/// Point the graphics in `sel` at the same items after the page's graphics changed from `old`
/// to `new` (a shared session merged others' changes in, which can move an item to another
/// place in the list). An item is found by its content, repeats by their order (one to one) when
/// the list has as many copies as before; when copies came or went, only a copy still in its own
/// place stays selected. A selected item that is gone, or cannot be told apart from its copies,
/// is no longer selected.
/// Symbols and wires are left as they are.
pub fn remap_graphics(sel: &mut Vec<Selection>, old: &[Shape], new: &[Shape]) {
    remap_by_position(sel, old, new, |s| match s {
        Selection::Graphic(i) => Some(i),
        _ => None,
    });
}

/// [`remap_graphics`] for revision clouds: a selected cloud is followed to where a merge put
/// it, or let go when which one it is cannot be told.
pub fn remap_clouds(
    sel: &mut Vec<Selection>,
    old: &[wc_core::revision::RevisionCloud],
    new: &[wc_core::revision::RevisionCloud],
) {
    remap_by_position(sel, old, new, |s| match s {
        Selection::Cloud(i) => Some(i),
        _ => None,
    });
}

/// Follow selections that name an item by its position in a list (`index` gives the position,
/// or `None` for selections of other kinds) from the list `old` to `new`.
fn remap_by_position<T: PartialEq>(
    sel: &mut Vec<Selection>,
    old: &[T],
    new: &[T],
    index: impl Fn(&mut Selection) -> Option<&mut usize>,
) {
    if old == new {
        return;
    }
    sel.retain_mut(|s| {
        let Some(i) = index(s) else {
            return true;
        };
        let Some(item) = old.get(*i) else {
            return false;
        };
        let copies = |list: &[T]| list.iter().filter(|x| *x == item).count();
        if copies(old) != copies(new) {
            // Copies came or went: which one is the selected one is not known.
            return false;
        }
        // The how-many-th copy of this item it is, found again in the new list.
        let Some(before) = old.get(..*i) else {
            return false;
        };
        let nth = copies(before);
        match new.iter().enumerate().filter(|(_, x)| *x == item).nth(nth) {
            Some((j, _)) => {
                *i = j;
                true
            }
            None => false,
        }
    });
}

/// Selected free drawings a sync took off a page, to be selected again once they are back.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingGraphics {
    /// The page's id.
    pub page: String,
    /// The drawings waited for.
    pub items: Vec<Lost>,
    /// The selection after the last sync: one made since is the user's, and ends the wait.
    pub selection: Vec<Selection>,
}

/// A selected drawing a sync took off a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Lost {
    /// The drawing.
    pub shape: Shape,
    /// How many copies of it the page had without it.
    pub had: usize,
    /// How many of its copies were selected and taken off (a paste of two equal lines is two).
    pub selected: usize,
}

/// The drawings selected in `before` (positions in `old`) of which `new` has fewer copies.
pub fn lost_graphics(before: &[Selection], old: &[Shape], new: &[Shape]) -> Vec<Lost> {
    let copies = |list: &[Shape], item: &Shape| list.iter().filter(|x| *x == item).count();
    let mut lost: Vec<Lost> = Vec::new();
    for s in before {
        let Selection::Graphic(i) = s else { continue };
        let Some(item) = old.get(*i) else { continue };
        let (had, was) = (copies(new, item), copies(old, item));
        if had >= was {
            continue;
        }
        match lost.iter_mut().find(|l| l.shape == *item) {
            // No more of them than went.
            Some(l) => l.selected = (l.selected + 1).min(was - had),
            None => lost.push(Lost {
                shape: item.clone(),
                had,
                selected: 1,
            }),
        }
    }
    lost
}

/// Select again the drawings of `items` that are back on the page (`now` has more copies of one
/// than it had without it): the last copies, where a merged change puts them. They leave `items`.
pub fn restore_graphics(items: &mut Vec<Lost>, sel: &mut Vec<Selection>, now: &[Shape]) {
    items.retain(|l| {
        let at: Vec<usize> = now
            .iter()
            .enumerate()
            .filter(|(_, x)| **x == l.shape)
            .map(|(j, _)| j)
            .collect();
        let back = at.len().saturating_sub(l.had);
        if back == 0 {
            return true;
        }
        for &j in at.iter().rev().take(back.min(l.selected)) {
            let s = Selection::Graphic(j);
            if !sel.contains(&s) {
                sel.push(s);
            }
        }
        false
    });
}

fn cloud_ids(sel: &[Selection]) -> BTreeSet<usize> {
    sel.iter()
        .filter_map(|s| match s {
            Selection::Cloud(i) => Some(*i),
            _ => None,
        })
        .collect()
}

fn graphic_ids(sel: &[Selection]) -> BTreeSet<usize> {
    sel.iter()
        .filter_map(|s| match s {
            Selection::Graphic(i) => Some(*i),
            _ => None,
        })
        .collect()
}

/// Rough box of a text: the editor and the PDF use similar sans fonts, about 0.6 em per letter.
pub fn text_box(at: Point, height: f64, align: Align, text: &str) -> (Point, Point) {
    let w = 0.6 * height * text.chars().count().max(1) as f64;
    let x0 = match align {
        Align::Left => at.x,
        Align::Center => at.x - w / 2.0,
        Align::Right => at.x - w,
    };
    (Point::new(x0, at.y - height), Point::new(x0 + w, at.y))
}

/// Bounds of a free drawing, with the real extent of texts.
pub fn graphic_bounds(g: &Shape) -> (Point, Point) {
    match g {
        Shape::Text {
            at,
            text,
            height,
            align,
            angle,
        } => {
            let (a, b) = text_box(*at, *height, *align, text);
            if *angle == 0.0 || !angle.is_finite() {
                return (a, b);
            }
            // Turn the box's corners around the anchor (counter-clockwise on paper, y down).
            let (sin, cos) = angle.to_radians().sin_cos();
            let corners = [a, b, Point::new(a.x, b.y), Point::new(b.x, a.y)].map(|q| {
                let (dx, dy) = (q.x - at.x, q.y - at.y);
                Point::new(at.x + dx * cos + dy * sin, at.y - dx * sin + dy * cos)
            });
            wc_core::geom::bounds_of(&corners)
        }
        // Its lines, arrows and the real extent of its text.
        Shape::Dimension { .. } => {
            let corners: Vec<Point> = g
                .dimension_parts()
                .unwrap_or_default()
                .iter()
                .flat_map(|part| {
                    let (a, b) = graphic_bounds(part);
                    [a, b]
                })
                .collect();
            wc_core::geom::bounds_of(&corners)
        }
        // The drawn part of an arc, so a selection box around a quarter arc takes it.
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => wc_core::geom::bounds_of(&crate::canvas::arc_points(*center, *radius, *start, *end)),
        _ => g.bounds(),
    }
}

fn seg_dist(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0)
    };
    p.distance(Point::new(a.x + t * dx, a.y + t * dy))
}

/// Whether `at` lies inside a closed outline (even-odd rule).
fn inside_outline(at: Point, pts: &[Point]) -> bool {
    let n = pts.len();
    let mut odd = false;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + n - 1) % n]);
        if (a.y > at.y) != (b.y > at.y) && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
    }
    odd
}

/// Is `at` on the drawing (within `tol` mm of its lines, inside a filled shape or a text)?
pub fn graphic_hit(g: &Shape, at: Point, tol: f64) -> bool {
    let near_path = |pts: &[Point]| pts.windows(2).any(|ab| seg_dist(at, ab[0], ab[1]) <= tol);
    match g {
        Shape::Dimension { .. } => g
            .dimension_parts()
            .unwrap_or_default()
            .iter()
            .any(|part| graphic_hit(part, at, tol)),
        Shape::Line { a, b } => seg_dist(at, *a, *b) <= tol,
        Shape::Polyline { points, closed, filled } => {
            let mut pts = points.clone();
            if (*closed || *filled)
                && let Some(f) = points.first()
            {
                pts.push(*f);
            }
            near_path(&pts) || (*filled && inside_outline(at, points))
        }
        // A mask is hit inside it, as a filled polyline is.
        Shape::Mask { points, .. } => {
            let mut pts = points.clone();
            if let Some(f) = points.first() {
                pts.push(*f);
            }
            near_path(&pts) || inside_outline(at, points)
        }
        Shape::Rect { min, max } => near_path(&[*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y), *min]),
        // A picture is hit anywhere on it, as it covers its rectangle.
        Shape::Picture { min, max, .. } => {
            let (lo, hi) = (
                Point::new(min.x.min(max.x), min.y.min(max.y)),
                Point::new(min.x.max(max.x), min.y.max(max.y)),
            );
            at.x >= lo.x - tol && at.x <= hi.x + tol && at.y >= lo.y - tol && at.y <= hi.y + tol
        }
        Shape::Circle { center, radius, filled } => {
            let d = at.distance(*center);
            if *filled {
                d <= radius + tol
            } else {
                (d - radius).abs() <= tol
            }
        }
        // The same chords the canvas draws, so a click on the visible stroke picks it and the
        // open part of the arc does not.
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => near_path(&crate::canvas::arc_points(*center, *radius, *start, *end)),
        Shape::Text { .. } => {
            let (a, b) = graphic_bounds(g);
            at.x >= a.x - tol && at.x <= b.x + tol && at.y >= a.y - tol && at.y <= b.y + tol
        }
    }
}

fn pin_item(e: &Endpoint) -> Option<&str> {
    match e {
        Endpoint::Pin { item, .. } => Some(item),
        Endpoint::Point { .. } => None,
    }
}

/// Wires that move with a selection: the selected ones, and those with both ends on selected
/// symbols (so their bends follow the symbols).
fn carried_wires<'a>(page: &'a Page, syms: &BTreeSet<&str>, wires: &BTreeSet<&str>) -> Vec<&'a Wire> {
    page.wires
        .iter()
        .filter(|w| {
            wires.contains(w.id.as_str())
                || [&w.from, &w.to]
                    .iter()
                    .all(|e| pin_item(e).is_some_and(|i| syms.contains(i)))
        })
        .collect()
}

impl Open {
    /// Every symbol and wire on a page.
    pub fn select_all(&self, page: usize) -> Vec<Selection> {
        let Some(p) = self.project.pages.get(page) else {
            return Vec::new();
        };
        p.symbols
            .iter()
            .map(|s| Selection::Symbol(s.id.clone()))
            .chain(p.wires.iter().map(|w| Selection::Wire(w.id.clone())))
            .chain((0..p.graphics.len()).map(Selection::Graphic))
            .chain((0..p.clouds.len()).map(Selection::Cloud))
            .chain(p.revision_table.map(|_| Selection::RevisionTable))
            .collect()
    }

    /// Items lying completely inside the rectangle `a`–`b` (page mm).
    pub fn select_in(&self, page: usize, a: Point, b: Point) -> Vec<Selection> {
        let Some(p) = self.project.pages.get(page) else {
            return Vec::new();
        };
        let (lo, hi) = wc_core::geom::bounds_of(&[a, b]);
        let inside = |q: Point| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y;
        let mut out = Vec::new();
        for s in &p.symbols {
            if let Some((c, d)) = self.symbol_bounds(p, &s.id)
                && inside(c)
                && inside(d)
            {
                out.push(Selection::Symbol(s.id.clone()));
            }
        }
        for w in &p.wires {
            if let Some(pts) = self.wire_points(p, w)
                && pts.iter().all(|q| inside(*q))
            {
                out.push(Selection::Wire(w.id.clone()));
            }
        }
        for (i, g) in p.graphics.iter().enumerate() {
            let (c, d) = graphic_bounds(g);
            if inside(c) && inside(d) {
                out.push(Selection::Graphic(i));
            }
        }
        for (i, c) in p.clouds.iter().enumerate() {
            if inside(c.min) && inside(c.max) {
                out.push(Selection::Cloud(i));
            }
        }
        if let Some((a, b)) = self.revision_table_bounds(p)
            && inside(a)
            && inside(b)
        {
            out.push(Selection::RevisionTable);
        }
        out
    }

    /// The corners of a page's revision table, when it shows one.
    pub fn revision_table_bounds(&self, page: &Page) -> Option<(Point, Point)> {
        let at = page.revision_table?;
        let (w, h) = wc_core::revision::table_size(self.project.meta.revisions.len());
        Some((at, Point::new(at.x + w, at.y + h)))
    }

    /// Draw a revision cloud around the rectangle `a`-`b` on a page, tagged with the latest
    /// revision, as one undo step, and return its selection. Refused with the reason when the
    /// project has no revision yet, the area is empty or someone else has the page open.
    pub fn add_cloud(&mut self, page: usize, a: Point, b: Point) -> Result<Selection, String> {
        let id = self.project.pages.get(page).ok_or("No such page.")?.id.clone();
        if let Some(why) = self.held_reason(page) {
            return Err(why);
        }
        if self.project.latest_revision().is_none() {
            return Err("Add a revision first: File → Project properties, Revisions.".into());
        }
        if !RevisionCloud::new(a, b, "").is_valid() {
            return Err("A cloud needs an area: click two different corners.".into());
        }
        self.checkpoint();
        let i = self.project.add_cloud(&id, a, b, None).map_err(|e| e.to_string())?;
        Ok(Selection::Cloud(i))
    }

    /// Tag cloud `index` on a page with the revision `letter`, as one undo step. True when it
    /// changed.
    pub fn set_cloud_revision(&mut self, page: usize, index: usize, letter: &str) -> bool {
        let Some(letter) = self.project.revision(letter).map(|r| r.letter.clone()) else {
            return false;
        };
        let same = self
            .project
            .pages
            .get(page)
            .and_then(|p| p.clouds.get(index))
            .is_none_or(|c| c.revision == letter);
        if same || self.held_reason(page).is_some() {
            return false;
        }
        self.checkpoint();
        if let Some(c) = self.project.pages.get_mut(page).and_then(|p| p.clouds.get_mut(index)) {
            c.revision = letter;
        }
        true
    }

    /// Show the page's revision table with its top-left corner at `at` (moving it when it is
    /// there already), as one undo step, and return its selection.
    pub fn place_revision_table(&mut self, page: usize, at: Point) -> Result<Selection, String> {
        let id = self.project.pages.get(page).ok_or("No such page.")?.id.clone();
        if let Some(why) = self.held_reason(page) {
            return Err(why);
        }
        if self.project.pages[page].revision_table != Some(at) {
            self.checkpoint();
            self.project
                .set_revision_table(&id, Some(at))
                .map_err(|e| e.to_string())?;
        }
        Ok(Selection::RevisionTable)
    }

    /// Add a free drawing to a page and return its selection. Refused (None) on a page someone else has open in a shared session.
    pub fn add_graphic(&mut self, page: usize, g: Shape) -> Option<Selection> {
        self.project.pages.get(page)?;
        if self.held_reason(page).is_some() {
            return None;
        }
        self.checkpoint();
        let p = self.project.pages.get_mut(page)?;
        p.graphics.push(g);
        Some(Selection::Graphic(p.graphics.len() - 1))
    }

    /// Change a text's content and height. An empty text is refused.
    pub fn set_text(&mut self, page: usize, index: usize, new_text: &str, new_height: f64) -> bool {
        let Some(Shape::Text { text, height, .. }) = self.project.pages.get(page).and_then(|p| p.graphics.get(index))
        else {
            return false;
        };
        let h = new_height.clamp(0.5, 50.0);
        if new_text.is_empty() || (text == new_text && *height == h) {
            return false;
        }
        self.checkpoint();
        if let Some(Shape::Text { text, height, .. }) =
            self.project.pages.get_mut(page).and_then(|p| p.graphics.get_mut(index))
        {
            *text = new_text.to_owned();
            *height = h;
        }
        true
    }

    /// Replace free drawing `index` on `page` with `new`, a shape of the same kind with other
    /// values (a circle's centre and radius, an arc's radius and angles, a polyline closed or
    /// open, a picture's box), as one undo step: `Ok(true)`. `Ok(false)` when nothing changes.
    /// Refused with the reason for another kind, a value that is not a number, a radius that is
    /// not above zero, an arc with no sweep, a polyline closed with fewer than three points, or
    /// a picture side changed to under [`crate::canvas::PICTURE_MIN_SIDE`]. An arc angle
    /// that is changed is kept between 0 and 360 degrees (one left as it was is kept as stored);
    /// an opened polyline is no longer filled (only a closed one can be).
    pub fn set_shape(&mut self, page: usize, index: usize, new: Shape) -> Result<bool, &'static str> {
        let new = self.shape_checked(page, index, new)?;
        if self.project.pages.get(page).and_then(|p| p.graphics.get(index)) == Some(&new) {
            return Ok(false);
        }
        self.checkpoint();
        if let Some(g) = self.project.pages.get_mut(page).and_then(|p| p.graphics.get_mut(index)) {
            *g = new;
        }
        Ok(true)
    }

    /// `new` as [`Self::set_shape`] would store it in place of free drawing `index` on `page`
    /// (arc angles that changed kept within a turn, an opened polyline unfilled), or the reason
    /// it would refuse it. Nothing is changed.
    pub fn shape_checked(&self, page: usize, index: usize, new: Shape) -> Result<Shape, &'static str> {
        let Some(old) = self.project.pages.get(page).and_then(|p| p.graphics.get(index)) else {
            return Err("The drawing is no longer there.");
        };
        if std::mem::discriminant(old) != std::mem::discriminant(&new) {
            return Err("The drawing is no longer of this kind.");
        }
        let mut new = new;
        match (&mut new, old) {
            (Shape::Circle { center, radius, .. }, _) => {
                if !(center.x.is_finite() && center.y.is_finite() && radius.is_finite()) {
                    return Err("Enter a number.");
                }
                if *radius <= 0.0 {
                    return Err("The radius must be above zero.");
                }
            }
            (
                Shape::Arc {
                    center,
                    radius,
                    start,
                    end,
                },
                old,
            ) => {
                if ![center.x, center.y, *radius, *start, *end]
                    .iter()
                    .all(|v| v.is_finite())
                {
                    return Err("Enter a number.");
                }
                if *radius <= 0.0 {
                    return Err("The radius must be above zero.");
                }
                let Shape::Arc {
                    start: old_start,
                    end: old_end,
                    ..
                } = *old
                else {
                    return Err("The drawing is no longer of this kind.");
                };
                // Within a full turn; a remainder rounded up to 360 is 0 (as -1e-14 is).
                let turn = |a: f64| {
                    let a = a.rem_euclid(360.0);
                    if a >= 360.0 { 0.0 } else { a }
                };
                let moved = (*start != old_start, *end != old_end);
                if moved.0 {
                    *start = turn(*start);
                }
                if moved.1 {
                    *end = turn(*end);
                }
                // Equal angles are refused, and so is a sweep as the canvas draws it that
                // rounds to nothing (360° to 0°, 370.1° to 10.1°). Angles a whole turn apart
                // are not alike for that: 720° to 0° draws a full turn, as 720° to 100° draws.
                let drawn = crate::canvas::arc_sweep(*start, *end);
                if (moved.0 || moved.1) && (*start == *end || drawn.abs() <= 1e-9) {
                    return Err("The start and end angles must differ.");
                }
            }
            (Shape::Picture { min, max, .. }, old) => {
                if ![min.x, min.y, max.x, max.y].iter().all(|v| v.is_finite()) {
                    return Err("Enter a number.");
                }
                // A side that changes is kept at 1 mm or more, as the canvas corner keeps it;
                // one left as it was (a tiny imported picture) stays.
                let side = |a: f64, b: f64| (b - a).abs();
                let Shape::Picture { min: m0, max: m1, .. } = old else {
                    return Err("The drawing is no longer of this kind.");
                };
                let (w, h) = (side(min.x, max.x), side(min.y, max.y));
                let (w0, h0) = (side(m0.x, m1.x), side(m0.y, m1.y));
                // A side that differs from the stored one only by rounding (moving a tiny
                // picture far adds and takes off its position) is unchanged.
                let changed = |now: f64, before: f64| (now - before).abs() > 1e-9;
                if (changed(w, w0) && w < crate::canvas::PICTURE_MIN_SIDE - 1e-9)
                    || (changed(h, h0) && h < crate::canvas::PICTURE_MIN_SIDE - 1e-9)
                {
                    return Err("A picture side must be 1 mm or more.");
                }
            }
            (Shape::Polyline { points, closed, filled }, _) => {
                if *closed && points.len() < 3 {
                    return Err("A polyline needs three points or more to close.");
                }
                if !*closed {
                    *filled = false;
                }
            }
            _ => {}
        }
        Ok(new)
    }

    /// Move the selection by `d`. The caller takes the undo checkpoint (once per drag).
    pub fn move_by(&mut self, page: usize, sel: &[Selection], d: Point) {
        let Some(p) = self.project.pages.get_mut(page) else {
            return;
        };
        move_items(p, sel, d);
        self.edited();
    }

    /// Delete several items in one undo step. Wires on deleted symbols go too.
    pub fn delete_many(&mut self, page: usize, sel: &[Selection]) {
        if sel.is_empty() {
            return;
        }
        self.checkpoint();
        let (syms, wires) = ids(sel);
        let Some(p) = self.project.pages.get_mut(page) else {
            return;
        };
        let syms: Vec<&str> = syms.into_iter().collect();
        let wires: Vec<&str> = wires.into_iter().collect();
        p.remove_symbols_and_wires(&syms, &wires);
        let gone = graphic_ids(sel);
        let mut i = 0;
        p.graphics.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        let gone = cloud_ids(sel);
        let mut i = 0;
        p.clouds.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        if sel.contains(&Selection::RevisionTable) {
            p.revision_table = None;
        }
    }

    /// Rotate the selected symbols 90° each, in one undo step.
    pub fn rotate_many(&mut self, page: usize, sel: &[Selection]) {
        self.change_symbols(page, sel, |s| {
            s.rotation = match s.rotation {
                Rotation::R0 => Rotation::R90,
                Rotation::R90 => Rotation::R180,
                Rotation::R180 => Rotation::R270,
                Rotation::R270 => Rotation::R0,
            };
        });
    }

    /// Turn device `item` of panel layout `panel` a quarter clockwise, in one undo step.
    /// Returns false, with no undo step, when it is not a device or would not fit turned.
    pub fn rotate_panel_device(&mut self, panel: usize, item: usize) -> bool {
        let Some(mut turned) = self.project.panels.get(panel).cloned() else {
            return false;
        };
        if !turned.rotate_device(item) {
            return false;
        }
        self.checkpoint();
        if let Some(p) = self.project.panels.get_mut(panel) {
            *p = turned;
        }
        true
    }

    /// Put device `tag` on panel layout `panel`, in one undo step: on the first DIN rail with
    /// room, else at the top-left free spot, inside the plate. Returns its index in the panel's
    /// items, or a plain message, with no undo step, when its part has no size or it does not
    /// fit anywhere.
    pub fn place_panel_device(&mut self, panel: usize, tag: &DeviceTag) -> Result<usize, String> {
        use wc_core::panel::{PanelItem, part_size};
        let Some(mut placed) = self.project.panels.get(panel).cloned() else {
            return Err("That panel layout is gone.".into());
        };
        let size = self
            .project
            .devices
            .get(tag)
            .and_then(|d| d.part.as_ref())
            .and_then(|id| self.parts.get(id))
            .and_then(part_size)
            .ok_or_else(|| format!("{tag} has no size: give its part a Width and Height first."))?;
        let at = free_spot(&placed, size)
            .ok_or_else(|| format!("{tag} ({} x {} mm) does not fit anywhere on the plate.", size.0, size.1))?;
        placed.place_device(tag.clone(), at, size, Rotation::R0)?;
        let index = placed
            .items
            .iter()
            .position(|i| matches!(i, PanelItem::Device { tag: t, .. } if t == tag))
            .ok_or("The device did not land on the plate.")?;
        self.checkpoint();
        if let Some(p) = self.project.panels.get_mut(panel) {
            *p = placed;
        }
        Ok(index)
    }

    /// Take item `item` (a device, DIN rail or wire duct) off panel layout `panel`, in one undo
    /// step. Returns false, with no undo step, when there is no such item.
    pub fn delete_panel_item(&mut self, panel: usize, item: usize) -> bool {
        if self.project.panels.get(panel).is_none_or(|p| item >= p.items.len()) {
            return false;
        }
        self.checkpoint();
        if let Some(p) = self.project.panels.get_mut(panel) {
            p.items.remove(item);
        }
        true
    }

    /// Mirror the selected symbols left to right, in one undo step.
    pub fn mirror_many(&mut self, page: usize, sel: &[Selection]) {
        self.change_symbols(page, sel, |s| s.mirror = !s.mirror);
    }

    fn change_symbols(&mut self, page: usize, sel: &[Selection], f: impl Fn(&mut PlacedSymbol)) {
        let (syms, _) = ids(sel);
        if syms.is_empty() {
            return;
        }
        self.checkpoint();
        if let Some(p) = self.project.pages.get_mut(page) {
            p.symbols
                .iter_mut()
                .filter(|s| syms.contains(s.id.as_str()))
                .for_each(f);
        }
    }

    /// Copy the selection. A selected wire whose end sits on a symbol that is not copied keeps
    /// that end as a free point, so the copy looks the same.
    pub fn copy(&self, page: usize, sel: &[Selection]) -> Clipboard {
        let (syms, wires) = ids(sel);
        let Some(p) = self.project.pages.get(page) else {
            return Clipboard::default();
        };
        let symbols: Vec<PlacedSymbol> = p
            .symbols
            .iter()
            .filter(|s| syms.contains(s.id.as_str()))
            .cloned()
            .collect();
        // Ends are checked against the symbols copied: a selected id no longer on the page
        // (a stale selection) copies nothing a wire could stay on.
        let copied: BTreeSet<&str> = symbols.iter().map(|s| s.id.as_str()).collect();
        let mut out_wires = Vec::new();
        // A wire whose end on a symbol left out has no position (the symbol or pin is missing)
        // is left out too: it would still end on that symbol, and it is not drawn anyway.
        'wires: for w in carried_wires(p, &syms, &wires) {
            let mut w = w.clone();
            for e in [&mut w.from, &mut w.to] {
                if pin_item(e).is_some_and(|i| !copied.contains(i)) {
                    match self.end_pos(p, e) {
                        Some(at) => *e = Endpoint::Point { at },
                        None => continue 'wires,
                    }
                }
            }
            out_wires.push(w);
        }
        let devices = symbols
            .iter()
            .filter_map(|s| s.tag.as_ref())
            .filter_map(|t| self.project.devices.get(t).map(|d| (t.clone(), d.clone())))
            .collect();
        let mut pts: Vec<Point> = symbols
            .iter()
            .filter_map(|s| self.symbol_bounds(p, &s.id).map(|(a, _)| a))
            .collect();
        for w in &out_wires {
            pts.extend(self.wire_points(p, w).unwrap_or_default());
        }
        let graphics: Vec<Shape> = graphic_ids(sel)
            .into_iter()
            .filter_map(|i| p.graphics.get(i).cloned())
            .collect();
        for g in &graphics {
            let (a, b) = graphic_bounds(g);
            pts.push(a);
            pts.push(b);
        }
        let anchor = if pts.is_empty() {
            Point::new(0.0, 0.0)
        } else {
            wc_core::geom::bounds_of(&pts).0
        };
        Clipboard {
            symbols,
            wires: out_wires,
            devices,
            graphics,
            anchor,
            own_devices: false,
            from: Some(self.dir.clone()),
        }
    }

    /// Paste so the clipboard's anchor lands on `at`. Pasted symbols get fresh ids and the next
    /// free device tags (one new device per copied device). Returns the pasted items, or why
    /// nothing was pasted when a symbol it needs can't be loaded (nothing is added then).
    pub fn paste(&mut self, page: usize, clip: &Clipboard, at: Point) -> Result<Vec<Selection>, String> {
        if clip.is_empty() || self.project.pages.get(page).is_none() || self.held_reason(page).is_some() {
            return Ok(Vec::new());
        }
        if (!clip.symbols.is_empty() || !clip.wires.is_empty())
            && let Some(why) = self.graphic_reason(page, "Symbols and wires")
        {
            return Err(why);
        }
        // Every symbol it uses, checked against its pin (a loaded copy may be another version);
        // those copied from another project are taken from the library when possible.
        let ids: std::collections::BTreeSet<&str> = clip.symbols.iter().map(|s| s.symbol.as_str()).collect();
        // What the symbols change (pins, loaded symbols, terminal tracking) goes back when a
        // part then refuses the paste.
        let (project, symbols, library, terminals) = (
            self.project.clone(),
            self.symbols.clone(),
            self.library.clone(),
            self.terminals_before.clone(),
        );
        let symbol_copies = self.take_symbols(ids)?;
        use wc_core::placement::{DeviceData, OutOfTags};
        // The copied data first for a macro or a copy from another project; within one project
        // the project's own, which may have changed since the copy.
        let data = if clip.own_devices || clip.from.as_deref() != Some(self.dir.as_path()) {
            DeviceData::GroupFirst
        } else {
            DeviceData::ProjectFirst
        };
        // The parts the copied devices name come along then, all or none, as `macro place`
        // takes them (#1855); Undo takes their pins back.
        let parts = match data {
            DeviceData::GroupFirst => {
                self.parts_to_take(self.group_devices(&clip.symbols, &clip.wires, &clip.devices, true))
            }
            DeviceData::ProjectFirst | DeviceData::GroupOnly => Ok(Vec::new()),
        };
        let lock = self.project.lock.clone();
        let (taken, r) = match parts {
            Ok(parts) => self.take_parts(parts.iter().map(String::as_str)),
            Err(e) => (Default::default(), Err(e)),
        };
        // A refused paste takes back the symbol copies too (#1861).
        let taken = taken.and_copies(symbol_copies);
        if let Err(e) = r {
            let r = self.give_back(taken, lock, Err(e));
            self.project = project;
            self.symbols = symbols;
            self.library = library;
            self.terminals_before = terminals;
            self.touch();
            return r;
        }
        let group = wc_core::placement::Group {
            symbols: &clip.symbols,
            wires: &clip.wires,
            graphics: &clip.graphics,
            devices: &clip.devices,
            anchor: clip.anchor,
        };
        self.checkpoint_with_lock(lock.clone());
        // A device for which no tag is left is pasted without one.
        let placed = match wc_core::placement::place(&mut self.project, page, group, at, data, OutOfTags::Untagged) {
            Ok(placed) => placed,
            Err(e) => {
                // Nothing is pasted: the undo step goes, and so do the pins, loaded symbols and
                // copies taken for it (#1861).
                let r = self.give_back(taken, lock, Err(e.to_string()));
                self.forget_last_change();
                self.project = project;
                self.symbols = symbols;
                self.library = library;
                self.terminals_before = terminals;
                self.touch();
                return r;
            }
        };
        let out = (placed.symbols.into_iter().map(Selection::Symbol))
            .chain(placed.wires.into_iter().map(Selection::Wire))
            .chain(placed.graphics.into_iter().map(Selection::Graphic))
            .collect();
        Ok(out)
    }
}

/// Where an upright `size` device goes on `panel` without covering another device: the first
/// free place along the DIN rails (top to bottom), centred on the rail, else the top-left free
/// spot clear of devices and ducts. None when it fits nowhere on the plate.
fn free_spot(panel: &wc_core::panel::Panel, size: (f64, f64)) -> Option<Point> {
    use wc_core::panel::{GAP, PanelItem};
    let (w, h) = size;
    let eps = 1e-9;
    let inside = |x: f64, y: f64| x >= -eps && y >= -eps && x + w <= panel.width + eps && y + h <= panel.height + eps;
    let covering = |blocks: &[(Point, Point)], x: f64, y: f64, gap: f64| {
        blocks
            .iter()
            .filter(|(min, max)| min.x < x + w && max.x > x && min.y < y + h && max.y > y)
            .map(|(_, max)| max.x + gap)
            .reduce(f64::max)
    };
    // Devices and ducts: nothing is placed over either (#937).
    let mut blocks: Vec<(Point, Point)> = panel.items.iter().filter_map(PanelItem::device_bounds).collect();
    blocks.extend(panel.items.iter().filter_map(|i| match i {
        PanelItem::Duct { min, max } => Some((*min, *max)),
        _ => None,
    }));
    let mut rails: Vec<(Point, f64)> = panel
        .items
        .iter()
        .filter_map(|i| match i {
            PanelItem::Rail { at, length } => Some((*at, *length)),
            _ => None,
        })
        .collect();
    rails.sort_by(|a, b| a.0.y.total_cmp(&b.0.y).then(a.0.x.total_cmp(&b.0.x)));
    // On a rail, a GAP clear of other devices and ducts when there is room, else flush.
    let on_rail = |gap: f64| {
        rails.iter().find_map(|(at, length)| {
            let top = at.y - h / 2.0;
            let mut x = at.x;
            // Past every device and duct this outline would cover; each step moves right, so it ends.
            while let Some(past) = covering(&blocks, x, top, gap) {
                x = past;
            }
            (x + w <= at.x + length + eps && inside(x, top)).then(|| Point::new(x, top))
        })
    };
    if let Some(p) = on_rail(GAP).or_else(|| on_rail(0.0)) {
        return Some(p);
    }
    // Off the rails: the highest, then leftmost, corner next to a device or duct that is free,
    // a GAP clear of it when there is room, else flush against it.
    let corner = |gap: f64| {
        let mut xs: Vec<f64> = std::iter::once(0.0)
            .chain(blocks.iter().map(|(_, max)| max.x + gap))
            .collect();
        let mut ys: Vec<f64> = std::iter::once(0.0)
            .chain(blocks.iter().map(|(_, max)| max.y + gap))
            .collect();
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        ys.iter()
            .flat_map(|y| xs.iter().map(move |x| Point::new(*x, *y)))
            .find(|p| inside(p.x, p.y) && covering(&blocks, p.x, p.y, gap).is_none())
    };
    corner(GAP).or_else(|| corner(0.0))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_rail_spot_under_a_duct_is_passed_over() {
        use wc_core::panel::{GAP, Panel, PanelItem};
        let mut p = Panel::new("panel1", "Main", 200.0, 100.0);
        p.items.push(PanelItem::Rail {
            at: Point::new(0.0, 50.0),
            length: 200.0,
        });
        // Unobstructed: at the rail's start, centred on it.
        assert_eq!(free_spot(&p, (45.0, 80.0)), Some(Point::new(0.0, 10.0)));
        // A duct over the rail's start: the device goes on the rail past it, not into it.
        p.items.push(PanelItem::Duct {
            min: Point::new(0.0, 0.0),
            max: Point::new(60.0, 100.0),
        });
        assert_eq!(free_spot(&p, (45.0, 80.0)), Some(Point::new(60.0 + GAP, 10.0)));
    }

    #[test]
    fn a_device_that_only_fits_flush_against_a_duct_is_placed_there() {
        use wc_core::panel::{GAP, Panel, PanelItem};
        let mut p = Panel::new("panel1", "Main", 100.0, 100.0);
        p.items.push(PanelItem::Duct {
            min: Point::new(0.0, 0.0),
            max: Point::new(55.0, 100.0),
        });
        // 45 mm wide fits only flush in the 45 mm left beside the duct, with no gap.
        assert_eq!(free_spot(&p, (45.0, 80.0)), Some(Point::new(55.0, 0.0)));
        // With room to spare it still keeps the gap.
        assert_eq!(free_spot(&p, (40.0, 80.0)), Some(Point::new(55.0 + GAP, 0.0)));
    }

    #[test]
    fn a_device_that_only_fits_flush_against_a_duct_stays_on_the_rail() {
        use wc_core::panel::{GAP, Panel, PanelItem};
        let mut p = Panel::new("panel1", "Main", 100.0, 100.0);
        p.items.push(PanelItem::Rail {
            at: Point::new(0.0, 50.0),
            length: 100.0,
        });
        p.items.push(PanelItem::Duct {
            min: Point::new(0.0, 0.0),
            max: Point::new(55.0, 100.0),
        });
        // A gap would run it past the rail's end: flush on the rail, not off it.
        assert_eq!(free_spot(&p, (45.0, 80.0)), Some(Point::new(55.0, 10.0)));
        // With room to spare it keeps the gap on the rail.
        assert_eq!(free_spot(&p, (40.0, 80.0)), Some(Point::new(55.0 + GAP, 10.0)));
    }

    #[test]
    fn one_device_is_placed_on_the_plate_from_the_list_in_one_undo_step() {
        use wc_core::panel::{Panel, PanelItem};
        let (_tmp, mut o) = crate::state::tests::project();
        let sized = |w: &str, h: &str| wc_core::Part {
            properties: [("Width".to_owned(), w.to_owned()), ("Height".to_owned(), h.to_owned())].into(),
            ..Default::default()
        };
        o.parts.insert("p.k".into(), sized("45", "80"));
        o.parts.insert("p.big".into(), sized("900", "80"));
        o.parts.insert("p.none".into(), wc_core::Part::default());
        let tag = |s: &str| DeviceTag::parse(s).unwrap();
        for (t, part) in [("-K1", "p.k"), ("-K2", "p.big"), ("-K3", "p.none")] {
            let d = Device {
                part: Some(part.into()),
                ..Default::default()
            };
            o.project.devices.insert(tag(t), d);
        }
        o.project.panels.push(Panel::with_rails("panel1", "Main", 600.0, 400.0));
        o.project.panels.push(Panel::new("panel2", "Bare", 300.0, 200.0));
        let mark = o.undo_mark();

        let i = o.place_panel_device(0, &tag("-K1")).unwrap();
        assert_eq!(o.undo_mark(), mark + 1, "one undo step");
        let p = &o.project.panels[0];
        let (min, max) = p.items[i].device_bounds().unwrap();
        assert!(
            min.x >= 0.0 && min.y >= 0.0 && max.x <= p.width && max.y <= p.height,
            "on the plate"
        );
        let rail = p.items.iter().find_map(|i| match i {
            PanelItem::Rail { at, .. } => Some(*at),
            _ => None,
        });
        assert_eq!(
            Some((min.x, (min.y + max.y) / 2.0)),
            rail.map(|r| (r.x, r.y)),
            "on the first rail"
        );
        // A second one goes beside it, not on top of it.
        o.project
            .devices
            .insert(tag("-K4"), o.project.devices[&tag("-K1")].clone());
        let j = o.place_panel_device(0, &tag("-K4")).unwrap();
        let (min2, _) = o.project.panels[0].items[j].device_bounds().unwrap();
        assert!(min2.x >= max.x, "beside the first");
        assert!(o.undo());
        assert!(o.undo());
        assert!(o.project.panels[0].device_tags().is_empty(), "Undo takes it off again");

        // Without rails: the top-left corner.
        let i = o.place_panel_device(1, &tag("-K1")).unwrap();
        assert_eq!(
            o.project.panels[1].items[i].device_bounds().map(|b| b.0),
            Some(Point::new(0.0, 0.0))
        );

        // Too big, or no size: a message and no change.
        let (before, mark) = (o.project.clone(), o.undo_mark());
        assert!(
            o.place_panel_device(0, &tag("-K2"))
                .unwrap_err()
                .contains("does not fit")
        );
        assert!(o.place_panel_device(0, &tag("-K3")).unwrap_err().contains("no size"));
        assert_eq!(o.project, before);
        assert_eq!(o.undo_mark(), mark);
    }

    #[test]
    fn a_drawing_taken_off_is_selected_again_where_it_comes_back() {
        let l = |x: f64| Shape::Line {
            a: Point::new(x, 0.0),
            b: Point::new(x, 5.0),
        };
        // Two copies of a line; the pasted second one is selected, and a sync takes it off.
        let old = vec![l(1.0), l(2.0), l(1.0)];
        let new = vec![l(1.0), l(2.0)];
        let mut items = lost_graphics(&[Selection::Graphic(2), Selection::Graphic(1)], &old, &new);
        let one = Lost {
            shape: l(1.0),
            had: 1,
            selected: 1,
        };
        assert_eq!(items, vec![one], "only what went is waited for");
        // Not back yet: nothing is selected for it.
        let mut sel = Vec::new();
        restore_graphics(&mut items, &mut sel, &new);
        assert!(sel.is_empty());
        assert_eq!(items.len(), 1);
        // Back, after a line someone else added: the last copy is the pasted one.
        let now = vec![l(1.0), l(2.0), l(3.0), l(1.0)];
        restore_graphics(&mut items, &mut sel, &now);
        assert_eq!(sel, vec![Selection::Graphic(3)]);
        assert!(items.is_empty());
    }

    #[test]
    fn two_equal_drawings_taken_off_are_both_selected_again() {
        let l = |x: f64| Shape::Line {
            a: Point::new(x, 0.0),
            b: Point::new(x, 5.0),
        };
        // A copy was there before; a paste of two more, both selected, goes.
        let old = vec![l(1.0), l(2.0), l(1.0), l(1.0)];
        let new = vec![l(1.0), l(2.0)];
        let mut items = lost_graphics(&[Selection::Graphic(2), Selection::Graphic(3)], &old, &new);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].had, items[0].selected), (1, 2));
        let mut sel = Vec::new();
        let now = vec![l(1.0), l(2.0), l(1.0), l(1.0)];
        restore_graphics(&mut items, &mut sel, &now);
        assert_eq!(
            sel,
            vec![Selection::Graphic(3), Selection::Graphic(2)],
            "not the copy that stayed"
        );
        assert!(items.is_empty());
    }

    #[test]
    fn a_graphic_selection_follows_its_item_when_the_list_is_merged() {
        let l = |x: f64| Shape::Line {
            a: Point::new(x, 0.0),
            b: Point::new(x, 5.0),
        };
        let mut sel = vec![
            Selection::Graphic(0),
            Selection::Symbol("s1".into()),
            Selection::Graphic(2),
            Selection::Graphic(3),
        ];
        // Item 0 moved to the end, item 1 dropped, a second copy of item 2 came in: which of
        // the two is the selected one cannot be told, so neither is selected.
        let old = [l(1.0), l(2.0), l(3.0), l(4.0)];
        let new = [l(3.0), l(3.0), l(4.0), l(1.0)];
        remap_graphics(&mut sel, &old, &new);
        assert_eq!(
            sel,
            vec![
                Selection::Graphic(3),
                Selection::Symbol("s1".into()),
                Selection::Graphic(2)
            ]
        );
        // A selected item that is gone is dropped.
        let mut sel = vec![Selection::Graphic(1)];
        remap_graphics(&mut sel, &old, &new);
        assert!(sel.is_empty());
        // Of two copies one changed: which copy is left is not known, so neither selection
        // stays, and the changed one is not handed to the other copy.
        let (a, b, c) = (l(1.0), l(2.0), l(3.0));
        let (old, new) = ([a.clone(), b.clone(), a.clone()], [c.clone(), b.clone(), a.clone()]);
        let mut sel = vec![Selection::Graphic(2)];
        remap_graphics(&mut sel, &old, &new);
        assert!(sel.is_empty());
        let mut sel = vec![Selection::Graphic(0)];
        remap_graphics(&mut sel, &old, &new);
        assert!(sel.is_empty());
        // A copy came back in front of the selected one: an equal copy in its old place is
        // not taken for it.
        let (d, e) = (l(4.0), l(5.0));
        let before = [b.clone(), a.clone(), d.clone()];
        let after = [b.clone(), a.clone(), c.clone(), a.clone(), d.clone(), e.clone()];
        let mut sel = vec![Selection::Graphic(1)];
        remap_graphics(&mut sel, &before, &after);
        assert!(sel.is_empty());
        // Repeats that all moved keep their order.
        let new = [b.clone(), a.clone(), a.clone()];
        let mut sel = vec![Selection::Graphic(0), Selection::Graphic(2)];
        remap_graphics(&mut sel, &old, &new);
        assert_eq!(sel, vec![Selection::Graphic(1), Selection::Graphic(2)]);
        // Both copies selected and moved behind another item: each lands on its own copy.
        let (old, new) = ([a.clone(), a.clone(), b.clone()], [b.clone(), a.clone(), a.clone()]);
        let mut sel = vec![Selection::Graphic(0), Selection::Graphic(1)];
        remap_graphics(&mut sel, &old, &new);
        assert_eq!(sel, vec![Selection::Graphic(1), Selection::Graphic(2)]);
    }
    use crate::state::tests::project;

    #[test]
    fn a_click_inside_a_filled_outline_hits_it() {
        let sq = |filled| Shape::Polyline {
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 20.0),
                Point::new(0.0, 20.0),
            ],
            closed: true,
            filled,
        };
        assert!(graphic_hit(&sq(true), Point::new(10.0, 10.0), 1.0), "inside a fill");
        assert!(
            !graphic_hit(&sq(false), Point::new(10.0, 10.0), 1.0),
            "inside an outline only"
        );
        assert!(!graphic_hit(&sq(true), Point::new(30.0, 10.0), 1.0), "outside");
        assert!(graphic_hit(&sq(true), Point::new(20.5, 10.0), 1.0), "near the edge");
    }

    /// A mask is hit inside it and near its closing edge (#2062 review).
    #[test]
    fn a_click_inside_a_mask_hits_it() {
        let mask = Shape::Mask {
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 20.0),
                Point::new(0.0, 20.0),
            ],
            over: false,
        };
        assert!(graphic_hit(&mask, Point::new(10.0, 10.0), 1.0), "inside");
        assert!(!graphic_hit(&mask, Point::new(30.0, 10.0), 1.0), "outside");
        assert!(graphic_hit(&mask, Point::new(-0.5, 10.0), 1.0), "near the closing edge");
    }

    /// A placed picture (#2091) is hit anywhere on it, and is moved and deleted like the other
    /// drawings.
    #[test]
    fn a_placed_picture_is_hit_moved_and_deleted() {
        let pic = Shape::Picture {
            min: Point::new(10.0, 10.0),
            max: Point::new(50.0, 40.0),
            file: "pictures/photo.png".into(),
        };
        assert!(graphic_hit(&pic, Point::new(30.0, 25.0), 1.0), "inside");
        assert!(graphic_hit(&pic, Point::new(9.5, 25.0), 1.0), "near its edge");
        assert!(!graphic_hit(&pic, Point::new(60.0, 25.0), 1.0), "outside");
        let (_tmp, mut o) = project();
        let page = o.project.pages.iter().position(|p| p.id == "p0002").unwrap();
        let sel = o.add_graphic(page, pic).unwrap();
        o.move_by(page, std::slice::from_ref(&sel), Point::new(5.0, -5.0));
        assert_eq!(
            o.project.pages[page].graphics.last(),
            Some(&Shape::Picture {
                min: Point::new(15.0, 5.0),
                max: Point::new(55.0, 35.0),
                file: "pictures/photo.png".into(),
            })
        );
        let n = o.project.pages[page].graphics.len();
        o.delete_many(page, &[sel]);
        assert_eq!(o.project.pages[page].graphics.len(), n - 1);
    }

    fn setup() -> (tempfile::TempDir, Open, usize, String, String) {
        let (tmp, mut o) = project();
        let page = o.project.pages.iter().position(|p| p.id == "p0002").unwrap();
        let a = o.place(page, "wc.coil", Point::new(50.0, 50.0)).unwrap();
        let b = o.place(page, "wc.coil", Point::new(90.0, 50.0)).unwrap();
        o.add_wire(
            page,
            Endpoint::Pin {
                item: a.clone(),
                pin: "A2".into(),
            },
            Endpoint::Pin {
                item: b.clone(),
                pin: "A2".into(),
            },
            vec![Point::new(50.0, 70.0), Point::new(90.0, 70.0)],
        );
        (tmp, o, page, a, b)
    }

    #[test]
    fn box_select_moves_symbols_with_their_wire_bends() {
        let (_tmp, mut o, page, a, b) = setup();
        let all = o.select_in(page, Point::new(0.0, 0.0), Point::new(200.0, 200.0));
        assert_eq!(all.len(), 3);
        let only_a = o.select_in(page, Point::new(30.0, 30.0), Point::new(70.0, 65.0));
        assert_eq!(only_a, vec![Selection::Symbol(a.clone())]);
        let sel = vec![Selection::Symbol(a.clone()), Selection::Symbol(b)];
        o.checkpoint();
        o.move_by(page, &sel, Point::new(10.0, 5.0));
        let p = &o.project.pages[page];
        assert_eq!(p.symbol(&a).unwrap().at, Point::new(60.0, 55.0));
        assert_eq!(p.wires[0].via[0], Point::new(60.0, 75.0));
    }

    #[test]
    fn a_pasted_cable_core_runs_in_the_pasted_cable() {
        let (_tmp, mut o, page, a, _b) = setup();
        // The first symbol stands for the cable; the wire is one of its cores.
        let cable = o.project.pages[page].symbol(&a).unwrap().tag.clone().unwrap();
        o.project.pages[page].wires[0].cable = Some(wc_core::project::CableCore {
            cable: cable.clone(),
            core: "BN".into(),
        });
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        // The original keeps its tag, so the copy's cable gets a new one.
        let items = o.paste(page, &clip, Point::new(150.0, 50.0)).unwrap();
        let p = &o.project.pages[page];
        let new_cable = items
            .iter()
            .find_map(|i| match i {
                Selection::Symbol(id) if p.symbol(id).unwrap().symbol == "wc.coil" => p.symbol(id)?.tag.clone(),
                _ => None,
            })
            .unwrap();
        assert_ne!(new_cable, cable);
        let wire = items
            .iter()
            .find_map(|i| match i {
                Selection::Wire(id) => p.wires.iter().find(|w| &w.id == id),
                _ => None,
            })
            .unwrap();
        assert_eq!(wire.cable.as_ref().map(|c| &c.cable), Some(&new_cable));
        assert_eq!(
            p.wires[0].cable.as_ref().map(|c| &c.cable),
            Some(&cable),
            "the original is unchanged"
        );
    }

    #[test]
    fn copy_paste_gets_new_ids_and_tags_and_keeps_the_wire() {
        let (_tmp, mut o, page, a, b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        assert_eq!((clip.symbols.len(), clip.wires.len()), (2, 1));
        let pasted = o.paste(page, &clip, Point::new(150.0, 100.0)).unwrap();
        assert_eq!(pasted.len(), 3);
        let p = &o.project.pages[page];
        assert_eq!(p.symbols.len(), 4);
        let tags: BTreeSet<_> = p.symbols.iter().map(|s| s.tag.clone().unwrap()).collect();
        assert_eq!(tags.len(), 4, "every pasted device gets its own tag");
        let w = p.wires.last().unwrap();
        let ends: Vec<_> = [&w.from, &w.to].iter().filter_map(|e| pin_item(e)).collect();
        assert!(
            ends.iter().all(|i| *i != a && *i != b),
            "pasted wire joins the pasted symbols"
        );
        // Undo removes the whole paste.
        assert!(o.undo());
        assert_eq!(o.project.pages[page].symbols.len(), 2);
    }

    #[test]
    fn a_paste_into_another_project_keeps_the_copied_device_data() {
        let (_tmp, mut o, page, a, _b) = setup();
        let k = o.project.pages[page].symbol(&a).unwrap().tag.clone().unwrap();
        o.project.devices.entry(k.clone()).or_default().part = Some("part-a".into());
        let clip = o.copy(page, &[Selection::Symbol(a)]);
        let part_of_new = |o: &Open| {
            let s = o.project.pages[page].symbols.last().unwrap();
            o.project.devices[s.tag.as_ref().unwrap()].part.clone()
        };

        // Within the project, the project's data as it is now.
        o.project.devices.entry(k.clone()).or_default().part = Some("part-b".into());
        o.paste(page, &clip, Point::new(150.0, 100.0)).unwrap();
        assert_eq!(part_of_new(&o).as_deref(), Some("part-b"));

        // In another project whose device of that tag has another part, the copied one.
        let (_tmp2, mut other, _, _, _) = setup();
        other.project.devices.entry(k).or_default().part = Some("part-c".into());
        other.paste(page, &clip, Point::new(150.0, 100.0)).unwrap();
        assert_eq!(part_of_new(&other).as_deref(), Some("part-a"));
    }

    #[test]
    fn a_device_no_tag_is_left_for_is_pasted_without_one() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        // Every tag like the copied ones is taken.
        let like = clip.symbols[0].tag.clone().unwrap();
        let letter = like.letter_code();
        for n in 1..10_000 {
            let mut t = like.clone();
            *t.product.last_mut().unwrap() = format!("{letter}{n}");
            o.project.devices.entry(t).or_default();
        }
        let pasted = o.paste(page, &clip, Point::new(150.0, 100.0)).unwrap();
        assert_eq!(pasted.len(), 3, "the symbols and the wire are pasted all the same");
        let p = &o.project.pages[page];
        assert_eq!(p.symbols.len(), 4);
        assert!(p.symbols[2..].iter().all(|s| s.tag.is_none()), "{:?}", &p.symbols[2..]);
    }

    #[test]
    fn a_table_places_a_macro_once_per_row_on_new_pages_in_one_undo_step() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        let path = o.save_macro(&clip, "Two coils", "").unwrap();
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        m.placeholders.push(wc_core::macros::Placeholder {
            name: "what".into(),
            ..Default::default()
        });
        for d in m.devices.values_mut() {
            d.description = "Coil for {{what}}".into();
        }
        wc_core::macros::write_macro(&o.dir, "two-coils", &m).unwrap();
        let before = o.project.clone();
        let table = o.dir.join("pumps.csv");
        // A typo in a column changes nothing.
        std::fs::write(&table, "wat\nPump 1\n").unwrap();
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.contains("\"wat\""), "{err}");
        assert_eq!(o.project, before);
        // So does a file cut short inside a quoted cell.
        std::fs::write(&table, "what\nPump 1\n\"Pump 2\n").unwrap();
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.contains("line 3: a quoted cell is not closed"), "{err}");
        assert_eq!(o.project, before);

        std::fs::write(&table, "What\nPump 1\nPump 2\nFan\n").unwrap();
        let done = o.generate_from_table(page, &path, &table, None).unwrap();
        assert_eq!((done.copies, done.pages.len()), (3, 1));
        let new = o.project.page(&done.pages[0]).unwrap();
        assert_eq!(new.symbols.len(), 6);
        assert_eq!(new.size, o.project.pages[page].size);
        let described: BTreeSet<String> = new
            .symbols
            .iter()
            .map(|s| o.project.devices[s.tag.as_ref().unwrap()].description.clone())
            .collect();
        assert_eq!(
            described,
            ["Coil for Fan", "Coil for Pump 1", "Coil for Pump 2"]
                .map(String::from)
                .into()
        );
        assert!(o.undo());
        assert_eq!(o.project, before, "one undo step takes it all back");

        // A page column titles the new pages, a new title starting a page.
        std::fs::write(&table, "what;page\nPump 1;Pumps\nPump 2;\nFan;Fans\n").unwrap();
        let done = o.generate_from_table(page, &path, &table, None).unwrap();
        let made: Vec<(&str, usize)> = done
            .pages
            .iter()
            .map(|id| o.project.page(id).unwrap())
            .map(|p| (p.title.as_str(), p.symbols.len()))
            .collect();
        assert_eq!(made, [("Pumps", 4), ("Fans", 2)]);
        assert!(o.undo());
        assert_eq!(o.project, before);

        // A macro column picks another of the project's macros for its row, by file name or
        // name; one the project does not have changes nothing.
        let one = o.copy(page, &sel[..1]);
        o.save_macro(&one, "One coil", "").unwrap();
        std::fs::write(&table, "what;macro\nPump 1;\n;one coil\n;One-Coil\n").unwrap();
        let done = o.generate_from_table(page, &path, &table, None).unwrap();
        let new = o.project.page(&done.pages[0]).unwrap();
        assert_eq!((done.copies, new.symbols.len()), (3, 4));
        assert!(o.undo());
        assert_eq!(o.project, before);
        std::fs::write(&table, "what;macro\nPump 1;\n;nope\n").unwrap();
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.contains("line 3: no macro \"nope\""), "{err}");
        assert_eq!(o.project, before);

        // Insert > Macro's rules pick the macro from another column (#1900); a line that is no
        // rule is named and nothing is placed.
        std::fs::write(&table, "what;kind\nPump 1;\n;single\n").unwrap();
        o.table_rules = "\n kind=Single:one coil \n".into();
        let rules = o.parsed_table_rules().unwrap();
        let done = o.generate_from_table_ruled(page, &path, &table, None, &rules).unwrap();
        let new = o.project.page(&done.pages[0]).unwrap();
        assert_eq!((done.copies, new.symbols.len()), (2, 3));
        assert!(o.undo());
        assert_eq!(o.project, before);
        // Joined, two copies side by side get a wire between the free ends of a rail drawn
        // across them (#1909).
        let mut railed = wc_core::macros::read_macro(&path).unwrap();
        let free = |x: f64| Endpoint::Point {
            at: Point::new(x, 40.0),
        };
        railed.wires.push(wc_core::Wire {
            id: "rail".into(),
            from: free(40.0),
            to: free(100.0),
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        });
        let rail_path = wc_core::macros::write_macro(&o.dir, "railed", &railed).unwrap();
        o.table_rules.clear();
        o.table_join = true;
        std::fs::write(&table, "what\nPump 1\nPump 2\n").unwrap();
        let done = o
            .generate_from_table_ruled(page, &rail_path, &table, None, &[])
            .unwrap();
        assert_eq!((done.copies, done.joins), (2, 1));
        assert!(o.undo());
        assert_eq!(o.project, before);
        o.table_join = false;
        let done = o
            .generate_from_table_ruled(page, &rail_path, &table, None, &[])
            .unwrap();
        assert_eq!(done.joins, 0);
        assert!(o.undo());
        // Copies a row apart carry the rail on through a pair of interruption points.
        let long = wc_core::macros::Macro {
            name: "Long rail".into(),
            wires: vec![wc_core::Wire {
                id: "rail".into(),
                from: free(0.0),
                to: free(250.0),
                via: Vec::new(),
                number: None,
                potential: None,
                cable: None,
                route: Default::default(),
                spec: Default::default(),
            }],
            ..Default::default()
        };
        let long_path = wc_core::macros::write_macro(&o.dir, "long", &long).unwrap();
        o.table_join = true;
        std::fs::write(&table, "macro\nlong\nlong\n").unwrap();
        let done = o
            .generate_from_table_ruled(page, &long_path, &table, None, &[])
            .unwrap();
        assert_eq!((done.copies, done.joins, done.breaks), (2, 0, 1));
        assert!(o.symbols.contains_key(wc_core::generate::BREAK_SYMBOL));
        let placed = o
            .project
            .pages
            .iter()
            .flat_map(|p| &p.symbols)
            .filter(|s| s.symbol == wc_core::generate::BREAK_SYMBOL)
            .count();
        assert_eq!(placed, 2);
        assert!(o.undo());
        assert_eq!(o.project, before);
        // Fed from the project's -L1, the rail starts at an interruption point of that tag and
        // keeps it at the break; a feed joins the copies even with Join left off.
        o.table_join = false;
        o.table_feed = " -L1 ".into();
        let done = o
            .generate_from_table_ruled(page, &long_path, &table, None, &[])
            .unwrap();
        assert_eq!((done.copies, done.feeds, done.breaks), (2, 1, 1));
        let tags: Vec<String> = o
            .project
            .pages
            .iter()
            .flat_map(|p| &p.symbols)
            .filter(|s| s.symbol == wc_core::generate::BREAK_SYMBOL)
            .map(|s| s.tag.as_ref().map(ToString::to_string).unwrap_or_default())
            .collect();
        assert_eq!(tags, ["-L1", "-L1", "-L1"]);
        assert!(o.undo());
        assert_eq!(o.project, before);
        o.table_feed = "-L1, -L2".into();
        let err = o
            .generate_from_table_ruled(page, &long_path, &table, None, &[])
            .unwrap_err();
        assert!(err.contains("2 feed tag(s)"), "{err}");
        assert_eq!(o.project, before);
        o.table_feed = "-L1, +".into();
        assert!(o.parsed_table_feed().is_err());
        o.table_feed.clear();
        o.table_join = false;
        // Joined down, the two long rails one below the other get a wire from each end of the
        // upper one down to the lower one.
        o.table_join_down = true;
        let done = o
            .generate_from_table_ruled(page, &long_path, &table, None, &[])
            .unwrap();
        assert_eq!((done.copies, done.downs, done.joins, done.breaks), (2, 2, 0, 0));
        assert!(o.undo());
        assert_eq!(o.project, before);
        o.table_join_down = false;
        o.table_rules = "kind=single:one coil\nkind:one coil".into();
        let err = o.parsed_table_rules().unwrap_err();
        assert!(
            err.contains("rule \"kind:one coil\": write it as column=value:macro"),
            "{err}"
        );
    }

    /// The table's path is shown escaped, as `macro generate` shows it (#1865). Unix only: a
    /// Windows file name cannot hold a control character.
    #[cfg(unix)]
    #[test]
    fn a_table_whose_name_holds_a_control_character_is_named_escaped() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        let path = o.save_macro(&clip, "Two coils", "").unwrap();
        let table = o.dir.join("pu\u{1b}[2Jmps.csv");
        let shown = table.display().to_string().replace('\u{1b}', "\\u{1b}");
        // A table that is not there.
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.starts_with(&format!("{shown}: ")), "{err:?}");
        // One cut short inside a quoted cell.
        std::fs::write(&table, "what\nPump 1\n\"Pump 2\n").unwrap();
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert_eq!(
            err,
            format!("{shown}: line 3: a quoted cell is not closed before the end of the file; nothing was placed")
        );
        // One no reader takes.
        std::fs::write(&table, b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1").unwrap();
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(
            err.starts_with(&format!("{shown}: ")) && err.contains(".xls"),
            "{err:?}"
        );
    }

    #[test]
    fn a_table_generation_that_fails_takes_back_the_symbol_it_pinned_and_undo_does_too() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        let path = o.save_macro(&clip, "Valves", "").unwrap();
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        m.placeholders.push(wc_core::macros::Placeholder {
            name: "what".into(),
            ..Default::default()
        });
        // A symbol the project does not pin yet: placing takes it from the library.
        for s in &mut m.symbols {
            s.symbol = "wc.coil.valve".into();
        }
        let at = m.symbols[1].at;
        m.symbols[1].at = Point::new(at.x + 3000.0, at.y);
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        let before = o.project.clone();
        assert!(!before.lock.symbols.contains_key("wc.coil.valve"));
        let valve = symbol_copy_of(&o, "wc.coil.valve");
        assert!(!valve.exists());
        let table = o.dir.join("valves.csv");
        std::fs::write(&table, "what\nV1\n").unwrap();
        // Too wide for any page: nothing is placed, and the pin and loaded symbol go back.
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.contains("does not fit"), "{err}");
        assert_eq!(o.project, before);
        assert!(!o.symbols.contains_key("wc.coil.valve"));
        assert!(!valve.exists(), "the symbol copy taken for it is removed (#1861)");

        m.symbols[1].at = at;
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        let done = o.generate_from_table(page, &path, &table, None).unwrap();
        assert_eq!(done.copies, 1);
        assert!(o.project.lock.symbols.contains_key("wc.coil.valve"));
        assert!(o.undo());
        assert_eq!(o.project, before, "undo takes the new pin back too");
    }

    /// A macro of the two coils whose first device names `part` and, as an accessory,
    /// `accessory`: saved in the project, its path returned.
    fn macro_with_parts(o: &mut Open, page: usize, part: &str, accessory: &str) -> std::path::PathBuf {
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        let path = o.save_macro(&clip, "Two coils", "").unwrap();
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        let tag = m.symbols[0].tag.clone().unwrap();
        let d = m.devices.entry(tag).or_default();
        d.part = Some(part.into());
        d.accessories = vec![wc_core::DevicePart {
            part: accessory.into(),
            qty: 1,
        }];
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        path
    }

    const MAIN: &str = "example.ex-ct-9-24dc";
    const ACCESSORY: &str = "example.ex-tb-2-5";

    fn copy_of(o: &Open, id: &str) -> std::path::PathBuf {
        wc_core::store::vendor_path(&o.dir, wc_core::lock::ItemKind::Part, id).unwrap()
    }

    fn symbol_copy_of(o: &Open, id: &str) -> std::path::PathBuf {
        wc_core::store::vendor_path(&o.dir, wc_core::lock::ItemKind::Symbol, id).unwrap()
    }

    #[test]
    fn an_inserted_macro_takes_its_parts_and_undo_takes_their_pins_back() {
        let (_tmp, mut o, page, _a, _b) = setup();
        // A part no library has stays a name on the device.
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        let lock = o.project.lock.clone();
        assert!(!lock.parts.contains_key(MAIN));
        o.insert_macro(page, &path, None).unwrap();
        assert!(o.project.lock.parts.contains_key(MAIN), "taken and pinned");
        assert!(o.parts.contains_key(MAIN), "and loaded");
        assert!(copy_of(&o, MAIN).exists());
        assert!(!o.project.lock.parts.contains_key("NO-SUCH"));
        assert!(
            o.project
                .devices
                .values()
                .any(|d| d.accessories.iter().any(|a| a.part == "NO-SUCH")),
            "the unknown part is kept on the device"
        );
        assert!(o.undo());
        assert_eq!(o.project.lock, lock, "undo takes the pin back with the macro");
        assert!(o.redo());
        assert!(o.project.lock.parts.contains_key(MAIN));
    }

    #[test]
    fn a_macro_whose_part_cannot_be_used_inserts_nothing_and_leaves_no_part_copy() {
        let (_tmp, mut o, page, _a, _b) = setup();
        // A pin whose copy is missing and whose version no library has.
        o.project.lock.parts.insert(
            ACCESSORY.into(),
            wc_core::LockEntry {
                source: "example".into(),
                hash: "0000".into(),
            },
        );
        // Sorted first, the main part is taken before the accessory is refused.
        let path = macro_with_parts(&mut o, page, MAIN, ACCESSORY);
        let before = o.project.clone();
        let mark = o.undo_mark();
        let used: Vec<String> = o.project.pages[page].symbols.iter().map(|s| s.symbol.clone()).collect();
        let err = o.insert_macro(page, &path, None).unwrap_err();
        assert!(err.contains(ACCESSORY), "{err}");
        assert_eq!(o.project, before, "nothing placed, no pin");
        assert_eq!(o.undo_mark(), mark, "no undo step");
        assert!(!o.parts.contains_key(MAIN));
        assert!(!copy_of(&o, MAIN).exists(), "the copy taken on the way is removed");
        for id in &used {
            assert!(
                symbol_copy_of(&o, id).exists(),
                "a symbol copy there before stays: {id}"
            );
        }

        // A symbol the project does not pin yet is taken first: it goes back too.
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        for s in &mut m.symbols {
            s.symbol = "wc.coil.valve".into();
        }
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        assert!(!before.lock.symbols.contains_key("wc.coil.valve"));
        let valve = symbol_copy_of(&o, "wc.coil.valve");
        assert!(!valve.exists());
        let err = o.insert_macro(page, &path, None).unwrap_err();
        assert!(err.contains(ACCESSORY), "{err}");
        assert_eq!(o.project, before, "no symbol pin either");
        assert!(!o.symbols.contains_key("wc.coil.valve"), "nor a loaded symbol");
        assert!(!valve.exists(), "nor the symbol copy taken for it (#1861)");
        assert_eq!(o.undo_mark(), mark);
    }

    #[test]
    fn a_macro_part_whose_loaded_copy_is_not_the_pinned_version_is_refused() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        o.insert_macro(page, &path, None).unwrap();
        // The copy changes outside the app and is loaded as it is now; the pin stays.
        let mut changed = o.parts[MAIN].clone();
        changed.description = "changed outside".into();
        wc_core::store::write_vendored_part(&o.dir, &changed).unwrap();
        o.parts.insert(MAIN.into(), changed);
        let before = o.project.clone();
        let err = o.insert_macro(page, &path, None).unwrap_err();
        assert!(err.contains("not the version the project pins"), "{err}");
        assert_eq!(o.project, before);
    }

    #[test]
    fn a_paste_from_another_project_takes_the_parts_of_its_devices() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let tag = o.project.pages[page].symbols[0].tag.clone().unwrap();
        o.project.devices.entry(tag).or_default().part = Some(MAIN.into());
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        // Within the project its own data is used: nothing is taken.
        o.paste(page, &clip, Point::new(150.0, 100.0)).unwrap();
        assert!(!o.project.lock.parts.contains_key(MAIN));
        let (_tmp2, mut other, page2, _, _) = setup();
        other.paste(page2, &clip, Point::new(150.0, 100.0)).unwrap();
        assert!(other.project.lock.parts.contains_key(MAIN));
        assert!(other.parts.contains_key(MAIN));
    }

    #[test]
    fn a_refused_macro_puts_back_a_part_it_loaded_again() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        o.insert_macro(page, &path, None).unwrap();
        // Loaded in another version than the copy on disk, which is the pinned one: the insert
        // loads the copy again, then the accessory refuses it.
        let mut changed = o.parts[MAIN].clone();
        changed.description = "loaded before".into();
        o.parts.insert(MAIN.into(), changed.clone());
        o.project.lock.parts.insert(
            ACCESSORY.into(),
            wc_core::LockEntry {
                source: "example".into(),
                hash: "0000".into(),
            },
        );
        let path = macro_with_parts(&mut o, page, MAIN, ACCESSORY);
        assert!(o.insert_macro(page, &path, None).is_err());
        assert_eq!(o.parts.get(MAIN), Some(&changed), "the part loaded before is put back");
    }

    #[test]
    fn a_table_generation_takes_no_part_from_a_device_the_macro_has_no_data_for() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        m.devices.clear();
        m.placeholders.push(wc_core::macros::Placeholder {
            name: "n".into(),
            ..Default::default()
        });
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        // The project's own device of that tag names a part no copy can be found for: macros
        // are placed with their own data only, so it is not needed.
        let tag = m.symbols[0].tag.clone().unwrap();
        o.project.devices.entry(tag).or_default().part = Some(ACCESSORY.into());
        o.project.lock.parts.insert(
            ACCESSORY.into(),
            wc_core::LockEntry {
                source: "example".into(),
                hash: "0000".into(),
            },
        );
        let table = o.dir.join("rows.csv");
        std::fs::write(&table, "n\n1\n").unwrap();
        o.generate_from_table(page, &path, &table, None).unwrap();
        assert!(!o.parts.contains_key(ACCESSORY));
    }

    #[test]
    fn an_unpinned_part_copy_is_pinned_only_when_it_holds_that_part() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        // A copy left without a pin (an undone change took it back) that holds another part.
        let lib = wc_library::Library::open(&o.dir, &o.project).unwrap();
        let (other, _) = lib.part(ACCESSORY).unwrap();
        wc_core::store::write_vendored_part(&o.dir, &other).unwrap();
        std::fs::rename(copy_of(&o, ACCESSORY), copy_of(&o, MAIN)).unwrap();
        let lock = o.project.lock.clone();
        let err = o.insert_macro(page, &path, None).unwrap_err();
        assert!(err.contains("declares id"), "{err}");
        assert_eq!(o.project.lock, lock);
        // The right part's copy without a pin is pinned as it is.
        let (mut main, _) = lib.part(MAIN).unwrap();
        main.description = "kept as it is".into();
        wc_core::store::write_vendored_part(&o.dir, &main).unwrap();
        o.insert_macro(page, &path, None).unwrap();
        assert_eq!(
            o.project.lock.parts.get(MAIN).map(|e| e.hash.clone()),
            Some(main.hash())
        );
    }

    #[test]
    fn a_pasted_cable_takes_the_part_the_destination_gives_its_tag() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let w1 = wc_core::DeviceTag::parse("-W1").unwrap();
        o.project.pages[page].wires[0].cable = Some(wc_core::project::CableCore {
            cable: w1.clone(),
            core: "1".into(),
        });
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        assert!(!clip.devices.contains_key(&w1), "a cable is copied without device data");
        // The destination's -W1 names a library part it does not pin yet: placing takes that
        // device data for the new cable, so the part comes along.
        let (_tmp2, mut other, page2, _, _) = setup();
        other.project.devices.entry(w1).or_default().part = Some(MAIN.into());
        assert!(!other.project.lock.parts.contains_key(MAIN));
        other.paste(page2, &clip, Point::new(150.0, 100.0)).unwrap();
        assert!(other.project.lock.parts.contains_key(MAIN), "taken and pinned");
        assert!(other.parts.contains_key(MAIN));
    }

    #[test]
    fn a_table_generation_takes_the_parts_and_gives_them_back_when_it_fails() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let path = macro_with_parts(&mut o, page, MAIN, "NO-SUCH");
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        m.placeholders.push(wc_core::macros::Placeholder {
            name: "n".into(),
            ..Default::default()
        });
        let at = m.symbols[1].at;
        m.symbols[1].at = Point::new(at.x + 3000.0, at.y);
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        let table = o.dir.join("rows.csv");
        std::fs::write(&table, "n\n1\n").unwrap();
        let before = o.project.clone();
        // Too wide for any page: the part taken on the way goes back.
        let err = o.generate_from_table(page, &path, &table, None).unwrap_err();
        assert!(err.contains("does not fit"), "{err}");
        assert_eq!(o.project, before);
        assert!(!o.parts.contains_key(MAIN));
        assert!(!copy_of(&o, MAIN).exists());

        m.symbols[1].at = at;
        wc_core::macros::write_macro_file(&path, &m).unwrap();
        o.generate_from_table(page, &path, &table, None).unwrap();
        assert!(o.project.lock.parts.contains_key(MAIN));
        assert!(o.parts.contains_key(MAIN));
        assert!(o.undo());
        assert_eq!(o.project, before, "undo takes the pin back too");
    }

    #[test]
    fn macros_save_list_and_insert_like_a_paste() {
        let (_tmp, mut o, page, _a, _b) = setup();
        o.project.pages[page].wires[0].number = Some("7".into());
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        assert!(o.save_macro(&clip, "  ", "").is_err(), "a macro needs a name");
        let path = o.save_macro(&clip, "Two coils", "Coils sharing A2").unwrap();
        assert!(path.ends_with("macros/two-coils.json"));
        let found = o.macros();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (
                found[0].source.as_str(),
                found[0].name.as_str(),
                found[0].description.as_str()
            ),
            ("project", "Two coils", "Coils sharing A2")
        );
        // Inserting lands where the group was drawn, with new tags, and the wire loses its number.
        let inserted = o.insert_macro(page, &path, None).unwrap();
        assert_eq!(inserted.len(), 3);
        let p = &o.project.pages[page];
        let tags: BTreeSet<_> = p.symbols.iter().map(|s| s.tag.clone().unwrap()).collect();
        assert_eq!(tags.len(), 4);
        assert_eq!(p.symbols[2].at, p.symbols[0].at);
        assert_eq!(p.wires.last().unwrap().number, None);
        // A broken file is listed with its error instead of hiding the others.
        std::fs::write(path.with_file_name("broken.json"), "{").unwrap();
        let found = o.macros();
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|m| m.error.is_some()));
    }

    #[test]
    fn a_macro_with_value_sets_inserts_the_chosen_variant() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let sel = o.select_all(page);
        let clip = o.copy(page, &sel);
        let path = o.save_macro(&clip, "Starter", "").unwrap();
        // Give the first symbol's device placeholders and two value sets, as a user would in
        // the file.
        let mut m = wc_core::macros::read_macro(&path).unwrap();
        let tag = m.symbols[0].tag.clone().unwrap();
        let d = m.devices.entry(tag.clone()).or_default();
        d.description = "Starter {{kW}} kW".into();
        d.part = Some("{{part}}".into());
        m.placeholders = ["kW", "part"]
            .into_iter()
            .map(|n| wc_core::macros::Placeholder {
                name: n.into(),
                ..Default::default()
            })
            .collect();
        m.value_sets = [("0.75 kW", "0.75", "P-075"), ("3 kW", "3", "P-3")]
            .into_iter()
            .map(|(name, kw, part)| wc_core::macros::ValueSet {
                name: name.into(),
                values: [("kW".to_owned(), kw.to_owned()), ("part".to_owned(), part.to_owned())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
            .collect();
        wc_core::macros::write_macro(&o.dir, "starter", &m).unwrap();
        let found = o.macros();
        assert_eq!(found[0].value_sets, ["0.75 kW", "3 kW"]);
        assert_eq!(found[0].error, None);

        let before = o.project.clone();
        let err = o.insert_macro(page, &path, None).unwrap_err();
        assert!(err.contains("choose a value set"), "{err}");
        assert_eq!(o.project, before, "nothing is inserted without a variant");

        for (set, description, part) in [("3 kW", "Starter 3 kW", "P-3"), ("0.75 kW", "Starter 0.75 kW", "P-075")] {
            let items = o.insert_macro(page, &path, Some(set)).unwrap();
            let id = match items.first() {
                Some(Selection::Symbol(id)) => id,
                other => unreachable!("a symbol first, not {other:?}"),
            };
            let new = o.project.pages[page].symbol(id).unwrap().tag.clone().unwrap();
            assert_ne!(new, tag);
            let device = &o.project.devices[&new];
            assert_eq!(device.description, description);
            assert_eq!(device.part.as_deref(), Some(part));
        }
        // The project's own device keeps its data.
        assert_eq!(o.project.devices.get(&tag), before.devices.get(&tag));
        // A file whose value set fills an undeclared placeholder is listed with its error.
        m.value_sets[0].values.insert("voltage".into(), "400".into());
        wc_core::macros::write_macro(&o.dir, "starter", &m).unwrap();
        assert!(o.macros()[0].error.as_deref().is_some_and(|e| e.contains("voltage")));
    }

    #[test]
    fn a_circle_an_arc_and_a_polyline_take_new_values_as_one_undo_step_each() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let n = o.project.pages[page].graphics.len();
        let circle = Shape::Circle {
            center: Point::new(100.0, 100.0),
            radius: 5.0,
            filled: false,
        };
        let arc = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 8.0,
            start: 0.0,
            end: 90.0,
        };
        let line = Shape::Polyline {
            points: vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0), Point::new(10.0, 10.0)],
            closed: true,
            filled: true,
        };
        for g in [&circle, &arc, &line] {
            o.add_graphic(page, g.clone()).unwrap();
        }
        let at = |o: &Open, i: usize| o.project.pages[page].graphics[n + i].clone();

        // A circle: a new centre and radius.
        let bigger = Shape::Circle {
            center: Point::new(110.0, 105.0),
            radius: 7.5,
            filled: false,
        };
        assert_eq!(o.set_shape(page, n, bigger.clone()), Ok(true));
        assert_eq!(at(&o, 0), bigger);
        // No radius at all or another kind: refused with a reason; the same values: no change.
        assert_eq!(o.set_shape(page, n, bigger.clone()), Ok(false));
        for bad in [
            Shape::Circle {
                center: Point::new(110.0, 105.0),
                radius: 0.0,
                filled: false,
            },
            Shape::Circle {
                center: Point::new(f64::NAN, 105.0),
                radius: 3.0,
                filled: false,
            },
            arc.clone(),
        ] {
            assert!(o.set_shape(page, n, bad).is_err());
        }
        assert_eq!(at(&o, 0), bigger);

        // An arc: angles past a full turn are kept between 0 and 360.
        assert_eq!(
            o.set_shape(
                page,
                n + 1,
                Shape::Arc {
                    center: Point::new(150.0, 100.0),
                    radius: 12.0,
                    start: -90.0,
                    end: 450.0,
                }
            ),
            Ok(true)
        );
        assert_eq!(
            at(&o, 1),
            Shape::Arc {
                center: Point::new(150.0, 100.0),
                radius: 12.0,
                start: 270.0,
                end: 90.0,
            }
        );

        // A polyline opened is no longer filled; two points cannot be closed.
        let Shape::Polyline { points, .. } = line.clone() else {
            unreachable!()
        };
        assert_eq!(
            o.set_shape(
                page,
                n + 2,
                Shape::Polyline {
                    points: points.clone(),
                    closed: false,
                    filled: true,
                }
            ),
            Ok(true)
        );
        assert_eq!(
            at(&o, 2),
            Shape::Polyline {
                points: points.clone(),
                closed: false,
                filled: false,
            }
        );
        assert!(
            o.set_shape(
                page,
                n + 2,
                Shape::Polyline {
                    points: points[..2].to_vec(),
                    closed: true,
                    filled: false,
                }
            )
            .is_err()
        );

        // Each change is one undo step, newest first.
        assert!(o.undo());
        assert_eq!(at(&o, 2), line);
        assert!(o.undo());
        assert_eq!(at(&o, 1), arc);
        assert!(o.undo());
        assert_eq!(at(&o, 0), circle);
    }

    #[test]
    fn an_arc_keeps_the_angles_left_alone_and_refuses_a_sweep_rounded_to_nothing() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let n = o.project.pages[page].graphics.len();
        // Stored past a full turn (read from a file): drawn sweeping more than 360 degrees.
        let wide = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 8.0,
            start: 0.0,
            end: 450.0,
        };
        o.add_graphic(page, wide).unwrap();
        // Only the radius changes: the angles stay as stored.
        assert_eq!(
            o.set_shape(
                page,
                n,
                Shape::Arc {
                    center: Point::new(150.0, 100.0),
                    radius: 9.0,
                    start: 0.0,
                    end: 450.0,
                }
            ),
            Ok(true)
        );
        assert_eq!(
            o.project.pages[page].graphics[n],
            Shape::Arc {
                center: Point::new(150.0, 100.0),
                radius: 9.0,
                start: 0.0,
                end: 450.0,
            }
        );
        // A start a hair below 0 rounds to a full turn: the same as an end of 0, no sweep.
        let before = o.project.clone();
        assert!(
            o.set_shape(
                page,
                n,
                Shape::Arc {
                    center: Point::new(150.0, 100.0),
                    radius: 9.0,
                    start: -1e-14,
                    end: 0.0,
                }
            )
            .is_err()
        );
        assert_eq!(o.project, before);
        // Rounded to a full turn with a sweep left: kept as 0, not 360.
        assert_eq!(
            o.set_shape(
                page,
                n,
                Shape::Arc {
                    center: Point::new(150.0, 100.0),
                    radius: 9.0,
                    start: -1e-14,
                    end: 90.0,
                }
            ),
            Ok(true)
        );
        assert_eq!(
            o.project.pages[page].graphics[n],
            Shape::Arc {
                center: Point::new(150.0, 100.0),
                radius: 9.0,
                start: 0.0,
                end: 90.0,
            }
        );
        // Only the end changed, but the sweep drawn from the stored start rounds to nothing.
        o.project.pages[page].graphics[n] = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 370.1,
            end: 90.0,
        };
        assert!(
            o.set_shape(
                page,
                n,
                Shape::Arc {
                    center: Point::new(150.0, 100.0),
                    radius: 9.0,
                    start: 370.1,
                    end: 10.1,
                }
            )
            .is_err()
        );
        // Stored from a file past a full turn: the canvas draws 720° to 100° as -260°.
        o.project.pages[page].graphics[n] = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 720.0,
            end: 90.0,
        };
        let wide = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 720.0,
            end: 100.0,
        };
        assert_eq!(o.set_shape(page, n, wide.clone()), Ok(true));
        assert_eq!(o.project.pages[page].graphics[n], wide);
        // 720° to 0° is a full turn as drawn, though the angles match within one turn.
        o.project.pages[page].graphics[n] = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 720.0,
            end: 90.0,
        };
        let full = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 720.0,
            end: 0.0,
        };
        assert_eq!(o.set_shape(page, n, full.clone()), Ok(true));
        assert_eq!(o.project.pages[page].graphics[n], full);
        // 360° to 0° draws nothing.
        let before = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 360.0,
            end: 90.0,
        };
        o.project.pages[page].graphics[n] = before.clone();
        let none = Shape::Arc {
            center: Point::new(150.0, 100.0),
            radius: 9.0,
            start: 360.0,
            end: 0.0,
        };
        assert!(o.set_shape(page, n, none).is_err());
        assert_eq!(o.project.pages[page].graphics[n], before);
    }

    #[test]
    fn free_drawings_are_hit_selected_moved_copied_and_deleted() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let line = o
            .add_graphic(
                page,
                Shape::Line {
                    a: Point::new(200.0, 20.0),
                    b: Point::new(260.0, 20.0),
                },
            )
            .unwrap();
        let text = o
            .add_graphic(
                page,
                Shape::Text {
                    at: Point::new(200.0, 40.0),
                    text: "Pump 1".into(),
                    height: 3.0,
                    align: Align::Left,
                    angle: 0.0,
                },
            )
            .unwrap();
        let p = &o.project.pages[page];
        assert!(graphic_hit(&p.graphics[0], Point::new(230.0, 20.5), 1.0));
        assert!(!graphic_hit(&p.graphics[0], Point::new(230.0, 25.0), 1.0));
        assert!(graphic_hit(&p.graphics[1], Point::new(203.0, 39.0), 0.5));
        let boxed = o.select_in(page, Point::new(190.0, 10.0), Point::new(270.0, 45.0));
        assert_eq!(boxed, vec![line.clone(), text.clone()]);
        assert!(o.set_text(page, 1, "Pump 2", 5.0));
        assert!(!o.set_text(page, 1, "", 5.0));
        o.move_by(page, std::slice::from_ref(&line), Point::new(0.0, 10.0));
        assert_eq!(
            o.project.pages[page].graphics[0],
            Shape::Line {
                a: Point::new(200.0, 30.0),
                b: Point::new(260.0, 30.0),
            }
        );
        let clip = o.copy(page, &boxed);
        assert_eq!(clip.graphics.len(), 2);
        let pasted = o.paste(page, &clip, Point::new(10.0, 10.0)).unwrap();
        assert_eq!(pasted, vec![Selection::Graphic(2), Selection::Graphic(3)]);
        o.delete_many(page, &[line]);
        let left = &o.project.pages[page].graphics;
        assert_eq!(left.len(), 3);
        assert!(matches!(&left[0], Shape::Text { text, .. } if text == "Pump 2"));
    }

    #[test]
    fn copying_only_a_drawing_counts_it() {
        let (_tmp, mut o, page, _a, _b) = setup();
        let line = o
            .add_graphic(
                page,
                Shape::Line {
                    a: Point::new(200.0, 20.0),
                    b: Point::new(260.0, 20.0),
                },
            )
            .unwrap();
        let clip = o.copy(page, &[line]);
        assert!(!clip.is_empty());
        assert_eq!(clip.count(), "1 item");
        assert_eq!(clip.summary(), "WiringCraft: 0 symbols, 0 wires, 1 drawing");
        // With symbols and the wire too, the drawing is counted with them.
        let all = o.select_all(page);
        let clip = o.copy(page, &all);
        assert_eq!(clip.count(), "4 items");
        assert!(clip.summary().starts_with("WiringCraft: 2 symbols, 1 wire, 1 drawing "));
    }

    #[test]
    fn copying_a_wire_alone_frees_its_ends_and_delete_many_is_one_step() {
        let (_tmp, mut o, page, a, _b) = setup();
        let w = o.project.pages[page].wires[0].id.clone();
        let clip = o.copy(page, &[Selection::Wire(w)]);
        assert!(clip.symbols.is_empty());
        assert!(matches!(clip.wires[0].from, Endpoint::Point { .. }));
        o.mirror_many(page, &[Selection::Symbol(a.clone())]);
        assert!(o.project.pages[page].symbol(&a).unwrap().mirror);
        let all = o.select_all(page);
        o.delete_many(page, &all);
        assert!(o.project.pages[page].symbols.is_empty() && o.project.pages[page].wires.is_empty());
        assert!(o.undo());
        assert_eq!(o.project.pages[page].symbols.len(), 2);
    }

    #[test]
    fn a_copied_wire_whose_end_pin_is_not_found_is_left_out() {
        let (_tmp, mut o, page, _a, b) = setup();
        // The end on `b` names a pin its symbol does not have, so it has no position.
        o.project.pages[page].wires[0].to = Endpoint::Pin {
            item: b.clone(),
            pin: "gone".into(),
        };
        let w = o.project.pages[page].wires[0].id.clone();
        let clip = o.copy(page, &[Selection::Wire(w)]);
        assert!(
            clip.wires.is_empty(),
            "the wire would still end on the symbol it was copied without: {:?}",
            clip.wires
        );
    }

    #[test]
    fn a_wire_on_a_selected_symbol_gone_from_the_page_is_not_copied() {
        let (_tmp, mut o, page, _a, b) = setup();
        // `b` is still selected but no longer on the page; the wire still names it.
        o.project.pages[page].symbols.retain(|s| s.id != b);
        let w = o.project.pages[page].wires[0].id.clone();
        let clip = o.copy(page, &[Selection::Symbol(b), Selection::Wire(w)]);
        assert!(clip.symbols.is_empty());
        assert!(
            clip.wires.is_empty(),
            "the wire would end on a symbol the copy does not have: {:?}",
            clip.wires
        );
    }

    #[test]
    fn a_rail_or_duct_is_taken_off_a_panel_in_one_undo_step() {
        use wc_core::panel::{Panel, PanelItem};
        let (_tmp, mut o) = project();
        let mut panel = Panel::new("panel1", "Panel 1", 600.0, 800.0);
        panel.items = vec![
            PanelItem::Duct {
                min: Point::new(0.0, 0.0),
                max: Point::new(600.0, 60.0),
            },
            PanelItem::Rail {
                at: Point::new(20.0, 150.0),
                length: 560.0,
            },
        ];
        o.project.panels.push(panel);
        let steps = o.undo_steps();
        assert!(o.delete_panel_item(0, 1));
        assert_eq!(o.undo_steps(), steps + 1);
        assert!(matches!(o.project.panels[0].items[..], [PanelItem::Duct { .. }]));
        assert!(o.delete_panel_item(0, 0));
        assert!(o.project.panels[0].items.is_empty());
        // Nothing left to take: no undo step.
        assert!(!o.delete_panel_item(0, 0));
        assert_eq!(o.undo_steps(), steps + 2);
        assert!(o.undo());
        assert!(o.undo());
        assert_eq!(o.project.panels[0].items.len(), 2);
    }
}
