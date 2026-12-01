//! Schematic pages generated from a table: one copy of a macro per row, each row's cells filling
//! the macro's placeholders (`wiringcraft-cli macro generate`).
//!
//! The table's first row names its columns. A column named like a declared placeholder (case
//! ignored) fills it; a column [`SET_COLUMN`] picks the row's value set, unless the macro
//! declares a placeholder of that name. A column [`PAGE_COLUMN`] (again unless a placeholder
//! has that name) titles the pages: a row whose page differs from the row before starts a new
//! page. A column [`MACRO_COLUMN`] (again unless a placeholder has that name) picks another
//! macro for its row; with it, the other columns may be placeholders of any macro, and a value
//! for a placeholder the row's macro lacks is refused when the rows are applied. Without it any
//! other column is refused, so a typo is not ignored.
//! A [`MacroRule`] picks the macro of a row that names none from another column's value; a
//! column a rule reads is taken like a [`MACRO_COLUMN`]'s other columns, and its value goes
//! only to a macro that has a placeholder of that name.
//! An empty cell gives no value: the value set's or the default applies.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{Align, Shape};
use crate::geom::{Point, bounds_of};
use crate::macros::{Macro, key};
use crate::project::{Endpoint, FRAME_MARGIN, Page, PageSize, Project, natural_key};
use crate::symbol::Symbol;
use crate::{Error, Result};

/// The column that names a row's value set.
pub const SET_COLUMN: &str = "set";
/// The column that names the page a row goes on (its title).
pub const PAGE_COLUMN: &str = "page";
/// The column that names the macro a row places, instead of the one the table drives.
pub const MACRO_COLUMN: &str = "macro";
/// Distance kept from the page frame, in millimetres.
pub const INSET: f64 = 10.0;
/// Distance kept between two copies, in millimetres.
pub const GAP: f64 = 10.0;
/// Copies are placed with their anchor on this grid, in millimetres.
pub const GRID: f64 = 5.0;

/// One row of the table: the line or worksheet row it came from, its value set, the page
/// title it goes under and its values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableRow {
    pub line: usize,
    pub set: Option<String>,
    /// The page title from the [`PAGE_COLUMN`]; `None` keeps the row on the page before.
    pub page: Option<String>,
    /// The macro from the [`MACRO_COLUMN`], or else from the first [`MacroRule`] it matches;
    /// `None` places the macro the table drives.
    pub r#macro: Option<String>,
    pub values: BTreeMap<String, String>,
    /// Values of the columns a [`MacroRule`] reads: a macro without a placeholder of that name
    /// is not given them, as they are there to choose the macro.
    pub chooses: BTreeSet<String>,
}

/// A rule picking the macro of a row that names none: the row places `MacroRule::macro`
/// when its [`MacroRule::column`] holds [`MacroRule::value`] (case and spaces around both
/// ignored). The first rule a row matches wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroRule {
    pub column: String,
    pub value: String,
    pub r#macro: String,
}

impl MacroRule {
    /// Read a rule written `column=value:macro` (the macro after the last `:`, the column
    /// before the first `=`, so a value may hold either).
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || {
            Error::Invalid(format!(
                "rule {text:?}: write it as column=value:macro, e.g. type=VFD:motor.vfd"
            ))
        };
        let (when, r#macro) = text.rsplit_once(':').ok_or_else(bad)?;
        let (column, value) = when.split_once('=').ok_or_else(bad)?;
        let (column, value, r#macro) = (column.trim(), value.trim(), r#macro.trim());
        if column.is_empty() || value.is_empty() || r#macro.is_empty() {
            return Err(bad());
        }
        Ok(Self {
            column: column.to_owned(),
            value: value.to_owned(),
            r#macro: r#macro.to_owned(),
        })
    }
}

/// What a column of the table fills.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Column {
    Placeholder(String),
    Set,
    Page,
    Macro,
    /// With a [`MACRO_COLUMN`]: a column that is not a placeholder of the macro the table
    /// drives, perhaps one of a macro a row names.
    Other(String),
    /// A column without a name: its cells must be empty.
    Unnamed,
}

/// Read `cells` (the header row first) as the rows of a table driving `m`. `lines` gives the
/// line or worksheet row of each of `cells` for messages (row `i` is line `i + 1` without it).
pub fn rows_from_table(m: &Macro, cells: &[Vec<String>], lines: &[usize]) -> Result<Vec<TableRow>> {
    rows_from_table_ruled(m, cells, lines, &[])
}

/// [`rows_from_table`], with `rules` picking the macro of each row that names none in a
/// [`MACRO_COLUMN`]. A rule whose column the table lacks is refused.
pub fn rows_from_table_ruled(
    m: &Macro,
    cells: &[Vec<String>],
    lines: &[usize],
    rules: &[MacroRule],
) -> Result<Vec<TableRow>> {
    let line = |i: usize| lines.get(i).copied().unwrap_or(i + 1);
    // Escaped: a macro's name comes from its file and could hold control characters.
    let bad = |why: String| Err(Error::Invalid(format!("macro {:?}: {why}", m.name)));
    let Some((header, body)) = cells.split_first() else {
        return bad("the table is empty; its first row names the placeholders".into());
    };
    let placeholder = |name: &str| m.placeholders.iter().find(|p| key(&p.name) == key(name));
    let picks_macros = !rules.is_empty()
        || placeholder(MACRO_COLUMN).is_none() && header.iter().any(|n| key(n.trim()) == MACRO_COLUMN);
    // The column each rule reads, by its place in the header.
    let mut ruled = Vec::with_capacity(rules.len());
    for rule in rules {
        let Some(at) = header.iter().position(|n| key(n) == key(&rule.column)) else {
            return bad(format!(
                "rule {:?}: the table has no column {:?}",
                format!("{}={}:{}", rule.column, rule.value, rule.r#macro),
                rule.column
            ));
        };
        ruled.push(at);
    }
    let mut columns = Vec::with_capacity(header.len());
    let mut seen = BTreeSet::new();
    for name in header {
        let name = name.trim();
        let column = if name.is_empty() {
            Column::Unnamed
        } else if let Some(p) = placeholder(name) {
            Column::Placeholder(p.name.clone())
        } else if key(name) == SET_COLUMN {
            Column::Set
        } else if key(name) == PAGE_COLUMN {
            Column::Page
        } else if key(name) == MACRO_COLUMN {
            Column::Macro
        } else if picks_macros {
            Column::Other(name.to_owned())
        } else {
            // Quoted as the column is, so a control character in a name is shown escaped.
            let known: Vec<String> = m.placeholders.iter().map(|p| format!("{:?}", p.name)).collect();
            let has = if known.is_empty() {
                "it has no placeholders".to_owned()
            } else {
                format!("it has {}", known.join(", "))
            };
            return bad(format!(
                "line {}: column {name:?} is not one of its placeholders ({has}; a column \"{SET_COLUMN}\" picks the value set, a column \"{PAGE_COLUMN}\" the page, a column \"{MACRO_COLUMN}\" another macro)",
                line(0)
            ));
        };
        if column != Column::Unnamed && !seen.insert(key(name)) {
            return bad(format!("line {}: the table has two columns {name:?}", line(0)));
        }
        columns.push(column);
    }
    if body.is_empty() {
        return bad("the table has no rows below its header".into());
    }
    let mut rows = Vec::with_capacity(body.len());
    for (i, cells) in body.iter().enumerate() {
        let n = line(i + 1);
        let mut row = TableRow {
            line: n,
            ..TableRow::default()
        };
        for (c, cell) in cells.iter().enumerate() {
            let value = cell.trim();
            if value.is_empty() {
                continue;
            }
            match columns.get(c) {
                Some(Column::Placeholder(name) | Column::Other(name)) => {
                    row.values.insert(name.clone(), value.to_owned());
                    if ruled.contains(&c) {
                        row.chooses.insert(name.clone());
                    }
                }
                Some(Column::Macro) => row.r#macro = Some(value.to_owned()),
                Some(Column::Set) => row.set = Some(value.to_owned()),
                Some(Column::Page) => row.page = Some(value.to_owned()),
                Some(Column::Unnamed) | None => {
                    return bad(format!(
                        "line {n}: cell {} has a value but its column has no name",
                        c + 1
                    ));
                }
            }
        }
        if row.r#macro.is_none() {
            let cell = |at: usize| cells.get(at).map(|v| key(v)).unwrap_or_default();
            row.r#macro = rules
                .iter()
                .zip(&ruled)
                .find(|(rule, at)| cell(**at) == key(&rule.value))
                .map(|(rule, _)| rule.r#macro.clone());
        }
        rows.push(row);
    }
    Ok(rows)
}

/// The page title each row asks for ([`TableRow::page`]), as [`generate_titled`] takes them.
pub fn row_pages(rows: &[TableRow]) -> Vec<Option<String>> {
    rows.iter().map(|r| r.page.clone()).collect()
}

/// The macro as each row gives it ([`Macro::apply`]), with the row's value set or else
/// `default_set`. The first row that cannot be applied is an error naming its line.
pub fn apply_rows(m: &Macro, rows: &[TableRow], default_set: Option<&str>) -> Result<Vec<Macro>> {
    apply_rows_with(m, rows, default_set, |name| {
        Err(Error::Invalid(format!("no macro {name:?} to pick")))
    })
}

/// [`apply_rows`], with a row's [`MACRO_COLUMN`] naming the macro it places, found by
/// `find` (each name once; names alike but for case and spaces around them are one). A row
/// that names no macro places `m`; `default_set` applies to the rows that place `m` only, as
/// another macro has value sets of its own. The first row that cannot be applied, or whose macro cannot be
/// found, is an error naming its line.
pub fn apply_rows_with(
    m: &Macro,
    rows: &[TableRow],
    default_set: Option<&str>,
    mut find: impl FnMut(&str) -> Result<Macro>,
) -> Result<Vec<Macro>> {
    let mut found: BTreeMap<String, Macro> = BTreeMap::new();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let at = |err: Error| Error::Invalid(format!("line {}: {err}", row.line));
        let picked = match row.r#macro.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => match found.entry(key(name)) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(find(name).map_err(at)?),
            },
            None => m,
        };
        // A row that names the macro the table drives is one that names none.
        let set = if picked == m {
            row.set.as_deref().or(default_set)
        } else {
            row.set.as_deref()
        };
        // What only chooses the macro goes to one that has a placeholder of its name.
        let mut values = row.values.clone();
        values.retain(|name, _| {
            !row.chooses.contains(name) || picked.placeholders.iter().any(|p| key(&p.name) == key(name))
        });
        out.push(picked.apply(set, &values).map_err(at)?);
    }
    Ok(out)
}

/// The box round everything the copies draw, so one pitch fits each of them: their symbols
/// (through `symbol`, a missing one as [`Symbol::unknown_bounds`]) with their pins, their wires'
/// free ends and bends, and their drawings, texts as wide as they are drawn (their filled-in
/// values can differ from copy to copy), and the cross-reference lines a coil lists its
/// contacts on ([`crate::xref`]).
pub fn extent(copies: &[Macro], symbol: impl Fn(&str) -> Option<Symbol>) -> (Point, Point) {
    extent_with(copies, &symbol, WIDEST_LOCATION)
}

/// [`extent`], with contact lines measured as showing `location` (the widest location the
/// copies' pages can give).
fn extent_with(copies: &[Macro], symbol: &impl Fn(&str) -> Option<Symbol>, location: &str) -> (Point, Point) {
    let mut pts = Vec::new();
    for m in copies {
        for s in &m.symbols {
            match symbol(&s.symbol) {
                Some(def) => {
                    pts.push(s.at);
                    if let Some(tag) = &s.tag {
                        tag_points(s, &def, tag, &mut pts);
                    }
                    for g in &def.graphics {
                        drawn_points(&g.placed(s.at, s.rotation, s.mirror), &mut pts);
                    }
                    pts.extend(def.pins.iter().map(|pin| s.at + pin.at.transform(s.rotation, s.mirror)));
                    xref_points(m, s, &def, symbol, location, &mut pts);
                }
                None => {
                    let (a, b) = Symbol::unknown_bounds(s.at);
                    pts.extend([a, b]);
                }
            }
        }
        for w in &m.wires {
            for end in [&w.from, &w.to] {
                if let Endpoint::Point { at } = end {
                    pts.push(*at);
                }
            }
            pts.extend(w.via.iter().copied());
            wire_label_points(m, w, symbol, &mut pts);
        }
        for g in &m.graphics {
            drawn_points(g, &mut pts);
        }
    }
    if pts.is_empty() {
        pts.extend(copies.first().map(|m| m.anchor));
    }
    bounds_of(&pts)
}

/// The widest location a contact line can show for a copy when the pages it lands on are not
/// known: a four-digit page number, a two-digit reference column and the widest row letter.
/// [`generate`] measures with the prefix and number width its new pages get instead
/// ([`widest_location`]).
const WIDEST_LOCATION: &str = "9999/99.W";

/// A bound on the numbers [`generate`] gives its new pages after `last`: one number per copy,
/// plus one per existing page for the numbers it skips because a page has them (a page ` 4 `
/// takes `4`), with a digit to spare.
fn number_reach(last: u64, pages: usize, copies: usize) -> u64 {
    last.saturating_add(pages as u64)
        .saturating_add(copies as u64)
        .saturating_mul(10)
}

/// The widest location on pages numbered `prefix` and a number up to `last`: the prefix, as
/// many nines as `last` has digits (at least four), then a two-digit column and the widest row.
fn widest_location(prefix: &str, last: u64) -> String {
    let digits = last.to_string().len().max(4);
    format!("{prefix}{}/99.W", "9".repeat(digits))
}

/// Points round the cross-reference lines the PDF draws under `s` ([`crate::xref`]): a coil, or
/// a breaker when the copy has no coil of its tag, lists one line per auxiliary contact of its
/// tag. Placing gives the copy a fresh tag, so its contacts are those the copy brings; each line
/// is measured with the contact's pins and `location`, the widest location its page can give,
/// since the page and column the copy lands on are not known yet.
fn xref_points(
    m: &Macro,
    s: &crate::project::PlacedSymbol,
    def: &Symbol,
    symbol: &impl Fn(&str) -> Option<Symbol>,
    location: &str,
    pts: &mut Vec<Point>,
) {
    use crate::symbol::SymbolRole;
    let Some(tag) = &s.tag else { return };
    let tagged = |role: SymbolRole| {
        m.symbols
            .iter()
            .filter(move |o| o.tag.as_ref() == Some(tag))
            .filter_map(|o| symbol(&o.symbol))
            .filter(move |d| d.role == role)
    };
    let lists = match def.role {
        SymbolRole::Main => true,
        SymbolRole::Standalone => tagged(SymbolRole::Main).next().is_none(),
        _ => false,
    };
    if !lists {
        return;
    }
    let below = def
        .graphics
        .iter()
        .map(|g| g.placed(s.at, s.rotation, s.mirror).bounds().1.y)
        .fold(s.at.y, f64::max);
    for (i, contact) in tagged(SymbolRole::Auxiliary).enumerate() {
        let pins: Vec<String> = contact.pins.iter().map(|p| p.name.clone()).collect();
        let text = crate::xref::contact_text(&pins, location);
        let at = crate::xref::contact_line_at(s.at, below, i);
        pts.extend(text_corners(at, &text, crate::xref::HEIGHT, Align::Left, 0.0));
    }
}

/// The height the PDF and the canvas draw a device tag's lines at.
const TAG_HEIGHT: f64 = 2.5;

/// Points round a placed symbol's device tag as [`crate::tag::tag_lines`] lays it out: one line
/// per `=function`, `+location` and `-product`, centred on the tag position, right-aligned (left
/// where the placement turns that side round). Placing a copy renumbers the tag
/// ([`crate::placement::free_tag_like`]: its letter code and a number up to 9999) and the levels
/// under it, so the tag is measured as the macro has it and with the widest numbers placing can
/// give its levels.
fn tag_points(s: &crate::project::PlacedSymbol, def: &Symbol, tag: &crate::tag::DeviceTag, pts: &mut Vec<Point>) {
    // Each product level as it is or, when wider, as its letters with the largest number: a
    // renumbered tag (`-K` placed as `-K1000`) and a level under a renumbered parent (`-K.1`
    // placed as `-K1000.1`) are both within it.
    let widest = widest_tag(tag, TAG_HEIGHT);
    for t in [tag, &widest] {
        let (align, lines) = crate::tag::tag_lines(s, def, t);
        for (at, line) in &lines {
            pts.extend(text_corners(*at, line, TAG_HEIGHT, align, 0.0));
        }
    }
}

/// `tag` with each product level as it is or, when wider at `height`, as its letters with the
/// largest number placing can give it.
fn widest_tag(tag: &crate::tag::DeviceTag, height: f64) -> crate::tag::DeviceTag {
    let mut widest = tag.clone();
    for level in &mut widest.product {
        let letters: String = level.chars().take_while(|c| !c.is_ascii_digit()).collect();
        let numbered = format!("{letters}9999");
        if crate::font::text_width_mm(&numbered, height) > crate::font::text_width_mm(level, height) {
            *level = numbered;
        }
    }
    widest
}

/// Points round a wire's label (its potential and cable core; placing clears its number) as the PDF draws it: on
/// the middle of its first segment, 2 mm high, right-aligned left of a vertical segment and
/// centred above a horizontal one. A wire without a label, or whose first end is on a pin that
/// is not there, adds nothing.
fn wire_label_points(
    m: &Macro,
    w: &crate::project::Wire,
    symbol: &impl Fn(&str) -> Option<Symbol>,
    pts: &mut Vec<Point>,
) {
    // A core follows its cable to the tag placing gives it (`-W1` placed as `-W1000`), so the
    // label is measured with the cable tag as it is and at its widest.
    let cores: Vec<Option<String>> = match &w.cable {
        None => vec![None],
        Some(c) => [c.cable.clone(), widest_tag(&c.cable, 2.0)]
            .iter()
            .map(|t| {
                Some(if c.core.is_empty() {
                    t.to_string()
                } else {
                    format!("{t}:{}", c.core)
                })
            })
            .collect(),
    };
    for core in &cores {
        // Placing clears a wire's number (`placement::place`), so only what is left is drawn.
        let label: Vec<&str> = [w.potential.as_deref(), core.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        if !label.is_empty() {
            label_points(m, w, symbol, &label.join(" "), pts);
        }
    }
}

/// Points round `text` drawn as `w`'s label (see [`wire_label_points`]).
fn label_points(
    m: &Macro,
    w: &crate::project::Wire,
    symbol: &impl Fn(&str) -> Option<Symbol>,
    text: &str,
    pts: &mut Vec<Point>,
) {
    let end = |e: &Endpoint| match e {
        Endpoint::Point { at } => Some(*at),
        Endpoint::Pin { item, pin } => {
            let s = m.symbols.iter().find(|s| s.id == *item)?;
            let def = symbol(&s.symbol)?;
            let p = def.pins.iter().find(|p| p.name == *pin)?;
            Some(s.at + p.at.transform(s.rotation, s.mirror))
        }
    };
    let Some(p) = end(&w.from) else { return };
    let Some(q) = w.via.first().copied().or_else(|| end(&w.to)) else {
        return;
    };
    let mid = Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
    if (p.x - q.x).abs() < (p.y - q.y).abs() {
        pts.extend(text_corners(
            Point::new(mid.x - 1.0, mid.y + 0.8),
            text,
            2.0,
            Align::Right,
            0.0,
        ));
    } else {
        pts.extend(text_corners(
            Point::new(mid.x, mid.y - 1.0),
            text,
            2.0,
            Align::Center,
            0.0,
        ));
    }
}

/// Points round what a shape draws: a text as wide as it is drawn ([`text_corners`]), and a
/// dimension through its parts, so its measured-length label counts the same way.
fn drawn_points(g: &Shape, pts: &mut Vec<Point>) {
    match g {
        Shape::Text {
            at,
            text,
            height,
            align,
            angle,
        } => pts.extend(text_corners(*at, text, *height, *align, *angle)),
        Shape::Dimension { a, b, .. } => match g.dimension_parts() {
            Some(parts) if !parts.is_empty() => parts.iter().for_each(|p| drawn_points(p, pts)),
            _ => pts.extend([*a, *b]),
        },
        // Only the swept part, as the PDF draws it (`Pen::arc`): `center + radius (cos, sin)`
        // from `start` on through `end - start` degrees, one more turn when that is 0 or less
        // (90 to 0 sweeps three quarters, equal angles a full circle), through each quarter-turn
        // angle on the way. A sweep of a full turn or more draws the circle.
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } if arc_sweep(*start, *end).is_some_and(|s| s.abs() < 360.0) => {
            let sweep = arc_sweep(*start, *end).unwrap_or(360.0);
            // Taken round to one turn first, so a large angle still steps by quarter turns. A
            // negative sweep (`end` more than a turn before `start`) is drawn backwards: the
            // same points as the arc from its end forwards.
            let from = start.rem_euclid(360.0);
            let (lo, len) = if sweep < 0.0 {
                (from + sweep, -sweep)
            } else {
                (from, sweep)
            };
            let at = |deg: f64| {
                let r = deg.to_radians();
                Point::new(center.x + radius * r.cos(), center.y + radius * r.sin())
            };
            pts.extend([at(lo), at(lo + len)]);
            let first = (lo / 90.0).floor() as i32 + 1;
            for k in first..first + 4 {
                let q = f64::from(k) * 90.0;
                if q < lo + len {
                    pts.push(at(q));
                }
            }
        }
        _ => {
            let (a, b) = g.bounds();
            pts.extend([a, b]);
        }
    }
}

/// The degrees an arc from `start` to `end` turns through as the PDF draws it: `end - start`,
/// one more turn when that is 0 or less (still negative for `end` more than a turn before
/// `start`, which is drawn backwards). `None` for angles that are not finite.
fn arc_sweep(start: f64, end: f64) -> Option<f64> {
    let sweep = end - start;
    sweep
        .is_finite()
        .then_some(if sweep <= 0.0 { sweep + 360.0 } else { sweep })
}

/// The corners of the box a text is drawn in: `at` on its baseline, as wide as the PDF draws it
/// ([`crate::font::text_width_mm`]) on the side its alignment gives, `height` above the
/// baseline, turned `angle` degrees anticlockwise (y runs down).
fn text_corners(at: Point, text: &str, height: f64, align: Align, angle: f64) -> [Point; 4] {
    let width = crate::font::text_width_mm(text, height);
    let (from, to) = match align {
        Align::Left => (0.0, width),
        Align::Center => (-width / 2.0, width / 2.0),
        Align::Right => (-width, 0.0),
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    // Along the text, and up from its baseline.
    let along = |u: f64| Point::new(u * cos, -u * sin);
    let rise = Point::new(-height * sin, -height * cos);
    [
        at + along(from),
        at + along(to),
        at + along(from) + rise,
        at + along(to) + rise,
    ]
}

/// What [`generate`] added.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Generated {
    /// The new pages' ids, in order.
    pub pages: Vec<String>,
    /// How many copies were placed.
    pub copies: usize,
    /// How many copies of each macro were placed, by the macro's name, in the order they came.
    pub macros: Vec<(String, usize)>,
    /// How many wires [`generate_joined`] drew between copies side by side.
    pub joins: usize,
    /// How many rails [`generate_joined`] carried on over a row or page break, each with a
    /// pair of interruption points ([`BREAK_SYMBOL`]).
    pub breaks: usize,
    /// How many rails [`generate_fed`] fed from the project's own interruption points, each
    /// with one at the first copy's left edge.
    pub feeds: usize,
    /// How many wires [`generate_with`] drew down from a copy to the copy below it on a page
    /// ([`Join::down`]).
    pub downs: usize,
    /// How many rails [`generate_with`] carried down over a page break ([`Join::down`]), each
    /// with a pair of interruption points ([`BREAK_SYMBOL`]).
    pub down_breaks: usize,
}

/// How [`generate_with`] connects the copies it places.
#[derive(Clone, Copy, Debug, Default)]
pub struct Join<'a> {
    /// Join copies side by side on a page row, as [`generate_joined`] does.
    pub across: bool,
    /// Draw a wire from each free wire end on a copy's bottom edge (its free ends lowest on
    /// the page) to the free end straight below it on the top edge of the copy below on the
    /// same page: rails a macro draws down (L+ and M of a control rung, say) run on through
    /// the column. Where the copy below starts a new page, each such pair of ends (at the same
    /// place across their copies, no T) gets a pair of interruption points ([`BREAK_SYMBOL`])
    /// with one `-JOIN` tag per rail, as across; a rail running straight down a copy keeps its
    /// tag. Copies joined down keep [`BREAK_ROOM`] more free above and below. With
    /// [`Join::across`] too, an end at a copy's corner takes one interruption point: the one
    /// joining it down, placed first, and no break across.
    pub down: bool,
    /// The interruption point tags the rails joined across come from, as [`generate_fed`]
    /// takes them.
    pub feed: &'a [crate::DeviceTag],
}

/// The library symbol [`generate_joined`] places where a rail goes on over a row or page
/// break: callers that join copies take it into the project with the macro's symbols.
pub const BREAK_SYMBOL: &str = "wc.interruption";

/// The room in mm [`generate_joined`] keeps free at each side of the drawing area beyond
/// [`INSET`], for the interruption points at a break and their tags.
pub const BREAK_ROOM: f64 = 10.0;

/// A macro holding only a [`BREAK_SYMBOL`], for a caller that takes the symbols of a list of
/// macros into the project: listed with the copies, it takes the break symbol too.
pub fn break_macro() -> Macro {
    Macro {
        name: "Interruption point".into(),
        symbols: vec![crate::project::PlacedSymbol {
            id: "s1".into(),
            symbol: BREAK_SYMBOL.into(),
            at: Point::default(),
            rotation: Default::default(),
            mirror: false,
            tag: None,
        }],
        ..Default::default()
    }
}

/// Put an interruption point tagged `tag` on the free wire end at `at` on `sheet`, turned so
/// its arrow points `right` (away from a copy's right edge) or left, and end the wires there
/// on its pin.
fn put_break(sheet: &mut Page, at: Point, tag: &crate::DeviceTag, right: bool) {
    // The symbol's arrow hangs down from its pin: a quarter turn the other way points it right.
    let rotation = if right {
        crate::geom::Rotation::R270
    } else {
        crate::geom::Rotation::R90
    };
    put_break_turned(sheet, at, tag, rotation);
}

/// [`put_break`], with the interruption point turned by `rotation`: unturned its arrow points
/// down (away from a copy's bottom edge), a half turn points it up.
fn put_break_turned(sheet: &mut Page, at: Point, tag: &crate::DeviceTag, rotation: crate::geom::Rotation) {
    let id = sheet.next_id("s");
    for w in &mut sheet.wires {
        for e in [&mut w.from, &mut w.to] {
            if let Endpoint::Point { at: p } = e
                && p.distance(at) < 1e-6
            {
                *e = Endpoint::Pin {
                    item: id.clone(),
                    pin: "1".into(),
                };
            }
        }
    }
    sheet.symbols.push(crate::project::PlacedSymbol {
        id,
        symbol: BREAK_SYMBOL.into(),
        at,
        rotation,
        mirror: false,
        tag: Some(tag.clone()),
    });
}

/// The next break tag after `last` (`-JOIN1`, `-JOIN2`, ...) that `project` does not use, the
/// copies placed so far too; `last` becomes its number.
fn next_break_tag(project: &Project, last: &mut usize) -> Result<crate::DeviceTag> {
    let used = crate::placement::used_tags(project);
    loop {
        *last += 1;
        let tag = crate::DeviceTag::parse(&format!("-JOIN{last}"))?;
        if !used.contains(&tag) {
            return Ok(tag);
        }
    }
}

/// Whether a wire on `sheet` has a free end at `at`, which an interruption point can take.
fn free_end_at(sheet: &Page, at: Point) -> bool {
    sheet.wires.iter().flat_map(|w| [&w.from, &w.to]).any(|e| match e {
        Endpoint::Point { at: p } => p.distance(at) < 1e-6,
        Endpoint::Pin { .. } => false,
    })
}

/// A free wire end on a copy's right edge: where it is on the page, how far it lies below the
/// copy's place, the break tag its rail carries (from a break before it), if any, and whether
/// it is a T ([`tee_ends`]), which a break leaves alone.
type RailEnd = (Point, f64, Option<crate::DeviceTag>, bool);

/// A free end on a copy's bottom edge, for joining down: its place on the page, how far right
/// of the copy's place it lies, the break tag its rail took and whether it is a T.
type DownEnd = (Point, f64, Option<crate::DeviceTag>, bool);

/// The free wire ends of `m` on its left and on its right edge: the ends on no pin that lie
/// furthest left and furthest right of them all, where a rail a copy draws runs on into the
/// copy next to it.
fn open_ends(m: &Macro) -> (Vec<Point>, Vec<Point>) {
    edge_ends(m, |p| p.x, |p| p.y)
}

/// The free wire ends of `m` with the least and the most `along` (both edges across that
/// axis), each sorted by `across` with ends at the same place given once.
fn edge_ends(m: &Macro, along: fn(&Point) -> f64, across: fn(&Point) -> f64) -> (Vec<Point>, Vec<Point>) {
    let ends: Vec<Point> = m
        .wires
        .iter()
        .flat_map(|w| [&w.from, &w.to])
        .filter_map(|e| match e {
            Endpoint::Point { at } => Some(*at),
            _ => None,
        })
        .collect();
    let (Some(low), Some(high)) = (
        ends.iter().map(along).reduce(f64::min),
        ends.iter().map(along).reduce(f64::max),
    ) else {
        return (Vec::new(), Vec::new());
    };
    let at = |v: f64| {
        let mut out: Vec<Point> = ends.iter().copied().filter(|p| (along(p) - v).abs() < 1e-6).collect();
        out.sort_by(|a, b| across(a).total_cmp(&across(b)));
        out.dedup_by(|a, b| (across(a) - across(b)).abs() < 1e-6);
        out
    };
    (at(low), at(high))
}

/// The free wire ends of `m` on its top edge (the free ends highest on the page, least `y`)
/// and on its bottom edge (most `y`), each row left to right.
fn end_rows(m: &Macro) -> (Vec<Point>, Vec<Point>) {
    edge_ends(m, |p| p.y, |p| p.x)
}

/// The free ends of `m` that lie on another wire's segment or bend where that wire has no
/// end: a T. A join wire may start there, but an interruption pin there would part the end
/// from the wire it meets, so a break leaves such an end alone.
fn tee_ends(m: &Macro) -> Vec<Point> {
    let paths = wire_paths(m);
    m.wires
        .iter()
        .enumerate()
        .flat_map(|(wi, w)| [(wi, &w.from), (wi, &w.to)])
        .filter_map(|(wi, e)| match e {
            Endpoint::Point { at } => Some((wi, *at)),
            _ => None,
        })
        .filter(|&(wi, q)| {
            paths.iter().enumerate().any(|(oi, path)| {
                oi != wi
                    && !path.ends.iter().any(|e| e.distance(q) < 1e-6)
                    && path.runs.iter().any(|run| on_run(q, run))
            })
        })
        .map(|(_, q)| q)
        .collect()
}

/// Where a macro wire runs: its free ends, and its runs of known points (free ends and bends;
/// an end on a pin breaks a run, its place being unknown here).
struct WirePath {
    ends: Vec<Point>,
    runs: Vec<Vec<Point>>,
}

fn wire_paths(m: &Macro) -> Vec<WirePath> {
    m.wires
        .iter()
        .map(|w| {
            let free = |e: &Endpoint| match e {
                Endpoint::Point { at } => Some(*at),
                Endpoint::Pin { .. } => None,
            };
            let ends: Vec<Point> = [free(&w.from), free(&w.to)].into_iter().flatten().collect();
            let mut run: Vec<Point> = free(&w.from).into_iter().collect();
            run.extend(w.via.iter().copied());
            run.extend(free(&w.to));
            // A wire from a pin starts its run at its first bend: the segment to the pin is
            // not known, but the bends and the free end are.
            WirePath { ends, runs: vec![run] }
        })
        .collect()
}

/// Whether `p` lies on one of the segments of `run`, or on its one point.
fn on_run(p: Point, run: &[Point]) -> bool {
    let on = |a: Point, b: Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-9 {
            return p.distance(a) < 1e-6;
        }
        let cross = ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / len;
        let along = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len;
        cross < 1e-6 && along > -1e-6 && along < len + 1e-6
    };
    match run {
        [one] => on(*one, *one),
        _ => run.windows(2).any(|ab| on(ab[0], ab[1])),
    }
}

/// For each of `right` (free ends on a copy's right edge), the indexes of `left` (on its left
/// edge) its wires reach inside `m`: through wires that share a free end, a pin, or a T.
fn rails_through(m: &Macro, left: &[Point], right: &[Point]) -> Vec<Vec<usize>> {
    let n = m.wires.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = parent.get(i) {
            if p == i {
                break;
            }
            let up = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(i) {
                *slot = up;
            }
            i = p;
        }
        i
    }
    let paths = wire_paths(m);
    let pins = |w: &crate::project::Wire| -> Vec<(String, String)> {
        [&w.from, &w.to]
            .into_iter()
            .filter_map(|e| match e {
                Endpoint::Pin { item, pin } => Some((item.clone(), pin.clone())),
                Endpoint::Point { .. } => None,
            })
            .collect()
    };
    for (a, wa) in m.wires.iter().enumerate() {
        for (b, wb) in m.wires.iter().enumerate().skip(a + 1) {
            let (Some(pa), Some(pb)) = (paths.get(a), paths.get(b)) else {
                continue;
            };
            let touch = pa.ends.iter().any(|q| pb.runs.iter().any(|run| on_run(*q, run)))
                || pb.ends.iter().any(|q| pa.runs.iter().any(|run| on_run(*q, run)))
                || pins(wa).iter().any(|x| pins(wb).contains(x));
            if touch {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if let Some(slot) = parent.get_mut(ra) {
                    *slot = rb;
                }
            }
        }
    }
    // The group of the wire ending at a point.
    let mut group_at = |q: Point| -> Option<usize> {
        let wi = paths.iter().position(|p| p.ends.iter().any(|e| e.distance(q) < 1e-6))?;
        Some(find(&mut parent, wi))
    };
    let left_groups: Vec<Option<usize>> = left.iter().map(|q| group_at(*q)).collect();
    right
        .iter()
        .map(|q| {
            let g = group_at(*q);
            left_groups
                .iter()
                .enumerate()
                .filter(|(_, lg)| g.is_some() && **lg == g)
                .map(|(i, _)| i)
                .collect()
        })
        .collect()
}

impl Generated {
    /// `4 copies of Starter`, or with several macros `4 copies: 3 of Starter, 1 of Valve`; each
    /// name as `show` gives it (escaped for a terminal, say).
    pub fn copies_text(&self, show: impl Fn(&str) -> String) -> String {
        let noun = if self.copies == 1 { "copy" } else { "copies" };
        match self.macros.as_slice() {
            [(name, _)] => format!("{} {noun} of {}", self.copies, show(name)),
            many => {
                let each: Vec<String> = many.iter().map(|(name, n)| format!("{n} of {}", show(name))).collect();
                format!("{} {noun}: {}", self.copies, each.join(", "))
            }
        }
    }
}

fn up(v: f64) -> f64 {
    (v / GRID - 1e-9).ceil() * GRID
}

/// Where a box round a copy goes in a drawing area: the anchor's offset from the area's corner
/// (on the grid) and the size the copy then takes.
struct Fit {
    dx: f64,
    dy: f64,
    w: f64,
    h: f64,
}

/// How a copy whose box is `(min, max)` and whose anchor is `anchor` sits in a drawing area of
/// `area` (width, height), or `None` when it does not fit.
fn fit((min, max): (Point, Point), anchor: Point, area: (f64, f64)) -> Option<Fit> {
    // The anchor goes on the grid, which can move the drawing right or down by up to a step.
    let (dx, dy) = (up(anchor.x - min.x), up(anchor.y - min.y));
    let w = max.x - min.x + dx - (anchor.x - min.x);
    let h = max.y - min.y + dy - (anchor.y - min.y);
    (w <= area.0 && h <= area.1).then_some(Fit { dx, dy, w, h })
}

/// Place each of `copies` (macros already [applied](Macro::apply): copies of one macro, or of
/// several when a table picks them) on new pages of `size` titled `title`, added after the last page: left to right, then row
/// below row, inside the frame and above the title block, a new page when one is full. The
/// pitch is the box round all copies ([`extent`], symbols through `symbol`); when that box does
/// not fit the drawing area but each copy's own box does (copies sticking out on different
/// sides), each copy gets a page of its own. Tags are renumbered as [`crate::macros::place`]
/// does. Nothing changes when one copy cannot be placed. The symbols and parts must be in the
/// project already.
pub fn generate(
    project: &mut Project,
    copies: &[Macro],
    symbol: impl Fn(&str) -> Option<Symbol>,
    size: PageSize,
    title: &str,
) -> Result<Generated> {
    generate_titled(project, copies, &[], symbol, size, title)
}

/// [`generate`], with `pages[i]` the page title copy `i` asks for (a table's
/// [`PAGE_COLUMN`]): a copy whose title differs from the one before starts a new page with
/// that title; `None` (or no entry) keeps the copy with the copies before it, which go under
/// `title` until a copy names one. A full page goes on to a new page with the same title.
pub fn generate_titled(
    project: &mut Project,
    copies: &[Macro],
    pages: &[Option<String>],
    symbol: impl Fn(&str) -> Option<Symbol>,
    size: PageSize,
    title: &str,
) -> Result<Generated> {
    generate_joined(project, copies, pages, symbol, size, title, false)
}

/// [`generate_titled`], with `join` drawing a wire between two copies side by side on a page
/// row for each free wire end on the right edge of the first (its free ends furthest right) that has one at the
/// same height on the left edge of the second: rails (L1, L2, L3, N, PE) a macro draws run on
/// through the row. Where the next copy starts a new row or page, each such pair of ends (at
/// the same height in their copies) gets a pair of interruption points ([`BREAK_SYMBOL`]) with
/// one tag per rail, `-JOIN1`, `-JOIN2`, ... (the first the project does not use), so the rail
/// goes on there. The break symbol must be in the project when copies are joined; joined
/// copies keep [`BREAK_ROOM`] more free at both sides of the page.
pub fn generate_joined(
    project: &mut Project,
    copies: &[Macro],
    pages: &[Option<String>],
    symbol: impl Fn(&str) -> Option<Symbol>,
    size: PageSize,
    title: &str,
    join: bool,
) -> Result<Generated> {
    generate_fed(project, copies, pages, symbol, size, title, join, &[])
}

/// [`generate_joined`], with `feed` naming the interruption points the joined rails come
/// from, top to bottom: the first copy's free wire ends on its left edge (those that are no T)
/// each get an interruption point ([`BREAK_SYMBOL`]) with the next of these tags, so they join
/// the project's own interruption points of the same tag (on a supply page, say), and each rail
/// keeps its tag at the breaks after it. Rails below the last tag get `-JOIN` tags at a break as
/// before. More tags than the first copy has such ends is an error. Without `join`, `feed` is
/// not used.
#[allow(clippy::too_many_arguments)]
pub fn generate_fed(
    project: &mut Project,
    copies: &[Macro],
    pages: &[Option<String>],
    symbol: impl Fn(&str) -> Option<Symbol>,
    size: PageSize,
    title: &str,
    join: bool,
    feed: &[crate::DeviceTag],
) -> Result<Generated> {
    let join = Join {
        across: join,
        down: false,
        feed,
    };
    generate_with(project, copies, pages, symbol, size, title, &join)
}

/// [`generate_titled`], with the copies connected as `join` says: side by side
/// ([`Join::across`], fed as [`Join::feed`] says) and down a page column ([`Join::down`]).
pub fn generate_with(
    project: &mut Project,
    copies: &[Macro],
    pages: &[Option<String>],
    symbol: impl Fn(&str) -> Option<Symbol>,
    size: PageSize,
    title: &str,
    links: &Join,
) -> Result<Generated> {
    let (join, feed) = (links.across, links.feed);
    let Some(first) = copies.first() else {
        return Ok(Generated::default());
    };
    let (w, h) = size.mm();
    let band = project.meta.template.band_height();
    // Joined copies keep room at the sides for the interruption points and their tags.
    let side = if join { INSET + BREAK_ROOM } else { INSET };
    // Copies joined down keep room above and below for the interruption points at a page break.
    let top = if links.down { INSET + BREAK_ROOM } else { INSET };
    let (x0, y0) = (FRAME_MARGIN + side, FRAME_MARGIN + top);
    let (x1, y1) = (w - FRAME_MARGIN - side, h - FRAME_MARGIN - band - top);
    let area = (x1 - x0, y1 - y0);
    let too_large = |(min, max): (Point, Point), name: &str, which: String| {
        Error::Invalid(format!(
            "macro {name:?}{which} is {:.0} x {:.0} mm; it does not fit the {:.0} x {:.0} mm drawing area of a {} page (choose a larger size)",
            max.x - min.x,
            max.y - min.y,
            area.0.max(0.0),
            area.1.max(0.0),
            size.label()
        ))
    };
    // After the last page in page order (see `Project::sort_pages`): its first number, one up.
    // `12.3` gives `13`, `A7` gives `A8`, so every new page sorts after every page there is.
    // Numbers are taken as `sort_pages` takes them, untrimmed: ` 4 ` gives ` 5`.
    let last = project
        .pages
        .iter()
        .map(|p| natural_key(&p.number))
        .max()
        .and_then(|key| key.into_iter().next());
    let (prefix, mut next_number) = last.unwrap_or_default();
    // Contact lines show the new pages' numbers: the prefix and a number no larger than
    // `number_reach` gives.
    let location = widest_location(&prefix, number_reach(next_number, project.pages.len(), copies.len()));
    // Copies of different macros (a table's macro column) can have their anchors in different
    // places: their boxes are then taken round their own anchors, which go to one point.
    let (shared, anchor) = if copies.iter().all(|c| c.anchor == first.anchor) {
        (extent_with(copies, &symbol, &location), first.anchor)
    } else {
        let mut pts = Vec::with_capacity(copies.len() * 2);
        for c in copies {
            let (min, max) = extent_with(std::slice::from_ref(c), &symbol, &location);
            pts.push(Point::new(min.x - c.anchor.x, min.y - c.anchor.y));
            pts.push(Point::new(max.x - c.anchor.x, max.y - c.anchor.y));
        }
        (bounds_of(&pts), Point::default())
    };
    // Where each copy's anchor goes from its slot's corner, and how many slots a page has.
    let (offsets, across, per_page) = match fit(shared, anchor, area) {
        Some(f) => {
            let (step_x, step_y) = (up(f.w + GAP), up(f.h + GAP));
            let across = 1 + ((area.0 - f.w) / step_x).floor() as usize;
            let down = 1 + ((area.1 - f.h) / step_y).floor() as usize;
            let offsets = vec![(f.dx, f.dy, step_x, step_y); copies.len()];
            (offsets, across, across.saturating_mul(down).max(1))
        }
        None if copies.len() == 1 => return Err(too_large(shared, &first.name, String::new())),
        None => {
            let mut offsets = Vec::with_capacity(copies.len());
            for (i, m) in copies.iter().enumerate() {
                let own = extent_with(std::slice::from_ref(m), &symbol, &location);
                let f =
                    fit(own, m.anchor, area).ok_or_else(|| too_large(own, &m.name, format!(" (copy {})", i + 1)))?;
                offsets.push((f.dx, f.dy, 0.0, 0.0));
            }
            (offsets, 1, 1)
        }
    };

    let mut work = project.clone();
    // A new number must not be one there is once spaces are trimmed (` 4 ` and `5` give ` 6`, not
    // ` 5`), as `page add` tells numbers apart.
    let numbers: BTreeSet<String> = work.pages.iter().map(|p| p.number.trim().to_owned()).collect();
    // Ids are told apart without regard to case, as the store does; one cursor walks the free ids.
    let ids: BTreeSet<String> = work.pages.iter().map(|p| p.id.to_ascii_lowercase()).collect();
    let mut id_cursor = 0u64;
    let mut out = Generated::default();
    let mut page_id = String::new();
    let mut page_title = title;
    let mut slot = 0;
    // The copy before: its page, its page row, its right edge's free ends on the page and how
    // far each lies below that copy's place.
    let mut before: Option<(String, usize, Vec<RailEnd>)> = None;
    // The last break tag number tried: each rail that breaks for the first time takes the
    // next one the project does not use.
    let mut next_tag = 0usize;
    // For `links.down`, the last copy placed in each page column: its page, and the free ends
    // on its bottom edge (on the page, how far right of the copy's place, the break tag the
    // rail took and whether the end is a T).
    let mut above: Vec<Option<(String, Vec<DownEnd>)>> = Vec::new();
    for (i, (m, &(dx, dy, step_x, step_y))) in copies.iter().zip(&offsets).enumerate() {
        if let Some(Some(asked)) = pages.get(i)
            && asked.as_str() != page_title
        {
            page_title = asked;
            if i > 0 {
                slot = 0;
            }
        }
        if slot == per_page {
            slot = 0;
        }
        if slot == 0 {
            id_cursor += 1;
            while ids.contains(&format!("p{id_cursor:04}")) {
                id_cursor += 1;
            }
            page_id = format!("p{id_cursor:04}");
            loop {
                next_number = next_number
                    .checked_add(1)
                    .ok_or_else(|| Error::Invalid(format!("no page number is left after {prefix}{next_number}")))?;
                if !numbers.contains(format!("{prefix}{next_number}").trim()) {
                    break;
                }
            }
            let mut page = Page::new(page_id.clone(), format!("{prefix}{next_number}"), page_title);
            page.size = size;
            work.pages.push(page);
            out.pages.push(page_id.clone());
        }
        let (col, row) = (slot % across, slot / across);
        let at = Point::new(x0 + dx + col as f64 * step_x, y0 + dy + row as f64 * step_y);
        crate::macros::place(&mut work, &page_id, m, at)
            .map_err(|err| Error::Invalid(format!("copy {}: {err}", i + 1)))?;
        if links.down {
            let on_page = |p: Point| Point::new(p.x - m.anchor.x + at.x, p.y - m.anchor.y + at.y);
            let (top, bottom) = end_rows(m);
            let tees = tee_ends(m);
            let is_tee = |p: &Point| tees.iter().any(|t| t.distance(*p) < 1e-6);
            // Each top end on the page, whether it is a T, and the break tag its rail brings in.
            let mut entering: Vec<(Point, bool, Option<crate::DeviceTag>)> =
                top.iter().map(|p| (on_page(*p), is_tee(p), None)).collect();
            match above.get(col) {
                Some(Some((page, ends))) if *page == page_id => {
                    if let Some(sheet) = work.pages.iter_mut().find(|p| p.id == page_id) {
                        for (from, _, carried, _) in ends {
                            let Some(to) = entering
                                .iter_mut()
                                .find(|(p, _, _)| (p.x - from.x).abs() < 1e-6 && p.y > from.y)
                            else {
                                continue;
                            };
                            // A joined rail keeps the tag it took at a break before.
                            to.2 = carried.clone();
                            let id = sheet.next_id("w");
                            sheet.wires.push(crate::project::Wire {
                                id,
                                from: Endpoint::Point { at: *from },
                                to: Endpoint::Point { at: to.0 },
                                via: Vec::new(),
                                number: None,
                                potential: None,
                                cable: None,
                                route: Default::default(),
                                spec: Default::default(),
                            });
                            out.downs += 1;
                        }
                    }
                }
                Some(Some((page, ends))) => {
                    // A page break: each rail that goes on gets an interruption point at the
                    // bottom of the copy above and at the top of this one, with the tag the
                    // rail took at its first break.
                    for (from, right_of, carried, tee) in ends {
                        let Some(to) = entering
                            .iter_mut()
                            .find(|(p, t, _)| (p.x - at.x - right_of).abs() < 1e-6 && !*t && !*tee)
                        else {
                            continue;
                        };
                        // Both ends must still be free: an end joined across already ends on an
                        // interruption point there.
                        let free = |id: &str, at: Point| {
                            work.pages
                                .iter()
                                .find(|p| p.id == id)
                                .is_some_and(|p| free_end_at(p, at))
                        };
                        if !free(page, *from) || !free(&page_id, to.0) {
                            continue;
                        }
                        let tag = match carried {
                            Some(tag) => tag.clone(),
                            None => next_break_tag(&work, &mut next_tag)?,
                        };
                        to.2 = Some(tag.clone());
                        let up = crate::geom::Rotation::R180;
                        let down = crate::geom::Rotation::R0;
                        for (sheet_id, end, turn) in [(page.as_str(), *from, down), (page_id.as_str(), to.0, up)] {
                            if let Some(sheet) = work.pages.iter_mut().find(|p| p.id == sheet_id) {
                                put_break_turned(sheet, end, &tag, turn);
                            }
                        }
                        out.down_breaks += 1;
                    }
                }
                _ => {}
            }
            if above.len() <= col {
                above.resize(col + 1, None);
            }
            if let Some(slot) = above.get_mut(col) {
                // A rail leaving the copy at the bottom carries the tag of a rail its wires
                // bring in at the top.
                let through = rails_through(m, &top, &bottom);
                let ends = bottom
                    .iter()
                    .zip(through)
                    .map(|(p, from)| {
                        let q = on_page(*p);
                        // The rail straight above it first, as rails joined by a rung are.
                        let tag_of = |j: &usize| entering.get(*j).and_then(|(_, _, tag)| tag.clone());
                        let straight = from
                            .iter()
                            .filter(|&&j| top.get(j).is_some_and(|t| (t.x - p.x).abs() < 1e-6))
                            .find_map(tag_of);
                        let tag = straight.or_else(|| from.iter().find_map(tag_of));
                        (q, q.x - at.x, tag, is_tee(p))
                    })
                    .collect();
                *slot = Some((page_id.clone(), ends));
            }
        }
        if join {
            let on_page = |p: Point| Point::new(p.x - m.anchor.x + at.x, p.y - m.anchor.y + at.y);
            let (left, right) = open_ends(m);
            let tees = tee_ends(m);
            let is_tee = |p: &Point| tees.iter().any(|t| t.distance(*p) < 1e-6);
            // The break tag each left end's rail brings into this copy.
            let mut entering: Vec<Option<crate::DeviceTag>> = vec![None; left.len()];
            // The first copy's rails come from the interruption points `feed` names.
            if i == 0 && !feed.is_empty() {
                let open: Vec<(usize, Point)> = left
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !is_tee(p))
                    .map(|(j, p)| (j, *p))
                    .collect();
                if feed.len() > open.len() {
                    return Err(Error::Invalid(format!(
                        "{} feed tag(s), but the first copy ({}) has {} free wire end(s) on its left edge to feed",
                        feed.len(),
                        m.name,
                        open.len()
                    )));
                }
                // Placing the copy gave its devices free tags: one of them must not be a feed
                // tag, which would then name a device and an interruption point.
                let before = crate::placement::used_tags(project);
                let placed = crate::placement::used_tags(&work);
                if let Some(tag) = feed.iter().find(|t| placed.contains(*t) && !before.contains(*t)) {
                    return Err(Error::Invalid(format!(
                        "feed tag {tag} is a tag the first copy ({}) gives one of its devices; feed from a tag the project's interruption points have",
                        m.name
                    )));
                }
                if let Some(sheet) = work.pages.iter_mut().find(|p| p.id == page_id) {
                    for ((j, p), tag) in open.into_iter().zip(feed) {
                        put_break(sheet, on_page(p), tag, false);
                        if let Some(slot) = entering.get_mut(j) {
                            *slot = Some(tag.clone());
                        }
                        out.feeds += 1;
                    }
                }
            }
            if let Some((page, before_row, ends)) = &before
                && (*page != page_id || *before_row != row)
            {
                // A break: each rail that goes on gets an interruption point on both sides,
                // with the tag the rail took at its first break.
                for (from, below, carried, tee) in ends {
                    let Some((j, to)) = left
                        .iter()
                        .enumerate()
                        .map(|(j, p)| (j, *p, on_page(*p)))
                        .find(|(_, _, p)| (p.y - at.y - below).abs() < 1e-6)
                        .filter(|(_, own, _)| !*tee && !is_tee(own))
                        .map(|(j, _, p)| (j, p))
                    else {
                        continue;
                    };
                    // Both ends must still be free: an end joined down already ends on an
                    // interruption point there.
                    let free = |id: &str, at: Point| {
                        work.pages
                            .iter()
                            .find(|p| p.id == id)
                            .is_some_and(|p| free_end_at(p, at))
                    };
                    if !free(page, *from) || !free(&page_id, to) {
                        continue;
                    }
                    let tag = match carried {
                        Some(tag) => tag.clone(),
                        None => next_break_tag(&work, &mut next_tag)?,
                    };
                    if let Some(slot) = entering.get_mut(j) {
                        *slot = Some(tag.clone());
                    }
                    for (sheet_id, end, right) in [(page.as_str(), *from, true), (page_id.as_str(), to, false)] {
                        if let Some(sheet) = work.pages.iter_mut().find(|p| p.id == sheet_id) {
                            put_break(sheet, end, &tag, right);
                        }
                    }
                    out.breaks += 1;
                }
            } else if let Some((_, _, ends)) = &before
                && let Some(sheet) = work.pages.iter_mut().find(|p| p.id == page_id)
            {
                for (from, _, carried, _) in ends {
                    let Some((j, to)) = left
                        .iter()
                        .map(|p| on_page(*p))
                        .enumerate()
                        .find(|(_, p)| (p.y - from.y).abs() < 1e-6 && p.x > from.x)
                    else {
                        continue;
                    };
                    // A joined rail keeps the tag it took at a break before.
                    if let Some(slot) = entering.get_mut(j) {
                        *slot = carried.clone();
                    }
                    let id = sheet.next_id("w");
                    sheet.wires.push(crate::project::Wire {
                        id,
                        from: Endpoint::Point { at: *from },
                        to: Endpoint::Point { at: to },
                        via: Vec::new(),
                        number: None,
                        potential: None,
                        cable: None,
                        route: Default::default(),
                        spec: Default::default(),
                    });
                    out.joins += 1;
                }
            }
            // A rail leaving this copy carries the tag of a rail its wires bring in.
            let through = rails_through(m, &left, &right);
            before = Some((
                page_id.clone(),
                row,
                right
                    .into_iter()
                    .zip(through)
                    .map(|(p, from)| {
                        let tee = is_tee(&p);
                        let p = on_page(p);
                        let tag = from.iter().find_map(|&j| entering.get(j).cloned().flatten());
                        (p, p.y - at.y, tag, tee)
                    })
                    .collect(),
            ));
        }
        out.copies += 1;
        match out.macros.iter_mut().find(|(name, _)| *name == m.name) {
            Some((_, n)) => *n += 1,
            None => out.macros.push((m.name.clone(), 1)),
        }
        slot += 1;
    }
    work.sort_pages();
    *project = work;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::{Placeholder, ValueSet};
    use crate::project::{PlacedSymbol, Wire};
    use crate::{Device, DeviceTag};

    fn starter() -> Result<Macro> {
        let tag = DeviceTag::parse("-Q1")?;
        Ok(Macro {
            name: "Starter".into(),
            symbols: vec![PlacedSymbol {
                id: "s1".into(),
                symbol: "wc.coil".into(),
                at: Point::new(20.0, 30.0),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag.clone()),
            }],
            wires: vec![Wire {
                id: "w1".into(),
                from: Endpoint::Pin {
                    item: "s1".into(),
                    pin: "A1".into(),
                },
                to: Endpoint::Point {
                    at: Point::new(20.0, 10.0),
                },
                via: Vec::new(),
                number: None,
                potential: None,
                cable: None,
                route: Default::default(),
                spec: Default::default(),
            }],
            devices: BTreeMap::from([(
                tag,
                Device {
                    description: "Motor {{kW}} kW".into(),
                    ..Default::default()
                },
            )]),
            anchor: Point::new(10.0, 10.0),
            placeholders: vec![
                Placeholder {
                    name: "kW".into(),
                    ..Default::default()
                },
                Placeholder {
                    name: "Name".into(),
                    default: "pump".into(),
                    ..Default::default()
                },
            ],
            value_sets: vec![
                ValueSet {
                    name: "small".into(),
                    values: BTreeMap::from([("kW".into(), "0.75".into())]),
                    ..Default::default()
                },
                ValueSet {
                    name: "big".into(),
                    values: BTreeMap::from([("kW".into(), "3".into())]),
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
    }

    fn table(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter()
            .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
            .collect()
    }

    fn err_of<T>(r: Result<T>) -> String {
        r.err().map(|e| e.to_string()).unwrap_or_default()
    }

    #[test]
    fn columns_fill_placeholders_and_the_set_column_picks_the_value_set() -> Result<()> {
        let m = starter()?;
        let rows = rows_from_table(
            &m,
            &table(&[&["KW", "set", ""], &["", "small", ""], &["5.5", " big ", ""]]),
            &[1, 2, 4],
        )?;
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.first().map(|r| (r.line, r.set.clone(), r.values.len())),
            Some((2, Some("small".into()), 0))
        );
        assert_eq!(
            rows.get(1).and_then(|r| r.values.get("kW")).map(String::as_str),
            Some("5.5")
        );
        let applied = apply_rows(&m, &rows, None)?;
        let descriptions: Vec<String> = applied
            .iter()
            .flat_map(|m| m.devices.values().map(|d| d.description.clone()))
            .collect();
        assert_eq!(descriptions, ["Motor 0.75 kW", "Motor 5.5 kW"]);
        Ok(())
    }

    #[test]
    fn declared_value_set_names_are_shown_escaped() -> Result<()> {
        let mut m = starter()?;
        let Some(first) = m.value_sets.first_mut() else {
            return Err(Error::Invalid("the starter has value sets".into()));
        };
        first.name = "Bad\u{1b}[31m".into();
        let rows = rows_from_table(&m, &table(&[&["set", "kW"], &["Nope", "1"]]), &[1, 4])?;
        let err = err_of(apply_rows(&m, &rows, None));
        assert!(err.contains("line 4"), "{err}");
        assert!(err.contains("\"Bad\\u{1b}[31m\""), "{err}");
        assert!(!err.contains('\u{1b}'), "{err:?}");
        Ok(())
    }

    #[test]
    fn a_bad_table_is_refused_with_why() -> Result<()> {
        let m = starter()?;
        let typo = err_of(rows_from_table(&m, &table(&[&["kw", "nmae"], &["1", "x"]]), &[]));
        assert!(typo.contains("\"nmae\"") && typo.contains("\"kW\", \"Name\""), "{typo}");
        let twice = err_of(rows_from_table(&m, &table(&[&["kW", "KW"], &["1", "2"]]), &[]));
        assert!(twice.contains("two columns"), "{twice}");
        let empty = err_of(rows_from_table(&m, &table(&[&["kW"]]), &[]));
        assert!(empty.contains("no rows"), "{empty}");
        let stray = err_of(rows_from_table(&m, &table(&[&["kW", ""], &["1", "x"]]), &[]));
        assert!(stray.contains("line 2") && stray.contains("cell 2"), "{stray}");
        // A row without a value set (and no default given) names its line.
        let rows = rows_from_table(&m, &table(&[&["kW", "set"], &["1", "small"], &["2", ""]]), &[1, 2, 3])?;
        let unset = err_of(apply_rows(&m, &rows, None));
        assert!(
            unset.contains("line 3") && unset.contains("choose a value set"),
            "{unset}"
        );
        assert_eq!(apply_rows(&m, &rows, Some("big"))?.len(), 2);
        Ok(())
    }

    #[test]
    fn a_macro_name_with_control_characters_is_shown_escaped() -> Result<()> {
        let mut m = starter()?;
        m.name = "evil\u{1b}[31m".into();
        if let Some(p) = m.placeholders.first_mut() {
            p.name = "bad\u{7}name".into();
        }
        let typo = err_of(rows_from_table(&m, &table(&[&["nmae"], &["x"]]), &[]));
        assert!(!typo.contains('\u{7}') && typo.contains("\"bad\\u{7}name\""), "{typo}");
        let set = err_of(apply_rows(
            &m,
            &rows_from_table(&m, &table(&[&["set"], &["nope"]]), &[])?,
            None,
        ));
        for err in [typo, set] {
            assert!(!err.contains('\u{1b}') && err.contains("\\u{1b}"), "{err}");
        }
        Ok(())
    }

    #[test]
    fn copies_fill_pages_in_rows_and_get_their_own_tags() -> Result<()> {
        let m = starter()?;
        let mut project = Project::new("x");
        project.pages.push(Page::new("p0001", "1", "Overview"));
        // More copies than one A4 page holds (13 across, 4 down).
        let rows: Vec<TableRow> = (0..60)
            .map(|i| TableRow {
                line: i + 2,
                set: Some("small".into()),
                values: BTreeMap::new(),
                page: None,
                r#macro: None,
                chooses: BTreeSet::new(),
            })
            .collect();
        let copies = apply_rows(&m, &rows, None)?;
        // The coil drawn as an unknown symbol: 8 mm round (20, 30), with the wire up to y 10.
        let ext = extent(&copies, |_| None);
        assert_eq!(ext, (Point::new(16.0, 10.0), Point::new(24.0, 34.0)));
        let generated = generate(&mut project, &copies, |_| None, PageSize::A4, "Motors")?;
        assert_eq!(generated.copies, 60);
        assert_eq!(generated.pages, ["p0002", "p0003"]);
        assert_eq!(generated.pages.first().map(String::as_str), Some("p0002"));
        let page = project.page("p0002").ok_or(Error::Invalid("no page".into()))?;
        assert_eq!((page.number.as_str(), page.title.as_str()), ("2", "Motors"));
        // Every copy has its own tag and lies inside the drawing area.
        let (w, h) = PageSize::A4.mm();
        let band = project.meta.template.band_height();
        let mut tags = BTreeSet::new();
        for p in project.pages.iter().filter(|p| generated.pages.contains(&p.id)) {
            for s in &p.symbols {
                assert!(tags.insert(s.tag.clone()), "tag twice: {:?}", s.tag);
                let (a, b) = Symbol::unknown_bounds(s.at);
                assert!(a.x >= FRAME_MARGIN && b.x <= w - FRAME_MARGIN, "{:?}", s.at);
                assert!(a.y >= FRAME_MARGIN && b.y <= h - FRAME_MARGIN - band, "{:?}", s.at);
                assert_eq!((s.at.x % GRID, s.at.y % GRID), (0.0, 0.0), "{:?}", s.at);
            }
        }
        assert_eq!(tags.len(), 60);
        assert!(project.devices.values().all(|d| d.description == "Motor 0.75 kW"));
        Ok(())
    }

    #[test]
    fn a_page_column_titles_the_pages_and_a_new_title_starts_a_page() -> Result<()> {
        let m = starter()?;
        let mut cells = vec![vec!["set".to_owned(), "Page".to_owned()]];
        let mut push = |page: &str, n: usize| {
            for _ in 0..n {
                cells.push(vec!["small".to_owned(), page.to_owned()]);
            }
        };
        // Two rows under --title, three pumps (an empty cell stays on the pumps' page), 53
        // fans (one more than an A4 page holds) and pumps again.
        push("", 2);
        push(" Pumps ", 2);
        push("", 1);
        push("Fans", 53);
        push("Pumps", 1);
        let rows = rows_from_table(&m, &cells, &[])?;
        assert_eq!(rows.get(2).and_then(|r| r.page.as_deref()), Some("Pumps"));
        let copies = apply_rows(&m, &rows, None)?;
        let mut project = Project::new("x");
        project.pages.push(Page::new("p0001", "1", "Overview"));
        let done = generate_titled(
            &mut project,
            &copies,
            &row_pages(&rows),
            |_| None,
            PageSize::A4,
            "Motors",
        )?;
        assert_eq!(done.copies, 59);
        let made: Vec<(&str, &str, usize)> = project
            .pages
            .iter()
            .filter(|p| done.pages.contains(&p.id))
            .map(|p| (p.number.as_str(), p.title.as_str(), p.symbols.len()))
            .collect();
        assert_eq!(
            made,
            [
                ("2", "Motors", 2),
                ("3", "Pumps", 3),
                ("4", "Fans", 52),
                ("5", "Fans", 1),
                ("6", "Pumps", 1)
            ]
        );
        // The first copy on each page sits in the first slot.
        for p in project.pages.iter().filter(|p| done.pages.contains(&p.id)) {
            let first = p.symbols.first().map(|s| s.at);
            assert_eq!(
                first,
                project.pages.get(1).and_then(|p| p.symbols.first()).map(|s| s.at)
            );
        }

        // A first row that names a page titles the first page; without the column every copy
        // goes under the title given.
        let rows = rows_from_table(
            &m,
            &table(&[&["set", "page"], &["small", "Pumps"], &["small", ""]]),
            &[],
        )?;
        let mut project = Project::new("x");
        let done = generate_titled(
            &mut project,
            &apply_rows(&m, &rows, None)?,
            &row_pages(&rows),
            |_| None,
            PageSize::A4,
            "Motors",
        )?;
        let titles: Vec<&str> = project.pages.iter().map(|p| p.title.as_str()).collect();
        assert_eq!((done.pages.len(), titles), (1, vec!["Pumps"]));

        // A macro that declares a placeholder "page" takes the column as that placeholder.
        let mut own = starter()?;
        own.placeholders.push(Placeholder {
            name: "Page".into(),
            ..Default::default()
        });
        let rows = rows_from_table(&own, &table(&[&["set", "page"], &["small", "7"]]), &[])?;
        assert_eq!(
            rows.first().map(|r| (r.page.clone(), r.values.get("Page").cloned())),
            Some((None, Some("7".into())))
        );
        Ok(())
    }

    /// A valve: a coil with its anchor on it, not beside it as the starter's is, and a
    /// placeholder of its own.
    fn valve() -> Result<Macro> {
        let tag = DeviceTag::parse("-Y1")?;
        Ok(Macro {
            name: "Valve".into(),
            symbols: vec![PlacedSymbol {
                id: "v1".into(),
                symbol: "wc.coil".into(),
                at: Point::new(20.0, 30.0),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag.clone()),
            }],
            devices: BTreeMap::from([(
                tag,
                Device {
                    description: "Valve {{Bar}} bar".into(),
                    ..Default::default()
                },
            )]),
            anchor: Point::new(20.0, 30.0),
            placeholders: vec![Placeholder {
                name: "Bar".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
    }

    #[test]
    fn a_macro_column_picks_the_macro_of_each_row() -> Result<()> {
        let m = starter()?;
        let asked = std::cell::RefCell::new(Vec::new());
        let find = |name: &str| {
            asked.borrow_mut().push(name.to_owned());
            if key(name) == "valve" {
                valve()
            } else {
                Err(Error::Invalid(format!("no macro {name:?}")))
            }
        };
        let rows = rows_from_table(
            &m,
            &table(&[
                &["Macro", "kW", "bar"],
                &["", "1", ""],
                &["valve", "", "2"],
                &[" VALVE ", "", "3"],
            ]),
            &[],
        )?;
        assert_eq!(rows.get(1).and_then(|r| r.r#macro.as_deref()), Some("valve"));
        // --set is for the rows of the macro given: the valve has no value sets to choose.
        let copies = apply_rows_with(&m, &rows, Some("small"), &find)?;
        let descriptions: Vec<String> = copies
            .iter()
            .flat_map(|m| m.devices.values().map(|d| d.description.clone()))
            .collect();
        assert_eq!(descriptions, ["Motor 1 kW", "Valve 2 bar", "Valve 3 bar"]);
        // Each name is looked up once.
        assert_eq!(*asked.borrow(), ["valve"]);
        // A row naming the macro the table drives takes --set as a row naming none does.
        let both = |name: &str| if key(name) == "starter" { starter() } else { find(name) };
        let rows = rows_from_table(&m, &table(&[&["macro", "kW"], &["Starter", "1"], &["", "2"]]), &[])?;
        let copies = apply_rows_with(&m, &rows, Some("big"), both)?;
        assert_eq!(copies.len(), 2);

        // A value for a placeholder the row's macro lacks, and a macro that cannot be found,
        // are refused with the row's line.
        let rows = rows_from_table(&m, &table(&[&["macro", "bar"], &["", "2"]]), &[1, 5])?;
        assert_eq!(
            err_of(apply_rows_with(&m, &rows, Some("small"), &find)),
            "line 5: macro \"Starter\": \"bar\" is not a placeholder"
        );
        let rows = rows_from_table(&m, &table(&[&["macro", "set"], &["Nope", ""]]), &[1, 3])?;
        assert_eq!(
            err_of(apply_rows_with(&m, &rows, None, &find)),
            "line 3: no macro \"Nope\""
        );
        // apply_rows finds no other macro.
        let rows = rows_from_table(&m, &table(&[&["macro"], &["valve"]]), &[])?;
        assert!(err_of(apply_rows(&m, &rows, None)).starts_with("line 2: no macro \"valve\""));
        // Without the column, a column that is no placeholder is still refused.
        assert!(
            err_of(rows_from_table(&m, &table(&[&["bar"], &["2"]]), &[])).contains("is not one of its placeholders")
        );
        Ok(())
    }

    #[test]
    fn rules_pick_the_macro_of_a_row_from_another_column() -> Result<()> {
        let m = starter()?;
        let find = |name: &str| {
            if key(name) == "valve" {
                valve()
            } else {
                Err(Error::Invalid(format!("no macro {name:?}")))
            }
        };
        let rules = [MacroRule::parse("Type = Valve : valve")?];
        let rows = rows_from_table_ruled(
            &m,
            &table(&[
                &["macro", "type", "kW", "bar"],
                &["", "dol", "1", ""],
                &["", " VALVE ", "", "2"],
                // The macro column wins over a rule.
                &["Starter", "valve", "3", ""],
            ]),
            &[],
            &rules,
        )?;
        let picked: Vec<Option<&str>> = rows.iter().map(|r| r.r#macro.as_deref()).collect();
        assert_eq!(picked, [None, Some("valve"), Some("Starter")]);
        // Of two rules a row matches, the first wins.
        for (first, second) in [("valve", "Starter"), ("Starter", "valve")] {
            let both = [
                MacroRule::parse(&format!("type=valve:{first}"))?,
                MacroRule::parse(&format!("TYPE=Valve:{second}"))?,
            ];
            let rows = rows_from_table_ruled(&m, &table(&[&["type"], &["valve"]]), &[], &both)?;
            assert_eq!(rows.first().and_then(|r| r.r#macro.as_deref()), Some(first));
        }
        // The type column only chooses: neither macro has a placeholder for it.
        let both = |name: &str| if key(name) == "starter" { starter() } else { find(name) };
        let copies = apply_rows_with(&m, &rows, Some("small"), both)?;
        let descriptions: Vec<String> = copies
            .iter()
            .flat_map(|m| m.devices.values().map(|d| d.description.clone()))
            .collect();
        assert_eq!(descriptions, ["Motor 1 kW", "Valve 2 bar", "Motor 3 kW"]);
        // A rule may read a placeholder's column too: its value still fills the placeholder
        // of a macro that has it, and is not given to one that lacks it.
        let rules = [MacroRule::parse("kW=0.5:valve")?];
        let rows = rows_from_table_ruled(&m, &table(&[&["kW", "bar"], &["0.5", "2"], &["4", ""]]), &[], &rules)?;
        let copies = apply_rows_with(&m, &rows, Some("small"), both)?;
        let descriptions: Vec<String> = copies
            .iter()
            .flat_map(|m| m.devices.values().map(|d| d.description.clone()))
            .collect();
        assert_eq!(descriptions, ["Valve 2 bar", "Motor 4 kW"]);

        // A rule's column must be in the table, and a rule is written column=value:macro.
        assert_eq!(
            err_of(rows_from_table_ruled(
                &m,
                &table(&[&["kW"], &["1"]]),
                &[],
                &[MacroRule::parse("type=x:valve")?]
            )),
            "macro \"Starter\": rule \"type=x:valve\": the table has no column \"type\""
        );
        for bad in ["type=x", "type:valve", "=x:valve", "type=:valve", "type=x:"] {
            assert!(
                err_of(MacroRule::parse(bad)).contains("write it as column=value:macro"),
                "{bad}"
            );
        }
        // A value may hold `=` and `:`; the macro is after the last `:`.
        let rule = MacroRule::parse("ratio=1:2=a:valve")?;
        assert_eq!(
            (rule.column.as_str(), rule.value.as_str(), rule.r#macro.as_str()),
            ("ratio", "1:2=a", "valve")
        );
        Ok(())
    }

    #[test]
    fn copies_joined_down_run_their_rails_on_through_a_page_column() -> Result<()> {
        let free = |x: f64, y: f64| Endpoint::Point { at: Point::new(x, y) };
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
        // A control rung: L+ and M down both sides, a rung between them.
        let rung = Macro {
            name: "Rung".into(),
            wires: vec![
                wire("w1", free(0.0, 0.0), free(0.0, 40.0)),
                wire("w2", free(300.0, 0.0), free(300.0, 40.0)),
                wire("w3", free(0.0, 20.0), free(300.0, 20.0)),
            ],
            ..Default::default()
        };
        assert_eq!(
            end_rows(&rung),
            (
                vec![Point::new(0.0, 0.0), Point::new(300.0, 0.0)],
                vec![Point::new(0.0, 40.0), Point::new(300.0, 40.0)]
            )
        );
        let down = Join {
            down: true,
            ..Default::default()
        };
        let mut project = Project::new("x");
        let done = generate_with(
            &mut project,
            &vec![rung.clone(); 3],
            &[],
            |_| None,
            PageSize::A3,
            "Rungs",
            &down,
        )?;
        assert_eq!(
            (done.pages.len(), done.downs, done.joins),
            (1, 4, 0),
            "two wires down between each two copies"
        );
        let page = project
            .page(&done.pages[0])
            .ok_or_else(|| Error::Invalid("page".into()))?;
        // The wires down are 30 mm, from a copy's bottom to the next copy's top: the rung's
        // own wires are 40 and 300 mm.
        let length = |w: &Wire| match (&w.from, &w.to) {
            (Endpoint::Point { at: a }, Endpoint::Point { at: b }) => Some((b.x - a.x).abs() + (b.y - a.y).abs()),
            _ => None,
        };
        let downs: Vec<&Wire> = page
            .wires
            .iter()
            .filter(|w| length(w).is_some_and(|l| (l - 40.0).abs() > 1e-9 && (l - 300.0).abs() > 1e-9))
            .collect();
        assert_eq!(downs.len(), 4);
        for w in &downs {
            let (Endpoint::Point { at: a }, Endpoint::Point { at: b }) = (&w.from, &w.to) else {
                unreachable!("wires down join free ends");
            };
            assert!((a.x - b.x).abs() < 1e-9 && b.y > a.y, "{a:?} {b:?}");
        }
        // Without `down` nothing is joined.
        let mut plain = Project::new("x");
        let done = generate_with(
            &mut plain,
            &vec![rung.clone(); 3],
            &[],
            |_| None,
            PageSize::A3,
            "Rungs",
            &Join::default(),
        )?;
        assert_eq!(done.downs, 0);
        // A copy on a new page is joined to the one above on the page before through a pair of
        // interruption points for each rail, one tag per rail on every page.
        let mut long = Project::new("x");
        let done = generate_with(
            &mut long,
            &vec![rung.clone(); 12],
            &[],
            |_| None,
            PageSize::A3,
            "Rungs",
            &down,
        )?;
        let pages = done.pages.len();
        assert!(pages > 1, "{:?}", done.pages);
        assert_eq!(done.downs, 2 * (12 - pages));
        assert_eq!((done.breaks, done.down_breaks), (0, 2 * (pages - 1)));
        let points: Vec<(String, String, crate::geom::Rotation)> = done
            .pages
            .iter()
            .filter_map(|id| long.page(id))
            .flat_map(|p| p.symbols.iter().map(move |s| (p.id.clone(), s)))
            .filter(|(_, s)| s.symbol == BREAK_SYMBOL)
            .map(|(page, s)| {
                (
                    page,
                    s.tag.as_ref().map(ToString::to_string).unwrap_or_default(),
                    s.rotation,
                )
            })
            .collect();
        for tag in ["-JOIN1", "-JOIN2"] {
            let of: Vec<_> = points.iter().filter(|(_, t, _)| t == tag).collect();
            assert_eq!(of.len(), 2 * (pages - 1), "{points:?}");
        }
        // On the first page the arrows point down out of the last copy, on the next up out of
        // the first.
        let first = &done.pages[0];
        assert!(
            points
                .iter()
                .filter(|(p, _, _)| p == first)
                .all(|(_, _, r)| *r == crate::geom::Rotation::R0),
            "{points:?}"
        );
        assert!(
            points
                .iter()
                .any(|(p, _, r)| p != first && *r == crate::geom::Rotation::R180),
            "{points:?}"
        );
        // The wire ends there are on the interruption points' pins.
        let page = long.page(first).ok_or_else(|| Error::Invalid("page".into()))?;
        let on_pins = page
            .wires
            .iter()
            .flat_map(|w| [&w.from, &w.to])
            .filter(|e| matches!(e, Endpoint::Pin { .. }))
            .count();
        assert_eq!(on_pins, 2);
        // Joined across and down, every interruption point takes a wire end: an end already on
        // one is not given a second.
        let both = Join {
            across: true,
            down: true,
            ..Default::default()
        };
        let mut crossed = Project::new("x");
        let done = generate_with(
            &mut crossed,
            &vec![rung.clone(); 12],
            &[],
            |_| None,
            PageSize::A3,
            "Rungs",
            &both,
        )?;
        let mut points = 0;
        for id in &done.pages {
            let page = crossed.page(id).ok_or_else(|| Error::Invalid("page".into()))?;
            for s in page.symbols.iter().filter(|s| s.symbol == BREAK_SYMBOL) {
                points += 1;
                let wired = page
                    .wires
                    .iter()
                    .flat_map(|w| [&w.from, &w.to])
                    .any(|e| matches!(e, Endpoint::Pin { item, .. } if *item == s.id));
                assert!(wired, "{} on {id} has no wire", s.id);
            }
        }
        assert_eq!(points, 2 * (done.breaks + done.down_breaks));
        // A rail is carried on with its tag only through wires: two wires that only line up
        // above and below a gap are two rails, each with a tag of its own at a break.
        let gapped = Macro {
            name: "Gapped".into(),
            wires: vec![
                wire("w1", free(0.0, 0.0), free(0.0, 15.0)),
                wire("w2", free(0.0, 25.0), free(0.0, 40.0)),
                wire("w3", free(300.0, 0.0), free(300.0, 40.0)),
            ],
            ..Default::default()
        };
        let mut split = Project::new("x");
        let done = generate_with(
            &mut split,
            &vec![gapped; 24],
            &[],
            |_| None,
            PageSize::A3,
            "Rungs",
            &down,
        )?;
        assert!(done.pages.len() > 2, "{:?}", done.pages);
        let tags: BTreeSet<String> = done
            .pages
            .iter()
            .filter_map(|id| split.page(id))
            .flat_map(|p| &p.symbols)
            .filter(|s| s.symbol == BREAK_SYMBOL)
            .filter_map(|s| s.tag.as_ref().map(ToString::to_string))
            .collect();
        // The right rail keeps one tag; the left one takes a new tag at each page break.
        assert_eq!(tags.len(), 1 + (done.pages.len() - 1), "{tags:?}");
        // Narrow copies side by side are joined only to the copy below in their column.
        let narrow = Macro {
            name: "Narrow".into(),
            wires: vec![wire("w1", free(0.0, 0.0), free(0.0, 40.0))],
            ..Default::default()
        };
        let mut side = Project::new("x");
        let done = generate_with(&mut side, &vec![narrow; 4], &[], |_| None, PageSize::A3, "Rungs", &down)?;
        assert_eq!((done.pages.len(), done.downs), (1, 0), "four copies fit one page row");
        Ok(())
    }

    #[test]
    fn joined_copies_run_their_rails_on_through_a_page_row() -> Result<()> {
        let free = |x: f64, y: f64| Endpoint::Point { at: Point::new(x, y) };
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
        // Two rails 40 mm long, and a drop from the upper one whose free end is no edge.
        let rail = Macro {
            name: "Rail".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(40.0, 10.0)),
                wire("w2", free(0.0, 20.0), free(40.0, 20.0)),
                wire("w3", free(20.0, 10.0), free(20.0, 30.0)),
            ],
            anchor: Point::new(0.0, 10.0),
            ..Default::default()
        };
        assert_eq!(
            open_ends(&rail),
            (
                vec![Point::new(0.0, 10.0), Point::new(0.0, 20.0)],
                vec![Point::new(40.0, 10.0), Point::new(40.0, 20.0)]
            )
        );
        let copies = vec![rail.clone(); 3];
        let mut project = Project::new("x");
        let done = generate_joined(&mut project, &copies, &[], |_| None, PageSize::A3, "Rails", true)?;
        assert_eq!(
            (done.pages.len(), done.joins),
            (1, 4),
            "two joins between each two copies"
        );
        let page = project
            .page(&done.pages[0])
            .ok_or_else(|| Error::Invalid("page".into()))?;
        assert_eq!(page.wires.len(), 3 * 3 + 4);
        // The copies' own wires are 40 mm rails and a 20 mm drop; the joins are what is left.
        let length = |w: &Wire| match (&w.from, &w.to) {
            (Endpoint::Point { at: a }, Endpoint::Point { at: b }) => (b.x - a.x).abs() + (b.y - a.y).abs(),
            _ => 0.0,
        };
        let is_join = |w: &&Wire| (length(w) - 40.0).abs() > 1e-9 && (length(w) - 20.0).abs() > 1e-9;
        let joins: Vec<&Wire> = page.wires.iter().filter(is_join).collect();
        assert_eq!(joins.len(), 4);
        // Each join runs level from a rail end of one copy to a rail end of the next.
        let key = |p: &Point| ((p.x * 10.0).round() as i64, (p.y * 10.0).round() as i64);
        let ends: BTreeSet<(i64, i64)> = page
            .wires
            .iter()
            .filter(|w| !is_join(w))
            .flat_map(|w| [&w.from, &w.to])
            .filter_map(|e| match e {
                Endpoint::Point { at } => Some(key(at)),
                _ => None,
            })
            .collect();
        for j in &joins {
            let (Endpoint::Point { at: a }, Endpoint::Point { at: b }) = (&j.from, &j.to) else {
                return Err(Error::Invalid("a join ends on a pin".into()));
            };
            assert!((a.y - b.y).abs() < 1e-9 && b.x - a.x >= GAP - 1e-9, "{a:?} {b:?}");
            assert!(ends.contains(&key(a)) && ends.contains(&key(b)), "{a:?} {b:?}");
        }
        // Without join nothing is added; a rail at another height is not joined.
        let mut plain = Project::new("x");
        let done = generate_titled(&mut plain, &copies, &[], |_| None, PageSize::A3, "Rails")?;
        assert_eq!(done.joins, 0);
        let mut low = rail.clone();
        for w in &mut low.wires {
            for e in [&mut w.from, &mut w.to] {
                if let Endpoint::Point { at } = e {
                    at.y += 5.0;
                }
            }
        }
        let mut mixed = Project::new("x");
        let done = generate_joined(&mut mixed, &[rail, low], &[], |_| None, PageSize::A3, "Rails", true)?;
        assert_eq!(done.joins, 0);
        Ok(())
    }

    /// A rail goes on over a row or page break through a pair of interruption points per rail,
    /// one tag per rail for all its breaks, the first tag the project does not use.
    /// Fed rails start at interruption points with the tags given, top to bottom, and keep
    /// those tags at every break; a rail below the last tag breaks as `-JOIN` as before.
    #[test]
    fn fed_rails_start_at_the_project_s_interruption_points() -> Result<()> {
        let free = |x: f64, y: f64| Endpoint::Point { at: Point::new(x, y) };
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
        // 250 mm rails: one copy to a row of an A3 page.
        let rail = Macro {
            name: "Rail".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(250.0, 10.0)),
                wire("w2", free(0.0, 20.0), free(250.0, 20.0)),
            ],
            ..Default::default()
        };
        let l1 = DeviceTag::parse("-L1")?;
        let mut project = Project::new("x");
        let done = generate_fed(
            &mut project,
            &vec![rail.clone(); 2],
            &[],
            |_| None,
            PageSize::A3,
            "Rails",
            true,
            std::slice::from_ref(&l1),
        )?;
        assert_eq!((done.feeds, done.breaks), (1, 2));
        let page = project
            .page(&done.pages[0])
            .ok_or_else(|| Error::Invalid("page".into()))?;
        let tagged = |tag: &str| {
            page.symbols
                .iter()
                .filter(|s| s.symbol == BREAK_SYMBOL && s.tag.as_ref().is_some_and(|t| t.to_string() == tag))
                .map(|s| (s.at, s.rotation))
                .collect::<Vec<_>>()
        };
        // -L1: the feed at the first copy's top left end, pointing into it, then the pair at
        // the row break. The lower rail is fed by nothing and breaks as -JOIN1.
        let fed = tagged("-L1");
        assert_eq!(fed.len(), 3, "{fed:?}");
        let first = fed.iter().map(|(at, _)| at.x).fold(f64::INFINITY, f64::min);
        assert!(
            fed.iter()
                .any(|(at, r)| at.x == first && *r == crate::geom::Rotation::R90),
            "{fed:?}"
        );
        assert_eq!(tagged("-JOIN1").len(), 2);
        // More tags than ends is refused, and nothing changes.
        let before = project.clone();
        let three = [l1.clone(), DeviceTag::parse("-L2")?, DeviceTag::parse("-L3")?];
        let err = generate_fed(
            &mut project,
            std::slice::from_ref(&rail),
            &[],
            |_| None,
            PageSize::A3,
            "Rails",
            true,
            &three,
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
        assert!(
            err.contains("3 feed tag(s), but the first copy (Rail) has 2 free wire end(s)"),
            "{err}"
        );
        assert_eq!(project, before);
        // A feed tag the first copy gives one of its devices is refused: it would name both.
        let mut tagged = rail.clone();
        tagged.symbols.push(PlacedSymbol {
            id: "s1".into(),
            symbol: "wc.coil".into(),
            at: Point::new(100.0, 30.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(DeviceTag::parse("-K1")?),
        });
        let k1 = [DeviceTag::parse("-K1")?];
        let mut fresh = Project::new("x");
        let err = generate_fed(&mut fresh, &[tagged], &[], |_| None, PageSize::A3, "Rails", true, &k1)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            err.contains("feed tag -K1 is a tag the first copy (Rail) gives"),
            "{err}"
        );
        assert_eq!(fresh, Project::new("x"));
        assert_eq!(project, before);
        Ok(())
    }

    #[test]
    fn joined_rails_go_on_over_a_row_break_through_interruption_points() -> Result<()> {
        let free = |x: f64, y: f64| Endpoint::Point { at: Point::new(x, y) };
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
        // 250 mm rails: one copy to a row of an A3 page.
        let rail = Macro {
            name: "Rail".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(250.0, 10.0)),
                wire("w2", free(0.0, 20.0), free(250.0, 20.0)),
            ],
            ..Default::default()
        };
        let mut project = Project::new("x");
        project.devices.insert(DeviceTag::parse("-JOIN1")?, Device::default());
        let done = generate_joined(
            &mut project,
            &vec![rail.clone(); 3],
            &[],
            |_| None,
            PageSize::A3,
            "Rails",
            true,
        )?;
        assert_eq!((done.pages.len(), done.joins, done.breaks), (1, 0, 4));
        let page = project
            .page(&done.pages[0])
            .ok_or_else(|| Error::Invalid("page".into()))?;
        let breaks: Vec<&PlacedSymbol> = page.symbols.iter().filter(|s| s.symbol == BREAK_SYMBOL).collect();
        assert_eq!(breaks.len(), 8);
        let tags: BTreeMap<String, usize> = breaks.iter().fold(BTreeMap::new(), |mut n, s| {
            *n.entry(s.tag.as_ref().map(|t| t.to_string()).unwrap_or_default())
                .or_default() += 1;
            n
        });
        assert_eq!(
            tags,
            BTreeMap::from([("-JOIN2".to_owned(), 4), ("-JOIN3".to_owned(), 4)])
        );
        // Every rail end at a break ends on its interruption point's pin; the outer ends stay free.
        let on_pins = page
            .wires
            .iter()
            .flat_map(|w| [&w.from, &w.to])
            .filter(|e| matches!(e, Endpoint::Pin { pin, .. } if pin == "1"))
            .count();
        assert_eq!(on_pins, 8);
        for b in &breaks {
            let ends_here = page.wires.iter().any(|w| {
                [&w.from, &w.to]
                    .iter()
                    .any(|e| matches!(e, Endpoint::Pin { item, .. } if *item == b.id))
            });
            assert!(ends_here, "{}", b.id);
        }
        // An arrow on a right edge points right; one on a left edge points left.
        let right = breaks
            .iter()
            .filter(|s| s.rotation == crate::geom::Rotation::R270)
            .count();
        assert_eq!(right, 4);
        // A rail whose copies swap its height keeps its one tag at each break: the tags of
        // the right-hand points of rows 1 and 2, top to bottom, are X Y then Y X.
        let crossed = Macro {
            name: "Crossed".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(250.0, 20.0)),
                wire("w2", free(0.0, 20.0), free(250.0, 10.0)),
            ],
            ..Default::default()
        };
        let mut swapped = Project::new("x");
        let done = generate_joined(
            &mut swapped,
            &vec![crossed; 3],
            &[],
            |_| None,
            PageSize::A3,
            "Rails",
            true,
        )?;
        let page = swapped
            .page(&done.pages[0])
            .ok_or_else(|| Error::Invalid("page".into()))?;
        let mut right_side: Vec<(f64, String)> = page
            .symbols
            .iter()
            .filter(|s| s.symbol == BREAK_SYMBOL && s.rotation == crate::geom::Rotation::R270)
            .map(|s| (s.at.y, s.tag.as_ref().map(|t| t.to_string()).unwrap_or_default()))
            .collect();
        right_side.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tags: Vec<&str> = right_side.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(tags, ["-JOIN1", "-JOIN2", "-JOIN2", "-JOIN1"]);
        // A rail end that meets another wire's segment (a T) is no open end: no interruption
        // point parts it from that wire.
        let tee = Macro {
            name: "Tee".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(250.0, 10.0)),
                wire("w2", free(250.0, 0.0), free(250.0, 20.0)),
            ],
            ..Default::default()
        };
        assert_eq!(tee_ends(&tee), vec![Point::new(250.0, 10.0)]);
        let mut teed = Project::new("x");
        let done = generate_joined(&mut teed, &vec![tee; 2], &[], |_| None, PageSize::A3, "Rails", true)?;
        assert_eq!(done.breaks, 0);
        // On one row a T end on the right edge is still joined to the next copy.
        let short_tee = Macro {
            name: "Short tee".into(),
            wires: vec![
                wire("w1", free(0.0, 10.0), free(40.0, 10.0)),
                wire("w2", free(40.0, 0.0), free(40.0, 20.0)),
            ],
            ..Default::default()
        };
        let mut row = Project::new("x");
        let done = generate_joined(
            &mut row,
            &vec![short_tee; 2],
            &[],
            |_| None,
            PageSize::A3,
            "Rails",
            true,
        )?;
        assert_eq!((done.joins, done.breaks), (1, 0));
        let page = row.page(&done.pages[0]).ok_or_else(|| Error::Invalid("page".into()))?;
        let join = page.wires.last().ok_or_else(|| Error::Invalid("no join".into()))?;
        let (Endpoint::Point { at: a }, Endpoint::Point { at: b }) = (&join.from, &join.to) else {
            return Err(Error::Invalid("a join ends on a pin".into()));
        };
        assert!((a.y - b.y).abs() < 1e-9 && b.x > a.x, "{a:?} {b:?}");
        // A tag a placed copy takes is not given to an interruption point.
        let mut tagged = rail.clone();
        tagged.symbols.push(PlacedSymbol {
            id: "s1".into(),
            symbol: "wc.coil".into(),
            at: Point::new(100.0, 30.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(DeviceTag::parse("-JOIN1")?),
        });
        let mut own = Project::new("x");
        let done = generate_joined(&mut own, &vec![tagged; 2], &[], |_| None, PageSize::A3, "Rails", true)?;
        let page = own.page(&done.pages[0]).ok_or_else(|| Error::Invalid("page".into()))?;
        let tags_of = |kind: &str| -> BTreeSet<String> {
            page.symbols
                .iter()
                .filter(|s| s.symbol == kind)
                .filter_map(|s| s.tag.as_ref().map(|t| t.to_string()))
                .collect()
        };
        assert_eq!(tags_of(BREAK_SYMBOL).len(), 2);
        assert!(
            tags_of(BREAK_SYMBOL).is_disjoint(&tags_of("wc.coil")),
            "{:?}",
            tags_of("wc.coil")
        );
        // Without join no break is drawn.
        let mut plain = Project::new("x");
        let done = generate_titled(&mut plain, &vec![rail; 3], &[], |_| None, PageSize::A3, "Rails")?;
        assert_eq!(done.breaks, 0);
        Ok(())
    }

    #[test]
    fn copies_of_macros_anchored_differently_do_not_overlap() -> Result<()> {
        let (m, v) = (
            starter()?.apply(Some("small"), &BTreeMap::new())?,
            valve()?.apply(None, &BTreeMap::from([("Bar".to_owned(), "2".to_owned())]))?,
        );
        let copies: Vec<Macro> = (0..30)
            .map(|i| if i % 2 == 0 { m.clone() } else { v.clone() })
            .collect();
        let mut project = Project::new("x");
        let done = generate(&mut project, &copies, |_| None, PageSize::A4, "Mixed")?;
        assert_eq!(done.copies, 30);
        let (w, h) = PageSize::A4.mm();
        let band = project.meta.template.band_height();
        for page in &project.pages {
            let boxes: Vec<(Point, Point)> = page.symbols.iter().map(|s| Symbol::unknown_bounds(s.at)).collect();
            for (i, (a, b)) in boxes.iter().enumerate() {
                assert!(a.x >= FRAME_MARGIN + INSET && b.x <= w - FRAME_MARGIN - INSET, "{a:?}");
                assert!(
                    a.y >= FRAME_MARGIN + INSET && b.y <= h - FRAME_MARGIN - band - INSET,
                    "{a:?}"
                );
                for (c, d) in boxes.iter().skip(i + 1) {
                    let apart = b.x <= c.x || d.x <= a.x || b.y <= c.y || d.y <= a.y;
                    assert!(apart, "{a:?} {b:?} overlaps {c:?} {d:?}");
                }
            }
        }
        // The anchors of a row are lined up: the starter's coil is 20 mm below its anchor,
        // the valve's on it.
        let page = project.pages.first().ok_or(Error::Invalid("no page".into()))?;
        let at: Vec<Point> = page.symbols.iter().take(2).map(|s| s.at).collect();
        assert_eq!(at.first().map(|p| p.y - 20.0), at.get(1).map(|p| p.y));
        Ok(())
    }

    #[test]
    fn the_extent_holds_every_copy_s_texts_and_the_pins() -> Result<()> {
        let m = starter()?;
        let label = |text: &str| -> Result<Macro> {
            let mut c = m.apply(Some("small"), &BTreeMap::new())?;
            c.graphics.push(Shape::Text {
                at: Point::new(20.0, 40.0),
                text: text.into(),
                height: 5.0,
                align: Align::Left,
                angle: 0.0,
            });
            Ok(c)
        };
        let (short, long) = (label("M1")?, label("Main extract fan, north wing")?);
        let width = crate::font::text_width_mm("Main extract fan, north wing", 5.0);
        let (_, max) = extent(&[short.clone(), long.clone()], |_| None);
        assert!((max.x - (20.0 + width)).abs() < 1e-9, "{max:?}");
        // The copies stay apart on the page: the second starts past the long label.
        let mut project = Project::new("x");
        // A later copy's longer label sets the pitch for all of them.
        let copies = [short.clone(), long, short];
        generate(&mut project, &copies, |_| None, PageSize::A3, "Fans")?;
        // Every label stays inside the frame.
        let (fx0, fx1) = (FRAME_MARGIN, PageSize::A3.mm().0 - FRAME_MARGIN);
        for page in &project.pages {
            for g in &page.graphics {
                let mut pts = Vec::new();
                drawn_points(g, &mut pts);
                assert!(pts.iter().all(|p| p.x >= fx0 && p.x <= fx1), "{g:?}");
            }
        }
        let xs: Vec<f64> = project
            .pages
            .iter()
            .flat_map(|p| p.symbols.iter().map(|s| s.at.x))
            .collect();
        assert!(xs.windows(2).all(|w| w[1] - w[0] >= width + GAP - 1e-9), "{xs:?}");
        // A pin far out on a symbol that draws nothing counts too.
        let def = Symbol {
            id: "wc.coil".into(),
            pins: vec![crate::symbol::Pin {
                name: "1".into(),
                at: Point::new(400.0, 0.0),
                dir: Default::default(),
                ..Default::default()
            }],
            name: "Coil".into(),
            category: String::new(),
            letter_code: String::new(),
            role: Default::default(),
            graphics: Vec::new(),
            tag_at: Point::default(),
            description: String::new(),
            source: String::new(),
        };
        let one = m.apply(Some("small"), &BTreeMap::new())?;
        let ext = extent(std::slice::from_ref(&one), |_| Some(def.clone()));
        assert_eq!(ext.1.x, 420.0);
        let err = err_of(generate(
            &mut Project::new("x"),
            std::slice::from_ref(&one),
            |_| Some(def.clone()),
            PageSize::A4,
            "Wide",
        ));
        assert!(err.contains("does not fit"), "{err}");
        // A symbol drawn as text alone counts as wide as the text is drawn.
        let words = "Emergency stop, main cabinet";
        let def = Symbol {
            pins: Vec::new(),
            graphics: vec![Shape::Text {
                at: Point::default(),
                text: words.into(),
                height: 5.0,
                align: Align::Left,
                angle: 0.0,
            }],
            ..def
        };
        let at = one.symbols.first().map(|s| s.at).unwrap_or_default();
        let ext = extent(std::slice::from_ref(&one), |_| Some(def.clone()));
        let width = crate::font::text_width_mm(words, 5.0);
        assert!(ext.1.x >= at.x + width - 1e-9, "{ext:?} {at:?}");
        // Copies placed with it keep their texts apart.
        let copies = [one.clone(), one.clone(), one];
        let mut project = Project::new("x");
        generate(&mut project, &copies, |_| Some(def.clone()), PageSize::A3, "Stops")?;
        let mut xs: Vec<f64> = project
            .pages
            .iter()
            .flat_map(|p| p.symbols.iter().filter(|s| s.symbol == "wc.coil").map(|s| s.at.x))
            .collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        assert!(
            xs.len() == 3 && xs.windows(2).all(|w| w[1] - w[0] >= width + GAP - 1e-9),
            "{xs:?}"
        );
        Ok(())
    }

    #[test]
    fn a_symbol_s_device_tag_counts_as_drawn() -> Result<()> {
        let one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        let s = one.symbols.first().ok_or(Error::Invalid("no symbol".into()))?;
        let tag = s.tag.clone().ok_or(Error::Invalid("no tag".into()))?;
        // The tag sits 30 mm left of the symbol, right-aligned: it grows further left.
        let def = Symbol {
            id: "wc.coil".into(),
            pins: Vec::new(),
            name: "Coil".into(),
            category: String::new(),
            letter_code: String::new(),
            role: Default::default(),
            graphics: Vec::new(),
            tag_at: Point::new(-30.0, 0.0),
            description: String::new(),
            source: String::new(),
        };
        let (min, _) = extent(std::slice::from_ref(&one), |_| Some(def.clone()));
        let width = crate::font::text_width_mm(&format!("-{}9999", tag.letter_code()), TAG_HEIGHT);
        assert!(min.x <= s.at.x - 30.0 - width + 1e-9, "{min:?}");
        // A tag with no number yet: once -K1 to -K999 are taken, a copy is placed as -K1000,
        // a digit wider than any three-digit allowance.
        let mut bare = one.clone();
        if let Some(first) = bare.symbols.first_mut() {
            first.tag = Some(crate::tag::DeviceTag::parse("-K")?);
        }
        let (min, _) = extent(std::slice::from_ref(&bare), |_| Some(def.clone()));
        let width = crate::font::text_width_mm("-K1000", TAG_HEIGHT);
        assert!(min.x <= s.at.x - 30.0 - width + 1e-9, "{min:?}");
        // A level under a renumbered parent: -K.1 is placed as -K1000.1 beside -K1000.
        if let Some(first) = bare.symbols.first_mut() {
            first.tag = Some(crate::tag::DeviceTag::parse("-K.1")?);
        }
        let (min, _) = extent(std::slice::from_ref(&bare), |_| Some(def.clone()));
        let width = crate::font::text_width_mm("-K1000.1", TAG_HEIGHT);
        assert!(min.x <= s.at.x - 30.0 - width + 1e-9, "{min:?}");
        Ok(())
    }

    #[test]
    fn a_coil_s_contact_lines_count_as_drawn() -> Result<()> {
        use crate::symbol::{Pin, SymbolRole};
        let mut one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        let tag = DeviceTag::parse("-Q1")?;
        // The coil at (20, 30) draws down to y = 40; three contacts of its tag sit far off to the
        // right, so only the lines under the coil reach below and right of the coil.
        for i in 0..3 {
            one.symbols.push(PlacedSymbol {
                id: format!("c{i}"),
                symbol: "wc.no".into(),
                at: Point::new(30.0 + 2.0 * i as f64, 30.0),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag.clone()),
            });
        }
        let def = |id: &str, role: SymbolRole, pins: &[&str], bottom: f64| Symbol {
            id: id.into(),
            pins: pins
                .iter()
                .map(|n| Pin {
                    name: (*n).into(),
                    at: Point::new(0.0, 0.0),
                    dir: Default::default(),
                    description: String::new(),
                })
                .collect(),
            name: id.into(),
            category: String::new(),
            letter_code: String::new(),
            role,
            graphics: vec![Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, bottom),
            }],
            tag_at: Point::new(-5.0, 0.0),
            description: String::new(),
            source: String::new(),
        };
        let coil = def("wc.coil", SymbolRole::Main, &["A1", "A2"], 10.0);
        let contact = def("wc.no", SymbolRole::Auxiliary, &["13", "14"], 1.0);
        let lookup = |coil: &Symbol| {
            let (coil, contact) = (coil.clone(), contact.clone());
            move |id: &str| Some(if id == "wc.no" { contact.clone() } else { coil.clone() })
        };
        let (_, max) = extent(std::slice::from_ref(&one), lookup(&coil));
        // Third line's baseline at 40 + 3.5 + 2 * 2.6, starting 5 mm right of the coil.
        let last = crate::xref::contact_line_at(Point::new(20.0, 30.0), 40.0, 2);
        assert!(max.y >= last.y - 1e-9, "{max:?}");
        let width = crate::font::text_width_mm("13-14 9999/99.W", crate::xref::HEIGHT);
        assert!(max.x >= 25.0 + width - 1e-9, "{max:?}");
        // A breaker lists them too while the copy has no coil of its tag ...
        let breaker = def("wc.coil", SymbolRole::Standalone, &[], 10.0);
        let (_, max) = extent(std::slice::from_ref(&one), lookup(&breaker));
        assert!(max.y >= last.y - 1e-9, "{max:?}");
        // ... and a symbol that lists nothing reaches only as low as its own graphics.
        let plain = def("wc.coil", SymbolRole::Auxiliary, &[], 10.0);
        let (_, max) = extent(std::slice::from_ref(&one), lookup(&plain));
        assert!(max.y < 41.0, "{max:?}");
        // Pages after `PNL-3` are numbered `PNL-4` on: the prefix counts in each line's width,
        // as do more digits than four once the numbers run that high.
        assert_eq!(widest_location("PNL-", 4), "PNL-9999/99.W");
        assert_eq!(widest_location("", 123_456), "999999/99.W");
        // Pages ` 0` and `1` to `9999`: the next page after ` 0` skips every used number and
        // becomes ` 10000`, five digits, which the bound must hold.
        let reach = number_reach(0, 10_000, 1);
        assert!(reach >= 10_000, "{reach}");
        assert!(widest_location("", reach).len() >= "10000/99.W".len());
        let location = widest_location("PNL-", 4);
        let (_, max) = extent_with(std::slice::from_ref(&one), &lookup(&coil), &location);
        let width = crate::font::text_width_mm("13-14 PNL-9999/99.W", crate::xref::HEIGHT);
        assert!(max.x >= 25.0 + width - 1e-9, "{max:?}");
        Ok(())
    }

    #[test]
    fn a_dimension_s_label_counts_as_wide_as_it_is_drawn() -> Result<()> {
        let mut c = starter()?.apply(Some("small"), &BTreeMap::new())?;
        // A 1 mm dimension whose label is wider than its line.
        let dim = Shape::Dimension {
            a: Point::new(200.0, 40.0),
            b: Point::new(201.0, 40.0),
            offset: 10.0,
            height: 5.0,
        };
        c.graphics.push(dim.clone());
        let (min, max) = extent(std::slice::from_ref(&c), |_| None);
        let parts = dim.dimension_parts().unwrap_or_default();
        let mut label = Vec::new();
        for p in parts.iter().filter(|p| matches!(p, Shape::Text { .. })) {
            drawn_points(p, &mut label);
        }
        assert!(!label.is_empty());
        let (lmin, lmax) = bounds_of(&label);
        assert!(lmax.x > 201.0 && lmin.x < 200.0, "{lmin:?} {lmax:?}");
        assert!(min.x <= lmin.x && min.y <= lmin.y && max.x >= lmax.x && max.y >= lmax.y);
        // Copies placed with it keep their labels apart.
        let mut project = Project::new("x");
        generate(&mut project, &[c.clone(), c], |_| None, PageSize::A3, "Dims")?;
        let mut boxes = Vec::new();
        for g in project.pages.iter().flat_map(|p| &p.graphics) {
            for part in g.dimension_parts().unwrap_or_default() {
                if matches!(part, Shape::Text { .. }) {
                    let mut pts = Vec::new();
                    drawn_points(&part, &mut pts);
                    boxes.push(bounds_of(&pts));
                }
            }
        }
        assert_eq!(boxes.len(), 2);
        let [(a0, a1), (b0, b1)] = [boxes[0], boxes[1]];
        let apart = a1.x <= b0.x || b1.x <= a0.x || a1.y <= b0.y || b1.y <= a0.y;
        assert!(apart, "{boxes:?}");
        Ok(())
    }

    #[test]
    fn a_wire_label_counts_as_wide_as_it_is_drawn() -> Result<()> {
        let mut one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        // A 10 mm horizontal wire whose potential name is far wider than the wire.
        let name = "L1-MAIN-SUPPLY-FROM-THE-INCOMING-FEEDER";
        let wire = crate::project::Wire {
            id: "wl".into(),
            from: Endpoint::Point {
                at: Point::new(0.0, 0.0),
            },
            to: Endpoint::Point {
                at: Point::new(10.0, 0.0),
            },
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        };
        one.wires = vec![wire.clone()];
        let (plain_min, plain_max) = extent(std::slice::from_ref(&one), |_| None);
        one.wires = vec![crate::project::Wire {
            potential: Some(name.into()),
            ..wire
        }];
        let (min, max) = extent(std::slice::from_ref(&one), |_| None);
        let half = crate::font::text_width_mm(name, 2.0) / 2.0;
        assert!(
            min.x <= 5.0 - half + 1e-9 && max.x >= 5.0 + half - 1e-9,
            "{min:?} {max:?}"
        );
        assert!(min.x < plain_min.x && max.x >= plain_max.x);
        Ok(())
    }

    #[test]
    fn an_arc_counts_as_its_sweep_and_a_wire_number_not_at_all() -> Result<()> {
        let mut pts = Vec::new();
        drawn_points(
            &Shape::Arc {
                center: Point::new(0.0, 0.0),
                radius: 150.0,
                start: 0.0,
                end: 90.0,
            },
            &mut pts,
        );
        let (min, max) = bounds_of(&pts);
        assert!((min.x - 0.0).abs() < 1e-9 && (min.y - 0.0).abs() < 1e-9, "{min:?}");
        assert!((max.x - 150.0).abs() < 1e-9 && (max.y - 150.0).abs() < 1e-9, "{max:?}");
        let mut pts = Vec::new();
        drawn_points(
            &Shape::Arc {
                center: Point::new(0.0, 0.0),
                radius: 10.0,
                start: 45.0,
                end: 225.0,
            },
            &mut pts,
        );
        let (min, max) = bounds_of(&pts);
        assert!(
            (min.x + 10.0).abs() < 1e-9 && (max.y - 10.0).abs() < 1e-9,
            "{min:?} {max:?}"
        );
        assert!(max.x < 10.0 && min.y > -10.0, "{min:?} {max:?}");
        let arc = |start: f64, end: f64| {
            let mut pts = Vec::new();
            drawn_points(
                &Shape::Arc {
                    center: Point::new(0.0, 0.0),
                    radius: 10.0,
                    start,
                    end,
                },
                &mut pts,
            );
            bounds_of(&pts)
        };
        let close = |a: (Point, Point), b: (Point, Point)| {
            (a.0.x - b.0.x).abs() < 1e-6
                && (a.0.y - b.0.y).abs() < 1e-6
                && (a.1.x - b.1.x).abs() < 1e-6
                && (a.1.y - b.1.y).abs() < 1e-6
        };
        let circle = (Point::new(-10.0, -10.0), Point::new(10.0, 10.0));
        // 90 to 0 wraps round through 180 and 270: three quarters, as wide and high as the circle.
        assert!(close(arc(90.0, 0.0), circle), "{:?}", arc(90.0, 0.0));
        // Equal angles draw a full circle.
        assert!(close(arc(30.0, 30.0), circle), "{:?}", arc(30.0, 30.0));
        // Large angles end, and measure as the same quarter as small ones.
        assert!(close(arc(3600.0, 3690.0), arc(0.0, 90.0)), "{:?}", arc(3600.0, 3690.0));
        // 405 to -135 sweeps -180 degrees, backwards from 45 through 0 and -90 to -135.
        assert!(close(arc(405.0, -135.0), arc(-135.0, 45.0)), "{:?}", arc(405.0, -135.0));
        let (min, max) = arc(405.0, -135.0);
        assert!(
            (max.x - 10.0).abs() < 1e-6 && (min.y + 10.0).abs() < 1e-6,
            "{min:?} {max:?}"
        );
        let huge = arc(2.2204913818014264e18, 2.2204913818014264e18 + 1e6);
        assert!(huge.0.x.is_finite() && huge.1.x.is_finite());
        // A wire with only a number adds nothing: placing clears the number.
        let mut one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        let wire = crate::project::Wire {
            id: "wn".into(),
            from: Endpoint::Point {
                at: Point::new(0.0, 0.0),
            },
            to: Endpoint::Point {
                at: Point::new(10.0, 0.0),
            },
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        };
        one.wires = vec![wire.clone()];
        let plain = extent(std::slice::from_ref(&one), |_| None);
        one.wires = vec![crate::project::Wire {
            number: Some("A-VERY-LONG-SOURCE-WIRE-NUMBER-0001".into()),
            ..wire
        }];
        assert_eq!(extent(std::slice::from_ref(&one), |_| None), plain);
        Ok(())
    }

    #[test]
    fn a_cable_core_label_counts_with_the_cable_tag_placing_can_give() -> Result<()> {
        let mut one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        // A 10 mm horizontal wire, a core of `-W1`, which placing can renumber to `-W9999`.
        one.wires = vec![crate::project::Wire {
            id: "wc".into(),
            from: Endpoint::Point {
                at: Point::new(0.0, 0.0),
            },
            to: Endpoint::Point {
                at: Point::new(10.0, 0.0),
            },
            via: vec![],
            number: None,
            potential: None,
            cable: Some(crate::project::CableCore {
                cable: DeviceTag::parse("-W1")?,
                core: "BN".into(),
            }),
            route: Default::default(),
            spec: Default::default(),
        }];
        let (min, max) = extent(std::slice::from_ref(&one), |_| None);
        let half = crate::font::text_width_mm("-W9999:BN", 2.0) / 2.0;
        assert!(
            min.x <= 5.0 - half + 1e-9 && max.x >= 5.0 + half - 1e-9,
            "{min:?} {max:?}"
        );
        Ok(())
    }

    #[test]
    fn new_pages_come_after_every_page_with_free_ids() -> Result<()> {
        let one = starter()?.apply(Some("small"), &BTreeMap::new())?;
        for (numbers, want) in [
            (&["1", "12.3", "4"][..], "13"),
            (&["A7", "3"], "A8"),
            (&[" 4 ", "2"], " 5"),
            // ` 5` would be `5` once trimmed, which is taken.
            (&[" 4 ", "5"], " 6"),
            (&[], "1"),
        ] {
            let mut project = Project::new("x");
            for (i, n) in numbers.iter().enumerate() {
                // Ids differing only in case from the next free one are skipped.
                project.pages.push(Page::new(format!("P{:04}", i + 1), *n, "Old"));
            }
            let done = generate(&mut project, std::slice::from_ref(&one), |_| None, PageSize::A3, "New")?;
            let id = format!("p{:04}", numbers.len() + 1);
            assert_eq!(done.pages, std::slice::from_ref(&id));
            assert_eq!(project.page(&id).map(|p| p.number.as_str()), Some(want));
            assert_eq!(
                project.pages.last().map(|p| p.id.as_str()),
                Some(id.as_str()),
                "sorted last"
            );
        }
        let mut project = Project::new("x");
        project.pages.push(Page::new("p0001", u64::MAX.to_string(), "Last"));
        let err = err_of(generate(&mut project, &[one], |_| None, PageSize::A3, "New"));
        assert!(err.contains("no page number is left"), "{err}");
        Ok(())
    }

    #[test]
    fn a_macro_larger_than_the_page_changes_nothing() -> Result<()> {
        let mut m = starter()?.apply(Some("big"), &BTreeMap::new())?;
        m.graphics.push(Shape::Line {
            a: Point::new(0.0, 0.0),
            b: Point::new(500.0, 50.0),
        });
        let mut project = Project::new("x");
        let before = project.clone();
        let err = err_of(generate(&mut project, &[m.clone()], |_| None, PageSize::A4, "Motors"));
        assert!(err.contains("does not fit") && err.contains("A4 landscape"), "{err}");
        assert!(!err.contains("copy"), "{err}");
        // With more copies, the one too large is named.
        let small = starter()?.apply(Some("small"), &BTreeMap::new())?;
        let err = err_of(generate(&mut project, &[small, m], |_| None, PageSize::A4, "Motors"));
        assert!(err.contains("does not fit") && err.contains("(copy 2)"), "{err}");
        assert_eq!(project, before);
        Ok(())
    }

    #[test]
    fn the_new_pages_prefix_counts_in_whether_contact_lines_fit() -> Result<()> {
        use crate::symbol::{Pin, SymbolRole};
        let def = |id: &str, role: SymbolRole| Symbol {
            id: id.into(),
            pins: vec![Pin {
                name: "13".into(),
                at: Point::new(0.0, 0.0),
                dir: Default::default(),
                description: String::new(),
            }],
            name: id.into(),
            category: String::new(),
            letter_code: String::new(),
            role,
            graphics: vec![Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, 5.0),
            }],
            tag_at: Point::new(-1.0, 0.0),
            description: String::new(),
            source: String::new(),
        };
        let (coil, contact) = (def("wc.coil", SymbolRole::Main), def("wc.no", SymbolRole::Auxiliary));
        let symbol = |id: &str| Some(if id == "wc.no" { contact.clone() } else { coil.clone() });
        // The coil's contact line ends 1 mm inside the A3 drawing area when its location is
        // measured without a prefix; `PAGE-` makes it several millimetres wider.
        let area = PageSize::A3.mm().0 - 2.0 * (FRAME_MARGIN + INSET);
        let plain = crate::font::text_width_mm(&format!("13 {WIDEST_LOCATION}"), crate::xref::HEIGHT);
        let prefixed = crate::font::text_width_mm("13 PAGE-9999/99.W", crate::xref::HEIGHT);
        assert!(prefixed - plain > 2.0, "{plain} {prefixed}");
        let cx = area - 1.0 - crate::xref::INDENT - plain;
        let tag = DeviceTag::parse("-K1")?;
        let placed = |id: &str, symbol: &str, x: f64| PlacedSymbol {
            id: id.into(),
            symbol: symbol.into(),
            at: Point::new(x, 20.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(tag.clone()),
        };
        let m = Macro {
            name: "Relay".into(),
            symbols: vec![placed("k", "wc.coil", cx), placed("c", "wc.no", 20.0)],
            anchor: Point::new(0.0, 0.0),
            graphics: vec![Shape::Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, 1.0),
            }],
            ..Default::default()
        };
        let with_last = |number: &str| {
            let mut project = Project::new("x");
            project.pages.push(Page::new("p0001", number, "Old"));
            project
        };
        let mut fits = with_last("1");
        generate(&mut fits, std::slice::from_ref(&m), symbol, PageSize::A3, "New")?;
        let mut too_wide = with_last("PAGE-1");
        let err = err_of(generate(
            &mut too_wide,
            std::slice::from_ref(&m),
            symbol,
            PageSize::A3,
            "New",
        ));
        assert!(err.contains("does not fit"), "{err}");
        Ok(())
    }

    #[test]
    fn copies_that_stick_out_on_different_sides_get_a_page_each() -> Result<()> {
        let m = starter()?;
        // A long text left of the coil on one copy and right of it on the other: each copy fits
        // an A4 page, the box round both does not.
        let words = "Main extract fan for the north wing, second floor, behind the stairs";
        let width = crate::font::text_width_mm(words, 5.0);
        let labelled = |align: Align| -> Result<Macro> {
            let mut c = m.apply(Some("small"), &BTreeMap::new())?;
            c.graphics.push(Shape::Text {
                at: Point::new(20.0, 40.0),
                text: words.into(),
                height: 5.0,
                align,
                angle: 0.0,
            });
            Ok(c)
        };
        let (left, right) = (labelled(Align::Right)?, labelled(Align::Left)?);
        let (w, h) = PageSize::A4.mm();
        let mut project = Project::new("x");
        let band = project.meta.template.band_height();
        let area = w - 2.0 * (FRAME_MARGIN + INSET);
        assert!(width < area && 2.0 * width > area, "{width} {area}");
        let copies = [left, right];
        let done = generate(&mut project, &copies, |_| None, PageSize::A4, "Fans")?;
        assert_eq!((done.copies, done.pages.len()), (2, 2));
        // Every text stays inside the frame and above the title block.
        for page in &project.pages {
            assert_eq!(page.symbols.len(), 1, "one copy per page");
            for g in &page.graphics {
                let mut pts = Vec::new();
                drawn_points(g, &mut pts);
                assert!(
                    pts.iter().all(|p| p.x >= FRAME_MARGIN
                        && p.x <= w - FRAME_MARGIN
                        && p.y >= FRAME_MARGIN
                        && p.y <= h - FRAME_MARGIN - band),
                    "{g:?}"
                );
            }
        }
        // Copies that share a page when the box round them fits still do.
        let mut project = Project::new("x");
        let done = generate(
            &mut project,
            &[copies[1].clone(), copies[1].clone()],
            |_| None,
            PageSize::A3,
            "Fans",
        )?;
        assert_eq!((done.copies, done.pages.len()), (2, 1));
        Ok(())
    }
}
