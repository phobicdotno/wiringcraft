//! Wire lengths from a panel layout: a wire between two devices placed on a panel runs from
//! the first device's middle into the wire duct nearest it, along the ducts the shortest way to
//! the duct nearest the second device and out to it, in right angles. Without ducts (or when
//! those two ducts do not join) it runs straight across in right angles. A reserve per wire
//! (for the loops at the terminals) can be added on top.
//!
//! A duct is taken as its centre line along its longer side. Two ducts that overlap or touch
//! are joined where their centre lines cross, or where one line's end meets the other duct.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::Point;
use crate::panel::{Panel, PanelItem};
use crate::part::Part;
use crate::project::{Endpoint, Project};
use crate::tag::DeviceTag;

/// How close (mm) two ducts must come to count as joined.
const TOUCH: f64 = 1.0;

/// A duct's centre line, from `a` to `b` (left to right, or top to bottom).
#[derive(Debug, Clone, Copy)]
struct Line {
    a: Point,
    b: Point,
}

impl Line {
    fn of(min: Point, max: Point) -> Line {
        let (x0, x1) = (min.x.min(max.x), min.x.max(max.x));
        let (y0, y1) = (min.y.min(max.y), min.y.max(max.y));
        if x1 - x0 >= y1 - y0 {
            let y = (y0 + y1) / 2.0;
            Line {
                a: Point::new(x0, y),
                b: Point::new(x1, y),
            }
        } else {
            let x = (x0 + x1) / 2.0;
            Line {
                a: Point::new(x, y0),
                b: Point::new(x, y1),
            }
        }
    }

    fn horizontal(&self) -> bool {
        (self.a.y - self.b.y).abs() < 1e-9
    }

    /// The point of the line nearest `p`.
    fn nearest(&self, p: Point) -> Point {
        if self.horizontal() {
            Point::new(p.x.clamp(self.a.x, self.b.x), self.a.y)
        } else {
            Point::new(self.a.x, p.y.clamp(self.a.y, self.b.y))
        }
    }

    /// How far along the line `p` (a point on it) lies.
    fn along(&self, p: Point) -> f64 {
        if self.horizontal() {
            p.x - self.a.x
        } else {
            p.y - self.a.y
        }
    }
}

fn manhattan(a: Point, b: Point) -> f64 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

/// The ducts of `panel` as centre lines, with their rectangles.
fn ducts(panel: &Panel) -> Vec<(Line, (Point, Point))> {
    panel
        .items
        .iter()
        .filter_map(|item| match item {
            PanelItem::Duct { .. } => {
                let (min, max) = item.bounds();
                Some((Line::of(min, max), (min, max)))
            }
            _ => None,
        })
        .collect()
}

/// Whether two rectangles overlap or come within [`TOUCH`] of each other.
fn touch((amin, amax): (Point, Point), (bmin, bmax): (Point, Point)) -> bool {
    amin.x <= bmax.x + TOUCH && bmin.x <= amax.x + TOUCH && amin.y <= bmax.y + TOUCH && bmin.y <= amax.y + TOUCH
}

/// The length (mm) a wire from `from` to `to` (points on `panel`) runs: from `from` into the
/// duct nearest it, along the joined ducts the shortest way to the duct nearest `to`, and out;
/// straight across in right angles when the panel has no ducts, or those two ducts do not
/// join.
pub fn route_length(panel: &Panel, from: Point, to: Point) -> f64 {
    route(panel, from, to).0
}

/// The length [`route_length`] gives, and the ducts the wire runs along on the way (by their
/// place among the panel's ducts, from 0, as `panel show` numbers them from 1), each once and
/// in order. No ducts when it runs straight across.
pub fn route(panel: &Panel, from: Point, to: Point) -> (f64, Vec<usize>) {
    let (length, used, _) = solve(panel, from, to);
    (length, used)
}

/// The way [`route`] takes from `from` to `to`, as the corners of a line in right angles: from
/// `from` into the duct, along it and out to `to`.
pub fn route_path(panel: &Panel, from: Point, to: Point) -> Vec<Point> {
    let (_, _, points) = solve(panel, from, to);
    let rects: Vec<(Point, Point)> = ducts(panel).into_iter().map(|(_, r)| r).collect();
    let inside =
        |(min, max): &(Point, Point), q: Point| (min.x..=max.x).contains(&q.x) && (min.y..=max.y).contains(&q.y);
    // A straight piece stays in a duct when one duct holds both its ends.
    let in_duct = |a: Point, b: Point| rects.iter().any(|r| inside(r, a) && inside(r, b));
    let mut out: Vec<Point> = Vec::new();
    for p in points {
        // A step that is neither across nor down turns where both its pieces stay in ducts (a
        // join of two ducts that touch at a corner), else goes across first.
        if let Some(&last) = out.last()
            && (last.x - p.x).abs() > 1e-9
            && (last.y - p.y).abs() > 1e-9
        {
            let (across, down) = (Point::new(p.x, last.y), Point::new(last.x, p.y));
            let stays = |c: Point| in_duct(last, c) && in_duct(c, p);
            out.push(if !stays(across) && stays(down) { down } else { across });
        }
        if out.last().is_none_or(|l| l.distance(p) > 1e-9) {
            out.push(p);
        }
    }
    out
}

/// The length, the ducts and the points of the way from `from` to `to`.
fn solve(panel: &Panel, from: Point, to: Point) -> (f64, Vec<usize>, Vec<Point>) {
    let direct = manhattan(from, to);
    let ducts = ducts(panel);
    if ducts.is_empty() {
        return (direct, Vec::new(), vec![from, to]);
    }
    // The points on each line: its ends, its joins with other ducts, and where the two ends
    // come in. Node 0 is `from`, node 1 is `to`.
    let mut nodes: Vec<Point> = vec![from, to];
    // Each edge: its two nodes, its length and the duct it runs along (none for the way in
    // and out, and for a join).
    let mut edges: Vec<(usize, usize, f64, Option<usize>)> = Vec::new();
    let mut on_line: Vec<Vec<usize>> = vec![Vec::new(); ducts.len()];
    let add = |nodes: &mut Vec<Point>, p: Point| {
        nodes.push(p);
        nodes.len() - 1
    };
    for (li, (line, _)) in ducts.iter().enumerate() {
        for p in [line.a, line.b] {
            let n = add(&mut nodes, p);
            if let Some(list) = on_line.get_mut(li) {
                list.push(n);
            }
        }
        for (end, at) in [(0usize, from), (1usize, to)] {
            // A wire leaves its device into the duct nearest it (each of them, when several
            // are as near).
            let p = line.nearest(at);
            let nearest = ducts
                .iter()
                .map(|(l, _)| manhattan(at, l.nearest(at)))
                .fold(f64::INFINITY, f64::min);
            if manhattan(at, p) > nearest + 1e-6 {
                continue;
            }
            let n = add(&mut nodes, p);
            if let Some(list) = on_line.get_mut(li) {
                list.push(n);
            }
            edges.push((end, n, manhattan(at, p), None));
        }
    }
    // Joins: two ducts whose rectangles overlap or touch are joined, from where one centre
    // line comes nearest the crossing of the two (for parallel ducts, at each line's ends).
    for (i, (li, ri)) in ducts.iter().enumerate() {
        for (j, (lj, rj)) in ducts.iter().enumerate().skip(i + 1) {
            if !touch(*ri, *rj) {
                continue;
            }
            let candidates: Vec<Point> = if li.horizontal() == lj.horizontal() {
                vec![lj.a, lj.b, li.a, li.b]
            } else if li.horizontal() {
                vec![Point::new(lj.a.x, li.a.y)]
            } else {
                vec![Point::new(li.a.x, lj.a.y)]
            };
            let mut joins: Vec<(Point, Point)> = Vec::new();
            for x in candidates {
                let pj = lj.nearest(li.nearest(x));
                let pi = li.nearest(pj);
                if !joins
                    .iter()
                    .any(|(a, b)| a.distance(pi) < 1e-9 && b.distance(pj) < 1e-9)
                {
                    joins.push((pi, pj));
                }
            }
            for (pi, pj) in joins {
                let (ni, nj) = (add(&mut nodes, pi), add(&mut nodes, pj));
                edges.push((ni, nj, manhattan(pi, pj), None));
                if let Some(list) = on_line.get_mut(i) {
                    list.push(ni);
                }
                if let Some(list) = on_line.get_mut(j) {
                    list.push(nj);
                }
            }
        }
    }
    for (li, (line, _)) in ducts.iter().enumerate() {
        let Some(list) = on_line.get_mut(li) else { continue };
        list.sort_by(|&x, &y| {
            let (px, py) = (nodes.get(x).copied(), nodes.get(y).copied());
            let key = |p: Option<Point>| p.map(|p| line.along(p)).unwrap_or_default();
            key(px).total_cmp(&key(py))
        });
        for w in list.windows(2) {
            if let [x, y] = *w
                && let (Some(&px), Some(&py)) = (nodes.get(x), nodes.get(y))
            {
                edges.push((x, y, manhattan(px, py), Some(li)));
            }
        }
    }
    // Dijkstra from node 0 (a few dozen nodes: a plain scan is enough).
    let mut adjacent: Vec<Vec<(usize, f64, Option<usize>)>> = vec![Vec::new(); nodes.len()];
    for &(a, b, d, duct) in &edges {
        if let Some(list) = adjacent.get_mut(a) {
            list.push((b, d, duct));
        }
        if let Some(list) = adjacent.get_mut(b) {
            list.push((a, d, duct));
        }
    }
    let mut dist = vec![f64::INFINITY; nodes.len()];
    // The node each one was reached from, and the duct of that edge.
    let mut prev: Vec<Option<(usize, Option<usize>)>> = vec![None; nodes.len()];
    let mut done = vec![false; nodes.len()];
    if let Some(d) = dist.get_mut(0) {
        *d = 0.0;
    }
    loop {
        let next = dist
            .iter()
            .enumerate()
            .filter(|(i, d)| !done.get(*i).copied().unwrap_or(true) && d.is_finite())
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, d)| (i, *d));
        let Some((u, du)) = next else { break };
        if u == 1 {
            break;
        }
        if let Some(flag) = done.get_mut(u) {
            *flag = true;
        }
        for &(v, w, duct) in adjacent.get(u).map(Vec::as_slice).unwrap_or_default() {
            if let Some(dv) = dist.get_mut(v)
                && du + w < *dv
            {
                *dv = du + w;
                if let Some(pv) = prev.get_mut(v) {
                    *pv = Some((u, duct));
                }
            }
        }
    }
    let Some(length) = dist.get(1).copied().filter(|d| d.is_finite()) else {
        return (direct, Vec::new(), vec![from, to]);
    };
    // Walk back from `to`; a node is reached once, so the walk ends at `from`.
    let mut used: Vec<usize> = Vec::new();
    let mut points: Vec<Point> = vec![to];
    let mut at = 1;
    for _ in 0..nodes.len() {
        let Some(Some((before, duct))) = prev.get(at).copied() else {
            break;
        };
        if let Some(d) = duct
            && used.last() != Some(&d)
        {
            used.push(d);
        }
        if let Some(&p) = nodes.get(before) {
            points.push(p);
        }
        at = before;
    }
    used.reverse();
    points.reverse();
    used.dedup();
    let mut seen = Vec::new();
    used.retain(|d| {
        let first = !seen.contains(d);
        seen.push(*d);
        first
    });
    (length, used, points)
}

/// The device tags at the two ends of `w` on `page`, when both are pins of tagged symbols.
fn end_tags<'p>(page: &'p crate::project::Page, w: &crate::project::Wire) -> Option<(&'p DeviceTag, &'p DeviceTag)> {
    let tag_of = |e: &Endpoint| match e {
        Endpoint::Pin { item, .. } => page.symbol(item).and_then(|s| s.tag.as_ref()),
        Endpoint::Point { .. } => None,
    };
    Some((tag_of(&w.from)?, tag_of(&w.to)?))
}

/// The middle of a panel device's outline.
fn middle(item: &PanelItem) -> Option<Point> {
    let (min, max) = item.device_bounds()?;
    Some(Point::new((min.x + max.x) / 2.0, (min.y + max.y) / 2.0))
}

/// A wire's estimated length from a panel layout.
#[derive(Debug, Clone, PartialEq)]
pub struct WireLength {
    /// The page the wire is drawn on (its id) and the wire's id there.
    pub page: String,
    pub wire: String,
    /// The devices at its two ends.
    pub from: DeviceTag,
    pub to: DeviceTag,
    /// The panel both devices are placed on (its id).
    pub panel: String,
    /// The length in mm, the reserve included.
    pub length: f64,
}

/// A wire whose two devices sit on one panel: its page, the wire, its two devices, the panel and
/// the middles of the two devices there.
type Placed<'p> = (
    &'p crate::project::Page,
    &'p crate::project::Wire,
    &'p DeviceTag,
    &'p DeviceTag,
    &'p Panel,
    Point,
    Point,
);

/// Every wire whose two ends are on pins of tagged symbols whose devices are placed on one
/// panel (with `only`, that panel), with where; and how many other wires there are. Overview
/// pages are left out.
fn placed_wires<'p>(project: &'p Project, only: Option<&str>) -> (Vec<Placed<'p>>, usize) {
    // Where each device sits: its panel and the middle of its outline.
    let mut placed: BTreeMap<&DeviceTag, Vec<(&Panel, Point)>> = BTreeMap::new();
    for panel in project.panels.iter().filter(|p| only.is_none_or(|id| p.id == id)) {
        for item in &panel.items {
            if let (PanelItem::Device { tag, .. }, Some(at)) = (item, middle(item)) {
                placed.entry(tag).or_default().push((panel, at));
            }
        }
    }
    let mut out = Vec::new();
    let mut unmeasured = 0;
    for page in project.pages.iter().filter(|p| !p.overview) {
        for w in &page.wires {
            let Some((from, to)) = end_tags(page, w) else {
                unmeasured += 1;
                continue;
            };
            let on_one = placed.get(from).and_then(|a| {
                a.iter().find_map(|(panel, pa)| {
                    let b = placed.get(to)?;
                    let (_, pb) = b.iter().find(|(other, _)| other.id == panel.id)?;
                    Some((*panel, *pa, *pb))
                })
            });
            let Some((panel, pa, pb)) = on_one else {
                unmeasured += 1;
                continue;
            };
            out.push((page, w, from, to, panel, pa, pb));
        }
    }
    (out, unmeasured)
}

/// Every wire whose two ends are on pins of tagged symbols whose devices are placed on one
/// panel, with its length from that panel ([`route_length`] between the devices' middles) and
/// `reserve` mm added; with `only`, on that panel alone (devices on several panels are measured
/// on the first that has both). Overview pages are left out, as the wire list leaves them out.
/// The second value counts the wires that could not be measured (an end that is no device's
/// pin, or devices not on one panel).
pub fn wire_lengths(project: &Project, reserve: f64, only: Option<&str>) -> (Vec<WireLength>, usize) {
    let (placed, unmeasured) = placed_wires(project, only);
    let out = placed
        .into_iter()
        .map(|(page, w, from, to, panel, pa, pb)| WireLength {
            page: page.id.clone(),
            wire: w.id.clone(),
            from: from.clone(),
            to: to.clone(),
            panel: panel.id.clone(),
            length: route_length(panel, pa, pb) + reserve,
        })
        .collect();
    (out, unmeasured)
}

/// The depth (mm) taken for a wire duct when none is given: the common 60 mm.
pub const DUCT_DEPTH: f64 = 60.0;
/// How full a duct may be before the project check warns: 70 %, leaving room to add wires.
pub const DUCT_FULL: f64 = 0.7;
/// The cross-section (mm²) taken for a wire that has none, or one that cannot be read.
pub const GUESSED_SECTION: f64 = 1.5;

/// Outer diameters (mm) of single-core PVC wire (H05V-K, H07V-K) by cross-section (mm²).
const OUTER: [(f64, f64); 14] = [
    (0.5, 2.1),
    (0.75, 2.3),
    (1.0, 2.5),
    (1.5, 2.9),
    (2.5, 3.5),
    (4.0, 4.2),
    (6.0, 4.8),
    (10.0, 6.1),
    (16.0, 7.2),
    (25.0, 9.0),
    (35.0, 10.4),
    (50.0, 12.3),
    (70.0, 14.2),
    (95.0, 16.4),
];

/// The outer diameter (mm) of a single-core PVC wire of `section` mm²: from the usual sizes,
/// in between them on a straight line, and beyond them in proportion to the conductor's
/// diameter.
pub fn outer_diameter(section: f64) -> f64 {
    let (Some(&(s0, d0)), Some(&(s1, d1))) = (OUTER.first(), OUTER.last()) else {
        return 0.0;
    };
    if section <= s0 {
        return d0 * (section.max(0.0) / s0).sqrt();
    }
    if section >= s1 {
        return d1 * (section / s1).sqrt();
    }
    OUTER
        .windows(2)
        .find_map(|w| match *w {
            [(a, da), (b, db)] if section <= b => Some(da + (db - da) * (section - a) / (b - a)),
            _ => None,
        })
        .unwrap_or(d1)
}

/// How full one wire duct is.
#[derive(Debug, Clone, PartialEq)]
pub struct DuctFill {
    /// The panel (its id) and the duct's number on it, from 1, as `panel show` numbers them.
    pub panel: String,
    pub duct: usize,
    /// The duct's inside across (its shorter side) and depth, in mm.
    pub width: f64,
    pub depth: f64,
    /// The wires that run along it, and how many of those had no cross-section that could be
    /// read ([`GUESSED_SECTION`] is taken for them). Cores of a cable whose outer diameter is
    /// known count among the wires but not among the guessed ones.
    pub wires: usize,
    pub guessed: usize,
    /// The cables along it taken by their own outer diameter ([`cable_diameters`]), each once
    /// however many of its cores run there.
    pub cables: usize,
    /// The space the wires take: the sum of their outer diameters' squares (mm²), as round
    /// wires lying side by side take a square each.
    pub area: f64,
}

impl DuctFill {
    /// How full the duct is: the wires' space over the duct's cross-section (1.0 is full).
    pub fn fill(&self) -> f64 {
        let room = self.width * self.depth;
        if room > 0.0 { self.area / room } else { 0.0 }
    }
}

/// The names of the property that gives a cable's outer diameter (mm), compared without case
/// and without a ` mm` after them.
const DIAMETER_KEYS: [&str; 7] = [
    "outer diameter",
    "outside diameter",
    "cable diameter",
    "diameter",
    "außendurchmesser",
    "aussendurchmesser",
    "ytre diameter",
];

/// Thickest cable taken (mm): a larger number is more likely a typing slip.
const MAX_CABLE: f64 = 200.0;

/// The outer diameter (mm) of each device that has one: its own `Outer diameter` property
/// (also `Cable diameter`, `Diameter`, `Außendurchmesser`, `Ytre diameter`, with or without
/// ` mm`), else its part's (from `parts`). Only a number above 0 and up to 200 mm counts. A
/// cable with one takes that much room in a duct ([`duct_fill`]) instead of its cores each.
pub fn cable_diameters(project: &Project, parts: &BTreeMap<String, Part>) -> BTreeMap<DeviceTag, f64> {
    let find = |props: &BTreeMap<String, String>| {
        props
            .iter()
            .filter(|(k, _)| {
                let k = k.trim().to_lowercase();
                let k = k.strip_suffix(" mm").unwrap_or(&k).trim_end();
                DIAMETER_KEYS.contains(&k)
            })
            .find_map(|(_, v)| crate::panel::leading_number(v).filter(|d| *d > 0.0 && *d <= MAX_CABLE))
    };
    project
        .devices
        .iter()
        .filter_map(|(tag, d)| {
            let own = find(&d.properties);
            let part = || {
                d.part
                    .as_ref()
                    .and_then(|id| parts.get(id))
                    .and_then(|p| find(&p.properties))
            };
            Some((tag.clone(), own.or_else(part)?))
        })
        .collect()
}

/// How full each wire duct on the panels is (with `only`, that panel's), from the wires that
/// [`wire_lengths`] measures: each runs along the ducts of its [`route`], and takes a square of
/// its outer diameter ([`outer_diameter`] of its cross-section). A wire that is a core of a
/// cable in `cables` (outer diameters by cable tag, from [`cable_diameters`]) takes no room of
/// its own: the cable takes a square of its diameter once in each duct a core of it runs
/// along. Ducts are `depth` mm deep. Every duct is listed, the empty ones too.
pub fn duct_fill(
    project: &Project,
    only: Option<&str>,
    depth: f64,
    cables: &BTreeMap<DeviceTag, f64>,
) -> Vec<DuctFill> {
    let mut out: Vec<DuctFill> = Vec::new();
    for panel in project.panels.iter().filter(|p| only.is_none_or(|id| p.id == id)) {
        for (n, (_, (min, max))) in ducts(panel).into_iter().enumerate() {
            out.push(DuctFill {
                panel: panel.id.clone(),
                duct: n + 1,
                width: (max.x - min.x).abs().min((max.y - min.y).abs()),
                depth,
                wires: 0,
                guessed: 0,
                cables: 0,
                area: 0.0,
            });
        }
    }
    // The cables already counted in each duct (index into `out`).
    let mut counted: BTreeSet<(usize, &DeviceTag)> = BTreeSet::new();
    let (placed, _) = placed_wires(project, only);
    for (_, w, _, _, panel, pa, pb) in placed {
        let cable = w.cable.as_ref().and_then(|c| Some((&c.cable, *cables.get(&c.cable)?)));
        let section = w.spec.section_mm2();
        let d = outer_diameter(section.unwrap_or(GUESSED_SECTION));
        for duct in route(panel, pa, pb).1 {
            let Some(n) = out.iter().position(|f| f.panel == panel.id && f.duct == duct + 1) else {
                continue;
            };
            let Some(f) = out.get_mut(n) else {
                continue;
            };
            f.wires += 1;
            match cable {
                Some((tag, cd)) => {
                    if counted.insert((n, tag)) {
                        f.cables += 1;
                        f.area += cd * cd;
                    }
                }
                None => {
                    f.guessed += usize::from(section.is_none());
                    f.area += d * d;
                }
            }
        }
    }
    out
}

/// The ways the wires of device `tag` run on panel `panel_id` ([`route_path`] between the two
/// devices' middles), for each wire [`wire_lengths`] measures there that has `tag` at one end.
pub fn device_routes(project: &Project, panel_id: &str, tag: &DeviceTag) -> Vec<Vec<Point>> {
    let (placed, _) = placed_wires(project, Some(panel_id));
    placed
        .into_iter()
        .filter(|(_, _, from, to, ..)| *from == tag || *to == tag)
        .map(|(_, _, _, _, panel, pa, pb)| route_path(panel, pa, pb))
        .collect()
}

/// The length of wire `wire_id` on page `page_id` alone, as [`wire_lengths`] gives it (no
/// reserve): `None` when the page is an overview, the wire is not there, an end is on no
/// tagged symbol's pin, or no panel holds both devices.
pub fn wire_length(project: &Project, page_id: &str, wire_id: &str) -> Option<WireLength> {
    let page = project.page(page_id).filter(|p| !p.overview)?;
    let w = page.wires.iter().find(|w| w.id == wire_id)?;
    let (from, to) = end_tags(page, w)?;
    project.panels.iter().find_map(|panel| {
        let (pa, pb) = (middle(panel.device(from)?)?, middle(panel.device(to)?)?);
        Some(WireLength {
            page: page.id.clone(),
            wire: w.id.clone(),
            from: from.clone(),
            to: to.clone(),
            panel: panel.id.clone(),
            length: route_length(panel, pa, pb),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duct(x0: f64, y0: f64, x1: f64, y1: f64) -> PanelItem {
        PanelItem::Duct {
            min: Point::new(x0, y0),
            max: Point::new(x1, y1),
        }
    }

    /// Wires between devices on one panel are measured, with the reserve; the rest are
    /// counted.
    #[test]
    fn wires_between_placed_devices_are_measured() -> crate::Result<()> {
        use crate::project::{Page, PlacedSymbol, Wire};
        let tag = |t: &str| DeviceTag::parse(t);
        let symbol = |id: &str, t: Option<DeviceTag>| PlacedSymbol {
            id: id.into(),
            symbol: "wc.coil".into(),
            at: Point::default(),
            rotation: Default::default(),
            mirror: false,
            tag: t,
        };
        let pin = |item: &str| Endpoint::Pin {
            item: item.into(),
            pin: "A1".into(),
        };
        let wire = |id: &str, from: Endpoint, to: Endpoint| Wire {
            id: id.into(),
            from,
            to,
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        };
        let mut p = Project::new("x");
        let mut page = Page::new("p1", "1", "Control");
        page.symbols = vec![
            symbol("s1", Some(tag("-K1")?)),
            symbol("s2", Some(tag("-K2")?)),
            symbol("s3", Some(tag("-K3")?)),
        ];
        page.wires = vec![
            wire("w1", pin("s1"), pin("s2")),
            wire("w2", pin("s1"), pin("s3")),
            wire(
                "w3",
                pin("s1"),
                Endpoint::Point {
                    at: Point::new(5.0, 5.0),
                },
            ),
        ];
        p.pages.push(page);
        let mut panel = Panel::new("panel1", "Main", 600.0, 800.0);
        for (t, x) in [("-K1", 100.0), ("-K2", 380.0)] {
            panel.items.push(PanelItem::Device {
                tag: tag(t)?,
                at: Point::new(x, 280.0),
                width: 20.0,
                height: 40.0,
                rotation: Default::default(),
            });
        }
        panel.items.push(duct(0.0, 180.0, 600.0, 220.0));
        p.panels.push(panel);
        let (lengths, unmeasured) = wire_lengths(&p, 150.0, None);
        // Middles at (110, 300) and (390, 300): up 100, along 280, down 100, and 150 reserve.
        assert_eq!(lengths.len(), 1);
        let w = &lengths[0];
        assert_eq!((w.wire.as_str(), w.panel.as_str()), ("w1", "panel1"));
        assert_eq!(
            (w.from.to_string(), w.to.to_string()),
            ("-K1".to_owned(), "-K2".to_owned())
        );
        assert!((w.length - 630.0).abs() < 1e-9, "{}", w.length);
        // -K3 is on no panel, and w3 ends in a junction.
        assert_eq!(unmeasured, 2);
        // One wire alone gives the same, without the reserve.
        let one = wire_length(&p, "p1", "w1").ok_or(crate::Error::Invalid("w1".into()))?;
        assert!((one.length - 480.0).abs() < 1e-9, "{}", one.length);
        assert!(wire_length(&p, "p1", "w2").is_none());
        assert!(wire_length(&p, "p1", "w3").is_none());
        Ok(())
    }

    #[test]
    fn a_wire_runs_into_the_duct_along_it_and_out() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        // No duct: straight across in right angles.
        let (a, b) = (Point::new(100.0, 100.0), Point::new(400.0, 300.0));
        assert!((route_length(&panel, a, b) - 500.0).abs() < 1e-9);
        // A horizontal duct at y = 200 (centre line), 40 mm tall: up 100 from `a`, along 300,
        // down 100 to `b`: the same as straight, and so it is the duct's length.
        panel.items.push(duct(50.0, 180.0, 550.0, 220.0));
        assert!((route_length(&panel, a, b) - 500.0).abs() < 1e-9);
        // Two devices below the duct both go up into it and back down.
        let (c, d) = (Point::new(100.0, 300.0), Point::new(400.0, 300.0));
        assert!((route_length(&panel, c, d) - (100.0 + 300.0 + 100.0)).abs() < 1e-9);
    }

    #[test]
    fn ducts_that_touch_are_joined() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        // A horizontal duct at the top (centre y = 20) and a vertical one down the left side
        // (centre x = 20), butting onto it.
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        panel.items.push(duct(0.0, 40.0, 40.0, 800.0));
        // a goes up 80 into the top duct (nearer than the side one), left 480 to (20, 20), 20
        // across the join into the side duct, down 660 to (20, 700) and right 80 to b, which
        // the side duct is nearest: 1320. Straight across would be 1000.
        let (a, b) = (Point::new(500.0, 100.0), Point::new(100.0, 700.0));
        assert!(
            (route_length(&panel, a, b) - 1320.0).abs() < 1e-6,
            "{}",
            route_length(&panel, a, b)
        );
        // Two ducts that do not meet: a wire between them goes straight across.
        let mut apart = Panel::new("p2", "Apart", 600.0, 800.0);
        apart.items.push(duct(0.0, 0.0, 200.0, 40.0));
        apart.items.push(duct(400.0, 700.0, 600.0, 740.0));
        let (e, f) = (Point::new(100.0, 100.0), Point::new(500.0, 650.0));
        assert!((route_length(&apart, e, f) - 950.0).abs() < 1e-9);
    }

    /// Parallel ducts that overlap are joined at both ends; ducts whose corners touch are
    /// joined although their centre lines do not meet.
    #[test]
    fn every_join_of_touching_ducts_is_kept() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        panel.items.push(duct(0.0, 100.0, 600.0, 140.0));
        panel.items.push(duct(0.0, 120.0, 600.0, 160.0));
        // a, above, goes 40 into the upper duct (line y 120) and b, below, comes 40 out of the
        // lower one (line y 140): 100 along to the ends at x 600, 20 across, 100 back: 300.
        // With only the join at x 0 it would be 1100.
        let (a, b) = (Point::new(500.0, 80.0), Point::new(500.0, 180.0));
        assert!(
            (route_length(&panel, a, b) - 300.0).abs() < 1e-6,
            "{}",
            route_length(&panel, a, b)
        );
        // Only one end joins when the lower duct is short: the way round through it.
        let mut one = Panel::new("p2", "One", 600.0, 800.0);
        one.items.push(duct(0.0, 100.0, 600.0, 140.0));
        one.items.push(duct(0.0, 120.0, 200.0, 160.0));
        // a takes the upper duct (40 up), b (at 100, 180) the lower one (40 up to y 140): the
        // join at x 0 or x 200: from (500, 120) left to (200, 120), 20 down, left 100 to b's
        // (100, 140), 40 out: 40 + 300 + 20 + 100 + 40 = 500.
        let (c, d) = (Point::new(500.0, 80.0), Point::new(100.0, 180.0));
        assert!(
            (route_length(&one, c, d) - 500.0).abs() < 1e-6,
            "{}",
            route_length(&one, c, d)
        );
        // Corner contact: a horizontal duct ending at x 500 and a vertical one starting at
        // its corner (500, 140).
        let mut corner = Panel::new("p3", "Corner", 600.0, 800.0);
        corner.items.push(duct(100.0, 100.0, 500.0, 140.0));
        corner.items.push(duct(500.0, 140.0, 540.0, 700.0));
        // 80 up, 100 along to (500, 120), 40 to (520, 140), 460 down, 70 out: 750.
        let (e, f) = (Point::new(400.0, 200.0), Point::new(450.0, 600.0));
        assert!(
            (route_length(&corner, e, f) - 750.0).abs() < 1e-6,
            "{}",
            route_length(&corner, e, f)
        );
        // Its path turns at the contact point (500, 140), inside the ducts, not at (520, 120).
        let path = route_path(&corner, e, f);
        assert!(path.contains(&Point::new(500.0, 140.0)), "{path:?}");
        assert!(!path.contains(&Point::new(520.0, 120.0)), "{path:?}");
        // A duct on its own beside the join, which neither end takes, does not change that.
        corner.items.push(duct(510.0, 100.0, 530.0, 130.0));
        assert!((route_length(&corner, e, f) - 750.0).abs() < 1e-6);
        let path = route_path(&corner, e, f);
        assert!(path.contains(&Point::new(500.0, 140.0)), "{path:?}");
        assert!(!path.contains(&Point::new(520.0, 120.0)), "{path:?}");
    }

    #[test]
    fn the_corner_join_is_taken_when_it_is_shortest() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        panel.items.push(duct(0.0, 40.0, 40.0, 800.0));
        // a just below the top duct at the right, b beside the side duct at the bottom: up 30,
        // left 480 to (20, 20), 20 across the join, down 700 to (20, 740), right 30: 1260.
        let (a, b) = (Point::new(500.0, 50.0), Point::new(50.0, 740.0));
        assert!(
            (route_length(&panel, a, b) - 1260.0).abs() < 1e-6,
            "{}",
            route_length(&panel, a, b)
        );
        // Two devices beside the same duct take it, not the other.
        let (c, d) = (Point::new(100.0, 60.0), Point::new(400.0, 60.0));
        assert!((route_length(&panel, c, d) - (40.0 + 300.0 + 40.0)).abs() < 1e-6);
    }

    #[test]
    fn a_route_names_the_ducts_it_runs_along() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        let (a, b) = (Point::new(500.0, 100.0), Point::new(100.0, 700.0));
        assert_eq!(route(&panel, a, b), (1000.0, vec![]));
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        panel.items.push(duct(0.0, 40.0, 40.0, 800.0));
        let (length, used) = route(&panel, a, b);
        assert!((length - 1320.0).abs() < 1e-6, "{length}");
        assert_eq!(used, [0, 1]);
        // Back the other way: the same ducts, in the order it meets them.
        assert_eq!(route(&panel, b, a).1, [1, 0]);
        assert_eq!(route(&panel, a, Point::new(300.0, 100.0)).1, [0]);
    }

    #[test]
    fn outer_diameters_follow_the_usual_wire_sizes() {
        assert!((outer_diameter(1.5) - 2.9).abs() < 1e-9);
        assert!((outer_diameter(2.0) - 3.2).abs() < 1e-9, "{}", outer_diameter(2.0));
        assert!((outer_diameter(0.125) - 1.05).abs() < 1e-9);
        assert!((outer_diameter(380.0) - 32.8).abs() < 1e-9);
        assert_eq!(outer_diameter(-1.0), 0.0);
    }

    #[test]
    fn ducts_are_as_full_as_the_wires_along_them() -> crate::Result<()> {
        use crate::project::{Page, PlacedSymbol, Wire};
        let tag = |t: &str| DeviceTag::parse(t);
        let symbol = |id: &str, t: &str| -> crate::Result<PlacedSymbol> {
            Ok(PlacedSymbol {
                id: id.into(),
                symbol: "wc.coil".into(),
                at: Point::default(),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag(t)?),
            })
        };
        let wire = |id: &str, from: &str, to: &str, section: Option<&str>| Wire {
            id: id.into(),
            from: Endpoint::Pin {
                item: from.into(),
                pin: "A1".into(),
            },
            to: Endpoint::Pin {
                item: to.into(),
                pin: "A1".into(),
            },
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: crate::project::WireSpec {
                section: section.map(Into::into),
                ..Default::default()
            },
        };
        let mut p = Project::new("x");
        let mut page = Page::new("p1", "1", "Control");
        page.symbols = vec![symbol("s1", "-K1")?, symbol("s2", "-K2")?, symbol("s3", "-K3")?];
        page.wires = vec![
            // Along the top duct only.
            wire("w1", "s1", "s2", Some("2.5 mm²")),
            // Along the top duct and down the side one; no section, so 1.5 mm² is taken.
            wire("w2", "s1", "s3", None),
        ];
        p.pages.push(page);
        let mut panel = Panel::new("panel1", "Main", 600.0, 800.0);
        for (t, x, y) in [("-K1", 490.0, 80.0), ("-K2", 290.0, 80.0), ("-K3", 90.0, 680.0)] {
            panel.items.push(PanelItem::Device {
                tag: tag(t)?,
                at: Point::new(x, y),
                width: 20.0,
                height: 40.0,
                rotation: Default::default(),
            });
        }
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        panel.items.push(duct(0.0, 40.0, 40.0, 800.0));
        // A third duct no wire runs along.
        panel.items.push(duct(560.0, 400.0, 600.0, 800.0));
        p.panels.push(panel);
        let fill = duct_fill(&p, None, DUCT_DEPTH, &BTreeMap::new());
        assert_eq!(fill.len(), 3);
        let [top, side, empty] = &fill[..] else {
            unreachable!("three ducts");
        };
        assert_eq!((top.duct, top.wires, top.guessed, top.width), (1, 2, 1, 40.0));
        assert!((top.area - (3.5 * 3.5 + 2.9 * 2.9)).abs() < 1e-9, "{}", top.area);
        assert!((top.fill() - top.area / 2400.0).abs() < 1e-12);
        assert_eq!((side.duct, side.wires, side.guessed), (2, 1, 1));
        assert!((side.area - 2.9 * 2.9).abs() < 1e-9);
        assert_eq!((empty.duct, empty.wires, empty.fill()), (3, 0, 0.0));
        assert!(duct_fill(&p, Some("other"), DUCT_DEPTH, &BTreeMap::new()).is_empty());
        // -K1's two wires, from its middle (500, 100); -K3 has one.
        let routes = device_routes(&p, "panel1", &tag("-K1")?);
        assert_eq!(routes.len(), 2);
        assert!(routes.iter().all(|r| r.first() == Some(&Point::new(500.0, 100.0))));
        assert_eq!(device_routes(&p, "panel1", &tag("-K3")?).len(), 1);
        assert!(device_routes(&p, "other", &tag("-K1")?).is_empty());
        Ok(())
    }

    /// A cable with a known outer diameter takes that room once per duct, not its cores each.
    #[test]
    fn a_cable_takes_its_own_room_in_a_duct() -> crate::Result<()> {
        use crate::project::{CableCore, Device, Page, PlacedSymbol, Wire};
        let tag = |t: &str| DeviceTag::parse(t);
        let symbol = |id: &str, t: &str| -> crate::Result<PlacedSymbol> {
            Ok(PlacedSymbol {
                id: id.into(),
                symbol: "wc.coil".into(),
                at: Point::default(),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag(t)?),
            })
        };
        let wire = |id: &str, pin: &str, cable: Option<(&str, &str)>| -> crate::Result<Wire> {
            Ok(Wire {
                id: id.into(),
                from: Endpoint::Pin {
                    item: "s1".into(),
                    pin: pin.into(),
                },
                to: Endpoint::Pin {
                    item: "s2".into(),
                    pin: pin.into(),
                },
                via: Vec::new(),
                number: None,
                potential: None,
                cable: match cable {
                    Some((c, core)) => Some(CableCore {
                        cable: tag(c)?,
                        core: core.into(),
                    }),
                    None => None,
                },
                route: Default::default(),
                spec: crate::project::WireSpec {
                    section: Some("1.5".into()),
                    ..Default::default()
                },
            })
        };
        let mut p = Project::new("x");
        let mut page = Page::new("p1", "1", "Control");
        page.symbols = vec![symbol("s1", "-K1")?, symbol("s2", "-K2")?];
        page.wires = vec![
            wire("w1", "A1", Some(("-W1", "1")))?,
            wire("w2", "A2", Some(("-W1", "2")))?,
            wire("w3", "13", Some(("-W2", "1")))?,
            wire("w4", "14", None)?,
        ];
        p.pages.push(page);
        let mut panel = Panel::new("panel1", "Main", 600.0, 800.0);
        for (t, x) in [("-K1", 490.0), ("-K2", 290.0)] {
            panel.items.push(PanelItem::Device {
                tag: tag(t)?,
                at: Point::new(x, 80.0),
                width: 20.0,
                height: 40.0,
                rotation: Default::default(),
            });
        }
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        p.panels.push(panel);
        // -W1's part says 9.6 mm; -W2 has no diameter, so its core counts as a wire.
        let mut part = Part {
            id: "olflex".into(),
            ..Default::default()
        };
        part.properties.insert("Outer diameter".into(), "9,6 mm".into());
        let parts = BTreeMap::from([(part.id.clone(), part)]);
        p.devices.insert(
            tag("-W1")?,
            Device {
                part: Some("olflex".into()),
                ..Default::default()
            },
        );
        p.devices.insert(tag("-W2")?, Device::default());
        let cables = cable_diameters(&p, &parts);
        assert_eq!(cables, BTreeMap::from([(tag("-W1")?, 9.6)]));
        let fill = duct_fill(&p, None, DUCT_DEPTH, &cables);
        let [top] = &fill[..] else {
            unreachable!("one duct");
        };
        assert_eq!((top.wires, top.cables, top.guessed), (4, 1, 0));
        assert!((top.area - (9.6 * 9.6 + 2.0 * 2.9 * 2.9)).abs() < 1e-9, "{}", top.area);
        // The device's own property wins over its part's; a nonsense value is not taken.
        if let Some(d) = p.devices.get_mut(&tag("-W1")?) {
            d.properties.insert("Cable diameter mm".into(), "12".into());
        }
        if let Some(d) = p.devices.get_mut(&tag("-W2")?) {
            d.properties.insert("Diameter".into(), "0".into());
        }
        assert_eq!(cable_diameters(&p, &parts), BTreeMap::from([(tag("-W1")?, 12.0)]));
        // Every name is read with ` mm` after it too.
        for key in DIAMETER_KEYS {
            if let Some(d) = p.devices.get_mut(&tag("-W2")?) {
                d.properties.clear();
                d.properties.insert(format!("{key} mm").to_uppercase(), "7".into());
            }
            assert_eq!(cable_diameters(&p, &parts).get(&tag("-W2")?), Some(&7.0), "{key}");
        }
        // Without diameters every core counts by its cross-section, as before.
        let plain = duct_fill(&p, None, DUCT_DEPTH, &BTreeMap::new());
        assert_eq!((plain[0].wires, plain[0].cables), (4, 0));
        assert!((plain[0].area - 4.0 * 2.9 * 2.9).abs() < 1e-9);
        Ok(())
    }

    #[test]
    fn a_route_s_path_runs_in_right_angles_through_the_ducts() {
        let mut panel = Panel::new("p1", "Main", 600.0, 800.0);
        let (a, b) = (Point::new(500.0, 100.0), Point::new(100.0, 700.0));
        // No ducts: across, then down.
        assert_eq!(route_path(&panel, a, b), [a, Point::new(100.0, 100.0), b]);
        panel.items.push(duct(0.0, 0.0, 600.0, 40.0));
        panel.items.push(duct(0.0, 40.0, 40.0, 800.0));
        // Up into the top duct, along it to the corner, down the side duct and out.
        let path = route_path(&panel, a, b);
        let length: f64 = path.windows(2).map(|w| manhattan(w[0], w[1])).sum();
        assert!((length - 1320.0).abs() < 1e-6, "{path:?}");
        assert_eq!(path.first(), Some(&a));
        assert_eq!(path.last(), Some(&b));
        assert!(path.contains(&Point::new(500.0, 20.0)), "{path:?}");
        assert!(path.contains(&Point::new(20.0, 700.0)), "{path:?}");
        for w in path.windows(2) {
            assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{path:?}");
            assert!(w[0] != w[1], "{path:?}");
        }
    }
}
