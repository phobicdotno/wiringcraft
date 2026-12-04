//! The Library manager (#2035): one window with a tab per kind of library item, over the
//! project's library sources and its own copies. This first part has two tabs:
//!
//! - **Library sources**: the project's `[[library]]` sources in order, to add (as
//!   `wiringcraft-cli lib add` does, through [`wc_library::add_source`]), remove, move up and
//!   down (the first source that has an item wins) and sync (git sources). The syncs run are
//!   kept by the app ([`Syncs`]), so closing the window neither forgets nor silences one.
//! - **Symbols**: every symbol of every source and the project's own copies, grouped by
//!   category and searchable; a project copy can be renamed, moved to another category or
//!   deleted (when no page uses it), and any symbol opened in the symbol editor.
//! - **Manufacturer parts**: every part of every source and the project's own copies, grouped
//!   by maker or by category and searchable; a part can be made in the project, a project copy
//!   edited or deleted (when no device uses it), and a footprint drawing or 3D model attached
//!   as the panel layout attaches them.
//! - **Cable types**: the parts whose `Kind` is `Cable` ([`wc_core::cable_type`]), with a form
//!   for their cores, core cross-section and outer diameter.
//! - **Classification**: the project's category tree (`classification` in `project.toml`) with
//!   the categories its symbols and parts use; add, rename (moving the categories below it and
//!   the project's own copies filed there) and remove.
//!
//! Every change is one undo step of the project and is saved with it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, RichText};
use wc_core::Symbol;
use wc_core::lock::ItemKind;
use wc_core::project::LibrarySource;

use crate::state::{MacroEntry, Open};
use crate::theme::Theme;

/// The window's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Sources,
    Symbols,
    Parts,
    Macros,
    Terminations,
    Cables,
    TerminalTypes,
    Classification,
    TitleBlocks,
}

/// What the order of the sources means, shown on the sources tab.
pub const ORDER_NOTE: &str = "Sources higher in the list win: when two sources hold a symbol or part with the same id, the project takes it from the one listed first. The project's own copies (vendor/) are used before any source.";

/// Why a library source's symbol cannot be changed here, shown on the symbols tab.
pub const READ_ONLY_NOTE: &str = "Rename, Category and Delete change the project's own copies only. A library source's files are not written from here: open the symbol in the symbol editor to change it in its library.";

/// Why the window changes nothing in a shared session: the session's Undo goes through its own
/// history, which does not put back the symbol files a rename or delete removes.
pub const SHARED_NOTE: &str =
    "Not done: the Library manager changes nothing in a shared session. Stop sharing (or leave) first.";

/// The name shown for symbols without a category.
pub const NO_CATEGORY: &str = "(no category)";

/// Where a listed symbol comes from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// The project's own copy (`vendor/symbols`), pinned in its lock.
    Project,
    /// A library source, by name.
    Source(String),
}

impl Origin {
    /// As the list shows it.
    pub fn label(&self) -> String {
        match self {
            Origin::Project => "project copy".to_owned(),
            Origin::Source(s) => format!("library {s}"),
        }
    }
}

/// One symbol in the symbols tab.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolRow {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub origin: Origin,
    /// The earlier source (or the project's copy) that wins for this id, when it is not this.
    pub hidden_by: Option<String>,
}

impl SymbolRow {
    fn of(s: &Symbol, id: &str, origin: Origin) -> Self {
        SymbolRow {
            id: id.to_owned(),
            name: s.name.clone(),
            category: s.category.trim().to_owned(),
            description: s.description.clone(),
            origin,
            hidden_by: None,
        }
    }

    /// Whether every word of `query` is in the id, name, category or description (ignoring
    /// case); an empty query matches everything.
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {} {}", self.id, self.name, self.category, self.description).to_lowercase();
        query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

/// The symbols of the project's own copies, then of each library source in order. An id an
/// earlier entry also has is marked as hidden by it.
pub fn symbol_rows(open: &Open) -> (Vec<SymbolRow>, Option<String>) {
    let mut rows = Vec::new();
    for id in open.project.lock.symbols.keys() {
        let copy = match open.symbols.get(id) {
            Some(s) => Some(s.clone()),
            None => wc_core::store::read_vendored_symbol(&open.dir, id).ok(),
        };
        if let Some(s) = copy {
            rows.push(SymbolRow::of(&s, id, Origin::Project));
        }
    }
    let mut problem = None;
    match wc_library::Library::open(&open.dir, &open.project) {
        Ok(lib) => {
            for source in &lib.sources {
                for id in source.list(ItemKind::Symbol) {
                    if let Ok(s) = lib.symbol_in(&source.name, &id) {
                        rows.push(SymbolRow::of(&s, &id, Origin::Source(source.name.clone())));
                    }
                }
            }
        }
        Err(e) => problem = Some(format!("The library sources could not be read: {e}")),
    }
    let mut first: BTreeMap<String, String> = BTreeMap::new();
    for row in &mut rows {
        let winner = match &row.origin {
            Origin::Project => "the project's copy".to_owned(),
            Origin::Source(s) => format!("library {s}"),
        };
        match first.get(&row.id) {
            Some(w) => row.hidden_by = Some(w.clone()),
            None => {
                first.insert(row.id.clone(), winner);
            }
        }
    }
    (rows, problem)
}

/// The rows matching `query`, by category (sorted, ignoring case), each in id order.
pub fn grouped<'a>(rows: &'a [SymbolRow], query: &str) -> Vec<(String, Vec<&'a SymbolRow>)> {
    let mut groups: BTreeMap<(String, String), Vec<&SymbolRow>> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.matches(query)) {
        let name = if row.category.is_empty() {
            NO_CATEGORY.to_owned()
        } else {
            row.category.clone()
        };
        groups.entry((name.to_lowercase(), name)).or_default().push(row);
    }
    groups
        .into_iter()
        .map(|((_, name), mut list)| {
            list.sort_by(|a, b| (&a.id, &a.origin).cmp(&(&b.id, &b.origin)));
            (name, list)
        })
        .collect()
}

/// Why a library source's part cannot be edited here, shown on the parts tab.
pub const PARTS_READ_ONLY_NOTE: &str = "Save changes and Delete change the project's own copies only; New part makes one. A library source's part files are not written from here, except by Attach footprint drawing and Attach 3D model, which store the file with the part in its library as the panel layout does.";

/// How the parts tab groups its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PartGroup {
    #[default]
    Maker,
    Category,
}

/// The name shown for parts without a maker.
pub const NO_MAKER: &str = "(no maker)";

/// One part in the parts tab.
#[derive(Debug, Clone, PartialEq)]
pub struct PartRow {
    pub part: wc_core::Part,
    /// Its `Category` property, else the category of the symbol it is drawn with.
    pub category: String,
    pub origin: Origin,
    /// The earlier source (or the project's copy) that wins for this id, when it is not this.
    pub hidden_by: Option<String>,
}

impl PartRow {
    /// Whether every word of `query` is in the id, maker, order number, description or a
    /// property's name or value (ignoring case); an empty query matches everything.
    pub fn matches(&self, query: &str) -> bool {
        let p = &self.part;
        let mut hay = format!("{} {} {} {}", p.id, p.manufacturer, p.order_number, p.description);
        for (k, v) in &p.properties {
            hay.push_str(&format!(" {k} {v}"));
        }
        let hay = hay.to_lowercase();
        query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

/// The category a part is listed under: its `Category` property (in any letter case), else
/// the category of its symbol in `symbol_categories`.
fn part_category(p: &wc_core::Part, symbol_categories: &BTreeMap<String, String>) -> String {
    p.properties
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("category"))
        .map(|(_, v)| v.trim().to_owned())
        .or_else(|| p.symbol.as_ref().and_then(|s| symbol_categories.get(s).cloned()))
        .unwrap_or_default()
}

/// The parts of the project's own copies, then of each library source in order. An id an
/// earlier entry also has is marked as hidden by it. `symbols` gives the parts' categories.
pub fn part_rows(open: &Open, symbols: &[SymbolRow]) -> (Vec<PartRow>, Option<String>) {
    let mut cats: BTreeMap<String, String> = BTreeMap::new();
    for s in symbols.iter().filter(|s| s.hidden_by.is_none()) {
        cats.insert(s.id.clone(), s.category.clone());
    }
    let row = |p: wc_core::Part, origin: Origin| PartRow {
        category: part_category(&p, &cats),
        part: p,
        origin,
        hidden_by: None,
    };
    let mut rows = Vec::new();
    for id in open.project.lock.parts.keys() {
        let copy = match open.parts.get(id) {
            Some(p) => Some(p.clone()),
            None => open.vendored_part(id).ok(),
        };
        if let Some(p) = copy {
            rows.push(row(p, Origin::Project));
        }
    }
    let mut problem = None;
    match wc_library::Library::open(&open.dir, &open.project) {
        Ok(lib) => {
            for source in &lib.sources {
                for id in source.list(ItemKind::Part) {
                    if let Ok(p) = lib.part_in(&source.name, &id) {
                        rows.push(row(p, Origin::Source(source.name.clone())));
                    }
                }
            }
        }
        Err(e) => problem = Some(format!("The library sources could not be read: {e}")),
    }
    let mut first: BTreeMap<String, String> = BTreeMap::new();
    for r in &mut rows {
        let winner = match &r.origin {
            Origin::Project => "the project's copy".to_owned(),
            Origin::Source(s) => format!("library {s}"),
        };
        match first.get(&r.part.id) {
            Some(w) => r.hidden_by = Some(w.clone()),
            None => {
                first.insert(r.part.id.clone(), winner);
            }
        }
    }
    (rows, problem)
}

/// The part rows matching `query`, by maker or by category (sorted, ignoring case), each in
/// order number order.
pub fn grouped_parts<'a>(rows: &'a [PartRow], query: &str, by: PartGroup) -> Vec<(String, Vec<&'a PartRow>)> {
    let mut groups: BTreeMap<(String, String), Vec<&PartRow>> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.matches(query)) {
        let (name, none) = match by {
            PartGroup::Maker => (row.part.manufacturer.trim(), NO_MAKER),
            PartGroup::Category => (row.category.as_str(), NO_CATEGORY),
        };
        let name = if name.is_empty() {
            none.to_owned()
        } else {
            name.to_owned()
        };
        groups.entry((name.to_lowercase(), name)).or_default().push(row);
    }
    groups
        .into_iter()
        .map(|((_, name), mut list)| {
            list.sort_by(|a, b| {
                (&a.part.order_number, &a.part.id, &a.origin).cmp(&(&b.part.order_number, &b.part.id, &b.origin))
            });
            (name, list)
        })
        .collect()
}

/// Whether a part has a footprint drawing and a 3D model, as the parts tab shows it, so
/// Attach is known to add or to replace.
pub fn drawings_line(p: &wc_core::Part) -> String {
    let len = wc_core::geom::format_length;
    let footprint = match &p.footprint {
        Some(f) => format!("{} x {} mm", len(f.width), len(f.height)),
        None => "none".to_owned(),
    };
    let model = match &p.model {
        Some(m) => format!("{} x {} x {} mm", len(m.width), len(m.height), len(m.depth)),
        None => "none".to_owned(),
    };
    format!("Footprint drawing: {footprint}. 3D model: {model}.")
}

/// A part's properties as the form shows them: one `Name = value` a line.
pub fn properties_text(p: &BTreeMap<String, String>) -> String {
    p.iter().map(|(k, v)| format!("{k} = {v}\n")).collect()
}

/// The properties typed in the form, one `Name = value` a line (empty lines are skipped).
pub fn parse_properties(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match line.split_once('=') {
            Some((k, v)) if !k.trim().is_empty() => {
                out.insert(k.trim().to_owned(), v.trim().to_owned());
            }
            _ => {
                return Err(format!(
                    "Property line {} is not \"Name = value\": {}",
                    n + 1,
                    line.trim()
                ));
            }
        }
    }
    Ok(out)
}

/// The fields of the parts tab's form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PartForm {
    pub manufacturer: String,
    pub order_number: String,
    pub description: String,
    pub symbol: String,
    /// One `Name = value` a line.
    pub properties: String,
}

/// Properties text with its `Category` line moved to the renamed category. Line by line, so a
/// draft that does not parse yet (a line still being typed) keeps every other line as typed
/// and still gets the new category.
fn category_renamed(properties: &str, old: &str, new: &str) -> String {
    use wc_core::classification::renamed;
    let mut text = String::new();
    for line in properties.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let end = line.get(body.len()..).unwrap_or_default();
        match body.split_once('=') {
            Some((k, v)) if k.trim().eq_ignore_ascii_case("category") => match renamed(v, old, new) {
                Some(c) => text.push_str(&format!("{} = {c}{end}", k.trim_end())),
                None => text.push_str(line),
            },
            _ => text.push_str(line),
        }
    }
    text
}

/// One field of a form saved over the copy as it is now: a field left as it was filled
/// (`loaded`) takes `now`'s value, and one changed here is kept. False when it was changed
/// both here and elsewhere to different values. Values are compared trimmed, as saved.
fn merge_field(mine: &mut String, loaded: &str, now: &str) -> bool {
    let (m, l, n) = (mine.trim(), loaded.trim(), now.trim());
    if m == l {
        now.clone_into(mine);
        true
    } else {
        n == l || m == n
    }
}

impl PartForm {
    /// The form filled from `p`.
    pub fn of(p: &wc_core::Part) -> Self {
        PartForm {
            manufacturer: p.manufacturer.clone(),
            order_number: p.order_number.clone(),
            description: p.description.clone(),
            symbol: p.symbol.clone().unwrap_or_default(),
            properties: properties_text(&p.properties),
        }
    }

    /// The part the form describes (its id is left empty).
    pub fn part(&self) -> Result<wc_core::Part, String> {
        let symbol = self.symbol.trim();
        Ok(wc_core::Part {
            manufacturer: self.manufacturer.trim().to_owned(),
            order_number: self.order_number.trim().to_owned(),
            description: self.description.trim().to_owned(),
            symbol: (!symbol.is_empty()).then(|| symbol.to_owned()),
            properties: parse_properties(&self.properties)?,
            ..wc_core::Part::default()
        })
    }
}

/// What the cable types tab is for, shown on it.
pub const CABLES_NOTE: &str = "Cable types are parts whose Kind is Cable: the cable's cores (one a line, the name and then its colour), core cross-section and outer diameter are kept as its properties (the outer diameter counts in a duct's fill). Save changes and Delete change the project's own copies only; New cable type makes one. A library source's cable types are changed in their library.";

/// The cable types among the part rows: those [`wc_core::cable_type::is_cable`] takes.
pub fn cable_rows(rows: &[PartRow]) -> Vec<&PartRow> {
    rows.iter().filter(|r| wc_core::cable_type::is_cable(&r.part)).collect()
}

/// The fields of the cable types tab's form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CableForm {
    pub manufacturer: String,
    pub order_number: String,
    pub description: String,
    /// One core a line: its name, then optionally a space and its colour.
    pub cores: String,
    pub section: String,
    pub diameter: String,
}

impl CableForm {
    /// The form filled from cable type `p`.
    pub fn of(p: &wc_core::Part) -> Self {
        let c = wc_core::cable_type::CableType::of(p);
        CableForm {
            manufacturer: p.manufacturer.clone(),
            order_number: p.order_number.clone(),
            description: p.description.clone(),
            cores: c.cores_text(),
            section: c.section,
            diameter: c.diameter,
        }
    }

    /// The part the form describes (its id is left empty), keeping the symbol and every other
    /// property of `base` (the cable type it edits, if any).
    pub fn part(&self, base: Option<&wc_core::Part>) -> Result<wc_core::Part, String> {
        let cores = wc_core::cable_type::CableType::parse_cores(&self.cores);
        if cores.is_empty()
            && let Some(stored) = base.and_then(wc_core::cable_type::CableType::unreadable_cores)
        {
            return Err(format!(
                "Its stored core count {stored:?} cannot be read as cores (a count up to {}): type its cores, one a line, first.",
                wc_core::cable_type::MAX_CORES
            ));
        }
        let c = wc_core::cable_type::CableType {
            cores,
            section: self.section.trim().to_owned(),
            diameter: self.diameter.trim().to_owned(),
        };
        let empty = BTreeMap::new();
        let properties = c.write(base.map_or(&empty, |b| &b.properties))?;
        Ok(wc_core::Part {
            manufacturer: self.manufacturer.trim().to_owned(),
            order_number: self.order_number.trim().to_owned(),
            description: self.description.trim().to_owned(),
            symbol: base.and_then(|b| b.symbol.clone()),
            properties,
            ..wc_core::Part::default()
        })
    }
}

/// Add a library source after the others, as one undo step: checked as `lib add` checks it,
/// and the form's location must not be empty.
pub fn add_source(open: &mut Open, source: LibrarySource) -> Result<(), String> {
    if source.location.trim().is_empty() {
        return Err(format!(
            "source {:?} has no location: give a folder or a git URL",
            source.name
        ));
    }
    let mut sources = open.project.meta.libraries.clone();
    wc_library::add_source(&mut sources, source)?;
    set_sources(open, sources);
    Ok(())
}

/// Remove source `k`, as one undo step. The project keeps its copies of the source's items.
pub fn remove_source(open: &mut Open, k: usize) {
    let mut sources = open.project.meta.libraries.clone();
    if k < sources.len() {
        sources.remove(k);
        set_sources(open, sources);
    }
}

/// Move source `k` one place up (earlier, so it wins over the one above) or down, as one undo
/// step; a move past either end does nothing.
pub fn move_source(open: &mut Open, k: usize, up: bool) {
    let mut sources = open.project.meta.libraries.clone();
    let other = if up { k.checked_sub(1) } else { Some(k + 1) };
    if let Some(other) = other.filter(|o| *o < sources.len() && k < sources.len()) {
        sources.swap(k, other);
        set_sources(open, sources);
    }
}

fn set_sources(open: &mut Open, sources: Vec<LibrarySource>) {
    open.checkpoint();
    open.project.meta.libraries = sources;
    // The place list, the part picker and the library's check rules follow the new order.
    open.refresh_library();
}

/// What the window asks of the app after a frame.
#[derive(Debug, Default)]
pub enum Outcome {
    #[default]
    None,
    /// Open this symbol in the symbol editor: its id, the version shown and its library
    /// source (for a project copy, the source it was taken from).
    Edit {
        id: String,
        symbol: Box<Symbol>,
        source: String,
    },
    /// Attach a footprint drawing or 3D model to this part, as the panel layout does: the app
    /// asks for the file.
    Attach(crate::panels::Attach, String),
}

/// A finished sync: the project folder it was started for, and what it did (or why not).
#[derive(Debug, Clone, PartialEq)]
pub struct SyncDone {
    pub dir: PathBuf,
    pub message: String,
    /// The sync went through, so the project's library is read again.
    pub ok: bool,
}

/// The git syncs running off the window thread. Kept by the app, not the window, so closing
/// and opening the Library manager again neither forgets one (its Sync button stays off) nor
/// drops its outcome. Keyed by source name, ignoring ASCII case, as the cache folder is.
#[derive(Default)]
pub struct Syncs {
    running: Vec<RunningSync>,
}

type SyncResult = Result<String, String>;

struct RunningSync {
    name: String,
    dir: PathBuf,
    done: mpsc::Receiver<SyncResult>,
}

impl Syncs {
    /// Whether a sync of the source named `name` runs.
    pub fn running(&self, name: &str) -> bool {
        self.running.iter().any(|r| r.name.eq_ignore_ascii_case(name))
    }

    pub fn any(&self) -> bool {
        !self.running.is_empty()
    }

    /// Start syncing `source` of the project in `dir` (a git clone or fetch) off the window
    /// thread. Refused while a sync of a source with that name runs.
    pub fn start(&mut self, dir: &Path, source: &LibrarySource) -> Result<(), String> {
        let (dir, s) = (dir.to_path_buf(), source.clone());
        self.start_with(&source.name, dir.clone(), move || {
            wc_library::sync_source(&dir, &s).map_err(|e| e.to_string())
        })
    }

    /// [`Syncs::start`] with the work given, for tests.
    pub fn start_with(
        &mut self,
        name: &str,
        dir: PathBuf,
        job: impl FnOnce() -> SyncResult + Send + 'static,
    ) -> Result<(), String> {
        if self.running(name) {
            return Err(format!(
                "{name} is syncing already; it can be synced again once that is done."
            ));
        }
        let (tx, done) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.running.push(RunningSync {
            name: name.to_owned(),
            dir,
            done,
        });
        Ok(())
    }

    /// The syncs that finished since the last call, in the order they were started.
    pub fn poll(&mut self) -> Vec<SyncDone> {
        let mut finished = Vec::new();
        self.running.retain(|r| {
            let (message, ok) = match r.done.try_recv() {
                Ok(Ok(line)) => (format!("Synced: {line}"), true),
                Ok(Err(e)) => (format!("{} was not synced: {e}", r.name), false),
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    (format!("{} was not synced: the sync stopped.", r.name), false)
                }
            };
            finished.push(SyncDone {
                dir: r.dir.clone(),
                message,
                ok,
            });
            false
        });
        finished
    }
}

/// What the wire terminations tab is for, shown on it.
pub const TERMINATIONS_NOTE: &str = "The project's wire termination types: the end treatments a wire end's From end and To end fields offer to pick from. A wire end keeps its treatment as text, so one the list does not have still works; it shows here as not listed. Rename changes it on every wire end and in the wire values by potential too.";

/// Run `edit` on a copy of the project and, when it succeeds and changed anything, make the copy
/// the project as one undo step. An error or a change of nothing leaves the project and its undo
/// history as they were. A terminal move since the last change is settled first, so the copy
/// has the jumpers that followed it (#2159 review).
fn edit_project<R>(
    open: &mut Open,
    edit: impl FnOnce(&mut wc_core::Project) -> Result<R, String>,
) -> Result<R, String> {
    open.follow_terminals();
    let mut p = open.project.clone();
    let r = edit(&mut p)?;
    if p != open.project {
        open.checkpoint();
        open.project = p;
    }
    Ok(r)
}

/// Add termination type `name` to the project's list, as one undo step.
pub fn add_termination(open: &mut Open, name: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::termination::add(p, name))
}

/// Take termination type `name` off the project's list, as one undo step; its wire ends keep
/// it. Returns whether it was listed.
pub fn remove_termination(open: &mut Open, name: &str) -> bool {
    edit_project(open, |p| Ok(wc_core::termination::remove(p, name))).unwrap_or(false)
}

/// Rename termination type `old` to `new` in the list, on every wire end and in the wire values
/// by potential, as one undo step. Returns how many wire ends changed.
pub fn rename_termination(open: &mut Open, old: &str, new: &str) -> Result<usize, String> {
    edit_project(open, |p| wc_core::termination::rename(p, old, new))
}

/// What the terminal types tab is for, shown on it.
pub const TERMINAL_TYPES_NOTE: &str = "The project's terminal types: the kinds of terminal block a terminal's Terminal type field in the Properties panel offers to pick from. A terminal keeps its type as text (its device's Terminal type property), so one the list does not have still works; it shows here as not listed. Rename changes it on every terminal too.";

/// Add terminal type `name` to the project's list, as one undo step.
pub fn add_terminal_type(open: &mut Open, name: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::terminal_type::add(p, name))
}

/// Take terminal type `name` off the project's list, as one undo step; its terminals keep it.
/// Returns whether it was listed.
pub fn remove_terminal_type(open: &mut Open, name: &str) -> bool {
    edit_project(open, |p| Ok(wc_core::terminal_type::remove(p, name))).unwrap_or(false)
}

/// Rename terminal type `old` to `new` in the list and on every terminal that has it, as one
/// undo step. Returns how many terminals changed.
pub fn rename_terminal_type(open: &mut Open, old: &str, new: &str) -> Result<usize, String> {
    edit_project(open, |p| wc_core::terminal_type::rename(p, old, new))
}

/// What the classification tab is for, shown on it.
/// The categories the project lists, as full paths in tree order, for a category field's ▾.
pub fn listed_categories(rows: &[wc_core::classification::Row]) -> Vec<String> {
    rows.iter().filter(|r| r.listed).map(|r| r.path.clone()).collect()
}

pub const CLASSIFICATION_NOTE: &str = "The project's category tree, to file symbols and parts under. A / goes one level down (Motors/AC motors). Symbols and parts keep their category as text, so one the list does not have still works; it shows here as not listed. Rename also moves the categories below it and the project's own symbol and part copies filed there; a library source's items keep theirs.";

/// Add category `path` to the project's classification, as one undo step.
pub fn add_category(open: &mut Open, path: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::classification::add(p, path))
}

/// Take category `path` off the project's classification, as one undo step; what is filed
/// under it keeps it. Returns whether it was listed.
pub fn remove_category(open: &mut Open, path: &str) -> bool {
    edit_project(open, |p| Ok(wc_core::classification::remove(p, path))).unwrap_or(false)
}

/// What the title blocks tab is for, shown on it.
pub const TITLE_BLOCKS_NOTE: &str = "The project's saved title blocks: page templates (the frame's columns and the title block's boxes) kept under a name. Every page is drawn with the one in use; Use for project makes the picked one that, and Save current as or Update from current keeps the one in use (Project > Page template edits it). A page can be drawn with one of its own in Page properties.";

/// Save the project's page template in use as title block `name`, as one undo step.
pub fn save_title_block(open: &mut Open, name: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::title_blocks::save_current(p, name))
}

/// Replace saved title block `name` with the page template in use, as one undo step. Returns
/// whether it was saved (an unchanged one is no step).
pub fn update_title_block(open: &mut Open, name: &str) -> bool {
    edit_project(open, |p| Ok(wc_core::title_blocks::update(p, name))).unwrap_or(false)
}

/// Draw every page with saved title block `name`, as one undo step.
pub fn use_title_block(open: &mut Open, name: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::title_blocks::apply(p, name))
}

/// Give saved title block `old` the name `new`, as one undo step.
pub fn rename_title_block(open: &mut Open, old: &str, new: &str) -> Result<(), String> {
    edit_project(open, |p| wc_core::title_blocks::rename(p, old, new))
}

/// Delete saved title block `name`, as one undo step; the template in use stays. Returns
/// whether it was saved.
pub fn remove_title_block(open: &mut Open, name: &str) -> bool {
    edit_project(open, |p| Ok(wc_core::title_blocks::remove(p, name))).unwrap_or(false)
}

/// How many pages a saved title block is drawn on as their own (`3 pages`), or `None` for none.
fn pages_count(pages: &[String]) -> Option<String> {
    match pages.len() {
        0 => None,
        1 => Some("1 page".into()),
        n => Some(format!("{n} pages")),
    }
}

/// Page numbers as a list for a message or tooltip (`1, 3, 4`).
fn page_numbers(pages: &[String]) -> String {
    pages.join(", ")
}

/// What the macros tab changes, shown on it.
pub const MACROS_NOTE: &str = "Rename, Delete and Move to library change the project's own macros (its macros folder), each one undo step; Copy to project takes a library source's macro into the project. A library's macro files are not changed here.";

/// The macros listed for `query`, grouped by where they are (the project first, then each
/// library source in its order), each group in name order. Every word of the query is looked
/// for in the macro's name, file id and description, in any letter case.
pub fn grouped_macros<'a>(rows: &'a [MacroEntry], query: &str) -> Vec<(String, Vec<&'a MacroEntry>)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut groups: Vec<(String, Vec<&MacroEntry>)> = Vec::new();
    for m in rows {
        let id = m.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let hay = format!("{} {id} {}", m.name, m.description).to_lowercase();
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        match groups.iter_mut().find(|(g, _)| *g == m.source) {
            Some((_, list)) => list.push(m),
            None => groups.push((m.source.clone(), vec![m])),
        }
    }
    for (_, list) in &mut groups {
        list.sort_by_key(|m| m.name.to_lowercase());
    }
    groups
}

/// A change made on the macros tab to the picked macro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroChange {
    /// Give the project's macro the typed name.
    Rename,
    Delete,
    /// Copy a library source's macro into the project.
    CopyToProject,
    /// Move the project's macro into this library source.
    MoveTo(String),
}

/// The window's state.
#[derive(Default)]
pub struct LibraryManager {
    /// The project folder the window was opened for: another project opened since closes it.
    pub owner: Option<PathBuf>,
    /// A shared session is running (set by the app each frame): changes are refused.
    pub shared: bool,
    pub tab: Tab,
    /// The Add source form.
    pub new_name: String,
    pub new_kind: String,
    pub new_location: String,
    pub new_reference: String,
    /// What the last change did, or why it was refused.
    pub message: String,
    /// The symbols tab's search text.
    pub query: String,
    /// The symbols listed, and the project and library versions they were read for.
    rows: Vec<SymbolRow>,
    rows_problem: Option<String>,
    rows_for: Option<(u64, u64)>,
    /// The symbol picked in the list.
    pub picked: Option<(Origin, String)>,
    /// The id and category typed for the picked project copy.
    pub rename: String,
    pub category: String,
    /// The parts tab's search text and grouping.
    pub part_query: String,
    pub part_group: PartGroup,
    /// The parts listed, and the project and library versions they were read for.
    part_rows: Vec<PartRow>,
    part_rows_problem: Option<String>,
    part_rows_for: Option<(u64, u64)>,
    /// The part picked in the list, or `None` with [`LibraryManager::new_part`] for a new one.
    pub picked_part: Option<(Origin, String)>,
    /// The form describes a new part, not the picked one.
    pub new_part: bool,
    pub part_form: PartForm,
    /// The values the parts form was filled with from the picked part: Save changes takes
    /// every field left as it was from the copy as it is then ([`Self::part_form_over`]).
    part_loaded: PartForm,
    /// The macros tab's search text.
    pub macro_query: String,
    /// The macros listed, and the project and library versions they were read for (a change
    /// made here reads them again).
    macro_rows: Vec<MacroEntry>,
    macro_rows_for: Option<(u64, u64, u64)>,
    /// The macro picked in the list, by its file, and the name typed for it.
    pub picked_macro: Option<PathBuf>,
    pub macro_name: String,
    /// The termination type picked in the list, and the name typed for a new or renamed one.
    pub picked_termination: Option<String>,
    pub termination_name: String,
    /// The termination types listed, and the project version they were read for.
    termination_rows: Vec<wc_core::termination::Row>,
    termination_rows_for: Option<u64>,
    /// The cable types tab's search text.
    pub cable_query: String,
    /// The cable type picked in the list, or `None` with [`LibraryManager::new_cable`] for a
    /// new one.
    pub picked_cable: Option<(Origin, String)>,
    /// The form describes a new cable type, not the picked one.
    pub new_cable: bool,
    pub cable_form: CableForm,
    /// The values the form was filled with from the picked cable type: Save changes takes
    /// the fields left as they were from the cable type as it is now, so a change made
    /// meanwhile (on the Manufacturer parts tab, or by Undo) is not written back over.
    cable_loaded: CableForm,
    /// The terminal type picked in the list, and the name typed for a new or renamed one.
    pub picked_terminal_type: Option<String>,
    pub terminal_type_name: String,
    /// The terminal types listed, and the project version they were read for.
    terminal_type_rows: Vec<wc_core::terminal_type::Row>,
    terminal_type_rows_for: Option<u64>,
    /// The category picked in the Classification tab, and the path typed for a new or renamed
    /// one.
    pub picked_category: Option<String>,
    pub category_path: String,
    /// The category tree listed, and the project and library versions it was read for.
    category_rows: Vec<wc_core::classification::Row>,
    category_rows_for: Option<(u64, u64)>,
    /// The saved title block picked in the list, and the name typed for a new or renamed one.
    pub picked_title_block: Option<String>,
    pub title_block_name: String,
}

impl LibraryManager {
    /// A window for the project open in `open`.
    pub fn for_project(open: &Open) -> Self {
        Self {
            owner: Some(open.dir.clone()),
            new_kind: "folder".into(),
            ..Self::default()
        }
    }

    /// The symbols listed, read again when the project or its library changed.
    pub fn rows(&mut self, open: &Open) -> &[SymbolRow] {
        let now = (open.revision(), open.library_load());
        if self.rows_for != Some(now) {
            (self.rows, self.rows_problem) = symbol_rows(open);
            self.rows_for = Some(now);
        }
        &self.rows
    }

    /// The parts listed, read again when the project or its library changed.
    pub fn part_rows(&mut self, open: &Open) -> &[PartRow] {
        let now = (open.revision(), open.library_load());
        if self.part_rows_for != Some(now) {
            self.rows(open);
            (self.part_rows, self.part_rows_problem) = part_rows(open, &self.rows);
            self.part_rows_for = Some(now);
        }
        &self.part_rows
    }

    /// The termination types listed, read again when the project changed.
    pub fn termination_rows(&mut self, open: &Open) -> &[wc_core::termination::Row] {
        let now = open.revision();
        if self.termination_rows_for != Some(now) {
            self.termination_rows = wc_core::termination::rows(&open.project);
            self.termination_rows_for = Some(now);
        }
        &self.termination_rows
    }

    /// The terminal types listed, read again when the project changed.
    pub fn terminal_type_rows(&mut self, open: &Open) -> &[wc_core::terminal_type::Row] {
        let now = open.revision();
        if self.terminal_type_rows_for != Some(now) {
            self.terminal_type_rows = wc_core::terminal_type::rows(&open.project);
            self.terminal_type_rows_for = Some(now);
        }
        &self.terminal_type_rows
    }

    /// The category tree, read again when the project or its library changed: the project's
    /// listed categories and those its symbols and parts (the ones used, not hidden by an
    /// earlier source) are filed under.
    pub fn category_rows(&mut self, open: &Open) -> &[wc_core::classification::Row] {
        use wc_core::classification::Use;
        let now = (open.revision(), open.library_load());
        if self.category_rows_for != Some(now) {
            self.part_rows(open);
            let used = self
                .rows
                .iter()
                .filter(|r| r.hidden_by.is_none())
                .map(|r| (r.category.as_str(), Use::Symbol))
                .chain(
                    self.part_rows
                        .iter()
                        .filter(|r| r.hidden_by.is_none())
                        .map(|r| (r.category.as_str(), Use::Part)),
                );
            self.category_rows = wc_core::classification::rows(&open.project, used);
            self.category_rows_for = Some(now);
        }
        &self.category_rows
    }

    /// The macros listed, read again when the project or its library changed, or a macro was
    /// saved (Save as macro, Save page as macro, the assistant).
    pub fn macro_rows(&mut self, open: &Open) -> &[MacroEntry] {
        let now = (open.revision(), open.library_load(), open.macro_writes());
        if self.macro_rows_for != Some(now) {
            self.macro_rows = open.macros();
            self.macro_rows_for = Some(now);
        }
        &self.macro_rows
    }

    /// Show the window; returns false once it is closed, and what it asks of the app.
    /// `syncs` are the app's running syncs (see [`Syncs`]).
    pub fn show(&mut self, ctx: &egui::Context, open: &mut Open, syncs: &mut Syncs) -> (bool, Outcome) {
        let mut keep = true;
        let mut out = Outcome::None;
        egui::Window::new("Library manager")
            .open(&mut keep)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Sources, "Library sources");
                    ui.selectable_value(&mut self.tab, Tab::Symbols, "Symbols");
                    ui.selectable_value(&mut self.tab, Tab::Parts, "Manufacturer parts");
                    ui.selectable_value(&mut self.tab, Tab::Macros, "Macros");
                    ui.selectable_value(&mut self.tab, Tab::Terminations, "Wire terminations");
                    ui.selectable_value(&mut self.tab, Tab::Cables, "Cable types");
                    ui.selectable_value(&mut self.tab, Tab::TerminalTypes, "Terminal types");
                    ui.selectable_value(&mut self.tab, Tab::Classification, "Classification");
                    ui.selectable_value(&mut self.tab, Tab::TitleBlocks, "Title blocks");
                });
                ui.separator();
                match self.tab {
                    Tab::Sources => self.sources_tab(ui, open, syncs),
                    Tab::Symbols => out = self.symbols_tab(ui, open),
                    Tab::Parts => out = self.parts_tab(ui, open),
                    Tab::Macros => self.macros_tab(ui, open),
                    Tab::Terminations => self.terminations_tab(ui, open),
                    Tab::Cables => self.cables_tab(ui, open),
                    Tab::TerminalTypes => self.terminal_types_tab(ui, open),
                    Tab::Classification => self.classification_tab(ui, open),
                    Tab::TitleBlocks => self.title_blocks_tab(ui, open),
                }
                if !self.message.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(&self.message).small());
                }
            });
        (keep, out)
    }

    /// Start syncing source `k` (a git clone or fetch) off the window thread; the app reports
    /// its outcome, here or on the main window's message line once this window is closed.
    pub fn start_sync(&mut self, open: &Open, k: usize, syncs: &mut Syncs) {
        let Some(source) = open.project.meta.libraries.get(k) else {
            return;
        };
        self.message = match syncs.start(&open.dir, source) {
            Ok(()) => format!("Syncing {}…", source.name),
            Err(e) => e,
        };
    }

    /// The Add source form as a source.
    fn new_source(&self) -> LibrarySource {
        let reference = self.new_reference.trim();
        LibrarySource {
            name: self.new_name.trim().to_owned(),
            kind: self.new_kind.clone(),
            location: self.new_location.trim().to_owned(),
            reference: (self.new_kind == "git" && !reference.is_empty()).then(|| reference.to_owned()),
        }
    }

    /// Add the source the form describes; the form is emptied when it is added.
    pub fn add(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let source = self.new_source();
        let name = source.name.clone();
        match add_source(open, source) {
            Ok(()) => {
                self.message = if self.new_kind == "git" {
                    format!("Added {name}. Sync it to fetch its items.")
                } else {
                    format!("Added {name}.")
                };
                self.new_name.clear();
                self.new_location.clear();
                self.new_reference.clear();
            }
            Err(e) => self.message = format!("Not added: {e}"),
        }
    }

    fn sources_tab(&mut self, ui: &mut egui::Ui, open: &mut Open, syncs: &mut Syncs) {
        let faint = Theme::of(ui.ctx()).faint;
        ui.label(RichText::new(ORDER_NOTE).color(faint));
        ui.add_space(4.0);
        let sources = open.project.meta.libraries.clone();
        let last = sources.len().saturating_sub(1);
        let mut change: Option<(usize, &str)> = None;
        if sources.is_empty() {
            ui.label(RichText::new("The project has no library sources yet. Add one below.").color(faint));
        }
        egui::Grid::new("library sources")
            .num_columns(6)
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                if !sources.is_empty() {
                    for h in ["#", "Name", "Kind", "Location", "Reference", ""] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                }
                for (k, s) in sources.iter().enumerate() {
                    ui.label(format!("{}", k + 1));
                    ui.label(&s.name);
                    ui.label(&s.kind);
                    ui.label(wc_library::redact_location(&s.location));
                    ui.label(s.reference.as_deref().unwrap_or(""));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(k > 0, egui::Button::new("Up"))
                            .on_hover_text("Move up: this source wins over the one above")
                            .clicked()
                        {
                            change = Some((k, "up"));
                        }
                        if ui
                            .add_enabled(k < last, egui::Button::new("Down"))
                            .on_hover_text("Move down: the one below wins over this source")
                            .clicked()
                        {
                            change = Some((k, "down"));
                        }
                        if s.kind == "git"
                            && ui
                                .add_enabled(!syncs.running(&s.name), egui::Button::new("Sync"))
                                .on_hover_text("Clone or fetch this git source into the local cache")
                                .clicked()
                        {
                            change = Some((k, "sync"));
                        }
                        if ui
                            .button("Remove")
                            .on_hover_text(
                                "Take the source off the list; the project keeps its copies of the items it uses",
                            )
                            .clicked()
                        {
                            change = Some((k, "remove"));
                        }
                    });
                    ui.end_row();
                }
            });
        match change {
            Some((_, "up" | "down" | "remove")) if self.shared => self.message = SHARED_NOTE.into(),
            Some((k, "up")) => move_source(open, k, true),
            Some((k, "down")) => move_source(open, k, false),
            Some((k, "sync")) => self.start_sync(open, k, syncs),
            Some((k, "remove")) => {
                let name = sources.get(k).map(|s| s.name.clone()).unwrap_or_default();
                remove_source(open, k);
                self.message = format!("Removed {name}; Undo brings it back.");
            }
            _ => {}
        }
        ui.separator();
        ui.label(RichText::new("Add a source").strong());
        egui::Grid::new("add library source")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_name)
                        .hint_text("shop")
                        .desired_width(260.0),
                );
                ui.end_row();
                ui.label("Kind");
                egui::ComboBox::from_id_salt("library source kind")
                    .selected_text(self.new_kind.clone())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.new_kind, "folder".to_owned(), "folder");
                        ui.selectable_value(&mut self.new_kind, "git".to_owned(), "git");
                    });
                ui.end_row();
                ui.label("Location");
                let hint = if self.new_kind == "git" {
                    "https://example.com/library.git"
                } else {
                    "a folder, relative to the project or absolute"
                };
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_location)
                        .hint_text(hint)
                        .desired_width(260.0),
                );
                ui.end_row();
                if self.new_kind == "git" {
                    ui.label("Reference");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_reference)
                            .hint_text("branch, tag or commit (default branch when empty)")
                            .desired_width(260.0),
                    );
                    ui.end_row();
                }
            });
        if ui
            .button("Add")
            .on_hover_text("Add the source after the others, as `lib add` does")
            .clicked()
        {
            self.add(open);
        }
    }

    fn symbols_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) -> Outcome {
        let faint = Theme::of(ui.ctx()).faint;
        ui.label(RichText::new(READ_ONLY_NOTE).color(faint));
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("id, name, category or description")
                    .desired_width(300.0),
            );
        });
        self.rows(open);
        if let Some(p) = &self.rows_problem {
            ui.label(RichText::new(p).color(Theme::of(ui.ctx()).error));
        }
        let mut picked = None;
        let groups = grouped(&self.rows, &self.query);
        if groups.is_empty() {
            ui.label(RichText::new("No symbols match.").color(faint));
        }
        egui::ScrollArea::vertical()
            .id_salt("library manager symbols")
            .max_height(320.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let searching = !self.query.trim().is_empty();
                for (category, rows) in &groups {
                    egui::CollapsingHeader::new(format!("{category} ({})", rows.len()))
                        .id_salt(category)
                        .open(searching.then_some(true))
                        .show(ui, |ui| {
                            for row in rows {
                                let key = (row.origin.clone(), row.id.clone());
                                let mut text = format!("{}  {}  [{}]", row.id, row.name, row.origin.label());
                                if let Some(w) = &row.hidden_by {
                                    text.push_str(&format!("  (not used: {w} wins)"));
                                }
                                let on = self.picked.as_ref() == Some(&key);
                                let r = ui.selectable_label(on, text);
                                let r = if row.description.is_empty() {
                                    r
                                } else {
                                    r.on_hover_text(&row.description)
                                };
                                if r.clicked() {
                                    picked = Some(key);
                                }
                            }
                        });
                }
            });
        if let Some(p) = picked {
            self.pick(p);
        }
        ui.separator();
        self.picked_symbol(ui, open)
    }

    /// Pick a symbol in the list: its id and category fill the fields.
    pub fn pick(&mut self, key: (Origin, String)) {
        if let Some(row) = self.rows.iter().find(|r| (&r.origin, &r.id) == (&key.0, &key.1)) {
            self.rename = row.id.clone();
            self.category = row.category.clone();
        }
        self.picked = Some(key);
    }

    fn picked_symbol(&mut self, ui: &mut egui::Ui, open: &mut Open) -> Outcome {
        let Some((origin, id)) = self.picked.clone() else {
            ui.label(
                RichText::new("Pick a symbol to open, rename, recategorise or delete it.")
                    .color(Theme::of(ui.ctx()).faint),
            );
            return Outcome::None;
        };
        let mut out = Outcome::None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{id} ({})", origin.label())).strong());
            if ui
                .button("Open in symbol editor")
                .on_hover_text("Change the symbol's drawing and pins, and save it into a library folder")
                .clicked()
            {
                out = self.edit(open, &origin, &id);
            }
        });
        let own = origin == Origin::Project;
        let listed = listed_categories(self.category_rows(open));
        ui.add_enabled_ui(own, |ui| {
            egui::Grid::new("library manager symbol")
                .num_columns(3)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Id");
                    ui.add(egui::TextEdit::singleline(&mut self.rename).desired_width(220.0));
                    if ui
                        .button("Rename")
                        .on_hover_text("Give the project's copy this id; the placed symbols follow")
                        .clicked()
                    {
                        self.apply(open, &id, Change::Rename);
                    }
                    ui.end_row();
                    ui.label("Category");
                    ui.add(egui::TextEdit::singleline(&mut self.category).desired_width(220.0));
                    ui.horizontal(|ui| {
                        if !listed.is_empty() {
                            ui.menu_button("▾", |ui| {
                                for path in &listed {
                                    if ui.button(path).clicked() {
                                        self.category = path.clone();
                                        ui.close_menu();
                                    }
                                }
                            })
                            .response
                            .on_hover_text("Pick one of the project's categories (Classification tab)");
                        }
                        if ui.button("Set category").clicked() {
                            self.apply(open, &id, Change::Category);
                        }
                    });
                    ui.end_row();
                });
            if ui
                .button("Delete")
                .on_hover_text("Delete the project's copy; refused while a page uses it")
                .clicked()
            {
                self.apply(open, &id, Change::Delete);
            }
        });
        if !own {
            ui.label(
                RichText::new("This is a library source's symbol: it is changed in its library, not here.")
                    .color(Theme::of(ui.ctx()).faint),
            );
        }
        out
    }

    /// Ask the app to open a symbol in the symbol editor.
    pub fn edit(&mut self, open: &Open, origin: &Origin, id: &str) -> Outcome {
        let found = match origin {
            Origin::Project => open
                .project
                .lock
                .symbols
                .get(id)
                .map(|pin| pin.source.clone())
                .ok_or_else(|| format!("The project has no copy of {id}."))
                .and_then(|source| {
                    let s = match open.symbols.get(id) {
                        Some(s) => s.clone(),
                        None => wc_core::store::read_vendored_symbol(&open.dir, id).map_err(|e| e.to_string())?,
                    };
                    Ok((s, source))
                }),
            Origin::Source(source) => wc_library::Library::open(&open.dir, &open.project)
                .and_then(|lib| lib.symbol_in(source, id))
                .map(|s| (s, source.clone()))
                .map_err(|e| e.to_string()),
        };
        match found {
            Ok((symbol, source)) => Outcome::Edit {
                id: id.to_owned(),
                symbol: Box::new(symbol),
                source,
            },
            Err(e) => {
                self.message = format!("{id} could not be opened: {e}");
                Outcome::None
            }
        }
    }

    /// Change the picked project copy `id` as the fields say; the outcome shows as the message.
    pub fn apply(&mut self, open: &mut Open, id: &str, change: Change) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let result = match change {
            Change::Rename => open.rename_symbol_copy(id, &self.rename).map(|()| {
                let to = self.rename.trim().to_owned();
                self.picked = Some((Origin::Project, to.clone()));
                format!("Renamed {id} to {to}.")
            }),
            Change::Category => open
                .set_symbol_copy_category(id, &self.category)
                .map(|()| format!("{id} is in category {}.", self.category.trim())),
            Change::Delete => open.delete_symbol_copy(id).map(|()| {
                self.picked = None;
                format!("Deleted the project's copy of {id}; Undo brings it back.")
            }),
        };
        self.message = match result {
            Ok(m) => m,
            Err(e) => e,
        };
    }
}

/// A change to the picked project copy.
#[derive(Debug, Clone, Copy)]
pub enum Change {
    Rename,
    Category,
    Delete,
}

/// A change made on the parts tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartChange {
    /// Make the part the form describes in the project.
    Create,
    /// Give the picked project copy the form's fields.
    Save,
    /// Delete the picked project copy.
    Delete,
}

impl LibraryManager {
    fn parts_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) -> Outcome {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(PARTS_READ_ONLY_NOTE).color(theme.faint));
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.add(
                egui::TextEdit::singleline(&mut self.part_query)
                    .hint_text("maker, order number, description or property")
                    .desired_width(260.0),
            );
            ui.label("Group by");
            ui.selectable_value(&mut self.part_group, PartGroup::Maker, "Maker");
            ui.selectable_value(&mut self.part_group, PartGroup::Category, "Category");
            if ui
                .button("New part")
                .on_hover_text("Make a part of the project's own: fill in the form below, then Create")
                .clicked()
            {
                self.start_new_part();
            }
        });
        self.part_rows(open);
        if let Some(p) = &self.part_rows_problem {
            ui.label(RichText::new(p).color(theme.error));
        }
        let mut picked = None;
        let groups = grouped_parts(&self.part_rows, &self.part_query, self.part_group);
        if groups.is_empty() {
            ui.label(RichText::new("No parts match.").color(theme.faint));
        }
        egui::ScrollArea::vertical()
            .id_salt("library manager parts")
            .max_height(280.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let searching = !self.part_query.trim().is_empty();
                for (group, rows) in &groups {
                    egui::CollapsingHeader::new(format!("{group} ({})", rows.len()))
                        .id_salt(("parts", group))
                        .open(searching.then_some(true))
                        .show(ui, |ui| {
                            for row in rows {
                                let p = &row.part;
                                let key = (row.origin.clone(), p.id.clone());
                                let mut text =
                                    format!("{}  {}  [{}]", p.order_number, p.description, row.origin.label());
                                if let Some(w) = &row.hidden_by {
                                    text.push_str(&format!("  (not used: {w} wins)"));
                                }
                                let on = !self.new_part && self.picked_part.as_ref() == Some(&key);
                                if ui.selectable_label(on, text).on_hover_text(&p.id).clicked() {
                                    picked = Some(key);
                                }
                            }
                        });
                }
            });
        if let Some(p) = picked {
            self.pick_part(p);
        }
        ui.separator();
        self.part_form_ui(ui, open)
    }

    fn macros_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(MACROS_NOTE).color(theme.faint));
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.add(
                egui::TextEdit::singleline(&mut self.macro_query)
                    .hint_text("name, file or description")
                    .desired_width(300.0),
            );
        });
        self.macro_rows(open);
        let mut picked = None;
        let groups = grouped_macros(&self.macro_rows, &self.macro_query);
        if groups.is_empty() {
            ui.label(RichText::new("No macros match.").color(theme.faint));
        }
        egui::ScrollArea::vertical()
            .id_salt("library manager macros")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let searching = !self.macro_query.trim().is_empty();
                for (source, rows) in &groups {
                    egui::CollapsingHeader::new(format!("{source} ({})", rows.len()))
                        .id_salt(("macros", source))
                        .default_open(true)
                        .open(searching.then_some(true))
                        .show(ui, |ui| {
                            for m in rows {
                                let id = m.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                                let mut text = format!("{}  ({id})", m.name);
                                if !m.value_sets.is_empty() {
                                    text.push_str(&format!("  {} variants", m.value_sets.len()));
                                }
                                if m.error.is_some() {
                                    text.push_str("  (cannot be read)");
                                }
                                let on = self.picked_macro.as_ref() == Some(&m.path);
                                let r = ui.selectable_label(on, text);
                                let hint = m.error.as_deref().unwrap_or(&m.description);
                                let r = if hint.is_empty() { r } else { r.on_hover_text(hint) };
                                if r.clicked() {
                                    picked = Some(m.path.clone());
                                }
                            }
                        });
                }
            });
        if let Some(p) = picked {
            self.pick_macro(p);
        }
        ui.separator();
        let Some(m) = self
            .picked_macro
            .as_ref()
            .and_then(|p| self.macro_rows.iter().find(|m| &m.path == p))
            .cloned()
        else {
            ui.label(RichText::new("Pick a macro to rename, delete, copy or move it.").color(theme.faint));
            return;
        };
        ui.label(RichText::new(format!("{} ({})", m.name, m.source)).strong());
        if m.project {
            let mut change = None;
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut self.macro_name).desired_width(220.0));
                if ui
                    .button("Rename")
                    .on_hover_text("Give the macro this name; its file takes the name's id")
                    .clicked()
                {
                    change = Some(MacroChange::Rename);
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .button("Delete")
                    .on_hover_text("Delete the project's macro; Undo brings it back")
                    .clicked()
                {
                    change = Some(MacroChange::Delete);
                }
                let sources: Vec<String> = open.project.meta.libraries.iter().map(|l| l.name.clone()).collect();
                ui.add_enabled_ui(!sources.is_empty(), |ui| {
                    ui.menu_button("Move to library", |ui| {
                        for name in sources {
                            if ui.button(&name).clicked() {
                                change = Some(MacroChange::MoveTo(name));
                                ui.close_menu();
                            }
                        }
                    })
                    .response
                    .on_hover_text(
                        "Write the macro into a library source's macros folder and delete the project's copy \
                         (Undo brings the copy back; the library's file stays)",
                    );
                });
            });
            if let Some(c) = change {
                self.apply_macro(open, c);
            }
        } else {
            if ui
                .button("Copy to project")
                .on_hover_text("Copy this library macro into the project's macros folder, where it can be changed")
                .clicked()
            {
                self.apply_macro(open, MacroChange::CopyToProject);
            }
            ui.label(
                RichText::new("This is a library source's macro: it is changed in its library, not here.")
                    .color(theme.faint),
            );
        }
    }

    /// Pick a macro in the list by its file: its name fills the field.
    pub fn pick_macro(&mut self, path: PathBuf) {
        if let Some(m) = self.macro_rows.iter().find(|m| m.path == path) {
            self.macro_name = m.name.clone();
        }
        self.picked_macro = Some(path);
    }

    /// Change the picked macro; the outcome shows as the message.
    pub fn apply_macro(&mut self, open: &mut Open, change: MacroChange) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(path) = self.picked_macro.clone() else {
            return;
        };
        let name = self
            .macro_rows
            .iter()
            .find(|m| m.path == path)
            .map_or_else(|| path.display().to_string(), |m| m.name.clone());
        let result = match change {
            MacroChange::Rename => open.rename_macro(&path, &self.macro_name).map(|to| {
                self.picked_macro = Some(to);
                format!("Renamed macro {name} to {}.", self.macro_name.trim())
            }),
            MacroChange::Delete => open.delete_macro(&path).map(|()| {
                self.picked_macro = None;
                format!("Deleted macro {name}; Undo brings it back.")
            }),
            MacroChange::CopyToProject => open.copy_macro_to_project(&path).map(|to| {
                self.picked_macro = Some(to);
                format!("Copied macro {name} into the project.")
            }),
            MacroChange::MoveTo(source) => open.move_macro_to_source(&path, &source).map(|to| {
                self.picked_macro = Some(to);
                format!("Moved macro {name} to library {source}.")
            }),
        };
        // What changed on disk is listed again.
        self.macro_rows_for = None;
        self.message = match result {
            Ok(m) => m,
            Err(e) => e,
        };
    }

    /// Empty the form for a new part.
    pub fn start_new_part(&mut self) {
        self.new_part = true;
        self.part_form = PartForm::default();
    }

    /// Pick a part in the list: its fields fill the form.
    pub fn pick_part(&mut self, key: (Origin, String)) {
        if let Some(row) = self
            .part_rows
            .iter()
            .find(|r| (&r.origin, &r.part.id) == (&key.0, &key.1))
        {
            self.part_form = PartForm::of(&row.part);
            self.part_loaded = self.part_form.clone();
        }
        self.new_part = false;
        self.picked_part = Some(key);
    }

    fn part_form_ui(&mut self, ui: &mut egui::Ui, open: &mut Open) -> Outcome {
        let faint = Theme::of(ui.ctx()).faint;
        let picked = self.picked_part.clone().filter(|_| !self.new_part);
        if picked.is_none() && !self.new_part {
            ui.label(RichText::new("Pick a part to edit it or attach its drawings, or make a New part.").color(faint));
            return Outcome::None;
        }
        let mut out = Outcome::None;
        let own = self.new_part || picked.as_ref().is_some_and(|(o, _)| *o == Origin::Project);
        match &picked {
            Some((origin, id)) => {
                ui.label(RichText::new(format!("{id} ({})", origin.label())).strong());
                if let Some(row) = self.part_rows.iter().find(|r| (&r.origin, &r.part.id) == (origin, id)) {
                    ui.label(RichText::new(drawings_line(&row.part)).color(faint));
                }
            }
            None => {
                let id = wc_core::Part::make_id(&self.part_form.manufacturer, &self.part_form.order_number);
                ui.label(RichText::new(format!("New part {id}")).strong());
            }
        }
        ui.add_enabled_ui(own, |ui| {
            egui::Grid::new("library manager part")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for (label, field) in [
                        ("Maker", &mut self.part_form.manufacturer),
                        ("Order number", &mut self.part_form.order_number),
                        ("Description", &mut self.part_form.description),
                        ("Symbol", &mut self.part_form.symbol),
                    ] {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(field).desired_width(300.0));
                        ui.end_row();
                    }
                    ui.label("Properties");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.part_form.properties)
                            .hint_text("Name = value, one a line")
                            .desired_rows(4)
                            .desired_width(300.0),
                    );
                    ui.end_row();
                });
        });
        ui.horizontal(|ui| match &picked {
            None => {
                if ui
                    .button("Create")
                    .on_hover_text("Make this part in the project; its id is made from the maker and order number")
                    .clicked()
                {
                    self.apply_part(open, PartChange::Create);
                }
                if ui.button("Cancel").clicked() {
                    self.new_part = false;
                }
            }
            Some((_, id)) => {
                if own {
                    if ui
                        .button("Save changes")
                        .on_hover_text("Give the project's copy these fields")
                        .clicked()
                    {
                        self.apply_part(open, PartChange::Save);
                    }
                    if ui
                        .button("Delete")
                        .on_hover_text("Delete the project's copy; refused while a device uses it")
                        .clicked()
                    {
                        self.apply_part(open, PartChange::Delete);
                    }
                }
                if ui
                    .button("Attach footprint drawing")
                    .on_hover_text("Store the maker's DXF outline with the part in its library, as the panel layout does")
                    .clicked()
                {
                    out = self.attach(crate::panels::Attach::Footprint, id);
                }
                if ui
                    .button("Attach 3D model")
                    .on_hover_text("Store the size of the maker's STEP model with the part in its library, as the panel layout does")
                    .clicked()
                {
                    out = self.attach(crate::panels::Attach::Model, id);
                }
            }
        });
        if let Some((Origin::Source(_), _)) = &picked {
            ui.label(
                RichText::new("This is a library source's part: it is changed in its library, not here.").color(faint),
            );
        }
        out
    }

    /// Ask the app for the file to attach to part `id` as `kind` (refused in a shared session).
    pub fn attach(&mut self, kind: crate::panels::Attach, id: &str) -> Outcome {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return Outcome::None;
        }
        Outcome::Attach(kind, id.to_owned())
    }

    /// Fill the parts form again from project copy `id` when it shows it: always after its
    /// own save or create (`own`), else (after a cable type save changed the copy) only while
    /// it has no edits of its own. Edits are kept, and Save changes merges them with the copy
    /// as it is then ([`Self::part_form_over`]).
    fn refill_part_form(&mut self, open: &Open, id: &str, own: bool) {
        let shows = !self.new_part
            && self
                .picked_part
                .as_ref()
                .is_some_and(|(o, p)| *o == Origin::Project && p == id);
        if !shows || !(own || self.part_form == self.part_loaded) {
            return;
        }
        if let Ok((now, _)) = open.part_copy(id) {
            self.part_form = PartForm::of(&now);
            self.part_loaded = self.part_form.clone();
        }
    }

    /// The form to save over part `now`: each field the user left as it was filled takes
    /// `now`'s value, and so does each property (by name) left as it was. A field or property
    /// changed both here and elsewhere since is refused, naming it.
    fn part_form_over(&self, now: &wc_core::Part) -> Result<PartForm, String> {
        let changed = |name: &str| {
            format!("{name} was changed elsewhere since this part was picked: pick it again to see its values.")
        };
        let now = PartForm::of(now);
        let loaded = &self.part_loaded;
        let mut out = self.part_form.clone();
        let fields = [
            ("Maker", &mut out.manufacturer, &loaded.manufacturer, &now.manufacturer),
            (
                "Order number",
                &mut out.order_number,
                &loaded.order_number,
                &now.order_number,
            ),
            (
                "Description",
                &mut out.description,
                &loaded.description,
                &now.description,
            ),
            ("Symbol", &mut out.symbol, &loaded.symbol, &now.symbol),
        ];
        for (name, mine, loaded, now) in fields {
            if !merge_field(mine, loaded, now) {
                return Err(changed(name));
            }
        }
        if out.properties != loaded.properties || now.properties != loaded.properties {
            // Property by property, so a cable type save (outer diameter, say) and an edit of
            // another property here both stay.
            let mine = parse_properties(&out.properties)?;
            let was = parse_properties(&loaded.properties)?;
            let now = parse_properties(&now.properties)?;
            let mut merged = BTreeMap::new();
            for key in mine.keys().chain(was.keys()).chain(now.keys()) {
                let (m, w, n) = (mine.get(key), was.get(key), now.get(key));
                let v = if m == w {
                    n
                } else if n != w && m != n {
                    return Err(changed(&format!("Property {key}")));
                } else {
                    m
                };
                if let Some(v) = v {
                    merged.insert(key.clone(), v.clone());
                }
            }
            out.properties = properties_text(&merged);
        }
        Ok(out)
    }

    /// Fill the cable types form again from project copy `id` when it shows it: always after
    /// its own save (`own`), else only while it has no edits of its own. Edits are kept, and
    /// Save changes merges them with the copy as it is then ([`Self::cable_form_over`]).
    fn refill_cable_form(&mut self, open: &Open, id: &str, own: bool) {
        let shows = !self.new_cable
            && self
                .picked_cable
                .as_ref()
                .is_some_and(|(o, p)| *o == Origin::Project && p == id);
        if !shows || !(own || self.cable_form == self.cable_loaded) {
            return;
        }
        if let Ok((now, _)) = open.part_copy(id) {
            self.cable_form = CableForm::of(&now);
            self.cable_loaded = self.cable_form.clone();
        }
    }

    /// Make, save or delete a part as the form and the picked part say; the outcome shows as
    /// the message.
    pub fn apply_part(&mut self, open: &mut Open, change: PartChange) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let picked = self.picked_part.clone().filter(|_| !self.new_part);
        let result = match (change, picked) {
            (PartChange::Create, _) => self.part_form.part().and_then(|p| open.create_part_copy(p)).map(|id| {
                self.new_part = false;
                self.picked_part = Some((Origin::Project, id.clone()));
                self.refill_part_form(open, &id, true);
                format!("Made part {id} in the project; Undo takes it back.")
            }),
            (_, None) => Err("Pick a part first.".to_owned()),
            (_, Some((Origin::Source(source), id))) => Err(format!(
                "Part {id} is library {source}'s: the project has no copy of it to change here."
            )),
            (PartChange::Save, Some((Origin::Project, id))) => open.part_copy(&id).and_then(|(old, _)| {
                let p = self.part_form_over(&old)?.part()?;
                open.edit_part_copy(&id, &p)?;
                self.refill_cable_form(open, &id, false);
                self.refill_part_form(open, &id, true);
                Ok(format!("Saved part {id}."))
            }),
            (PartChange::Delete, Some((Origin::Project, id))) => open.delete_part_copy(&id).map(|()| {
                self.picked_part = None;
                format!("Deleted the project's copy of part {id}; Undo brings it back.")
            }),
        };
        self.message = match result {
            Ok(m) => m,
            Err(e) => e,
        };
    }
}

impl LibraryManager {
    fn terminations_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(TERMINATIONS_NOTE).color(theme.faint));
        let rows = self.termination_rows(open).to_vec();
        // A pick that no longer exists (taken back by Undo, say) is dropped: Rename and Remove
        // would find nothing to change (#2158 review).
        if self
            .picked_termination
            .as_deref()
            .is_some_and(|p| !rows.iter().any(|r| wc_core::termination::same(p, &r.name)))
        {
            self.picked_termination = None;
        }
        if rows.is_empty() {
            ui.label(RichText::new("No termination types yet: add one below.").color(theme.faint));
        }
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("library manager terminations")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for r in &rows {
                    let mut text = r.name.clone();
                    let mut used = Vec::new();
                    if r.ends > 0 {
                        used.push(format!("{} wire end{}", r.ends, if r.ends == 1 { "" } else { "s" }));
                    }
                    if r.potentials > 0 {
                        used.push(format!("{} by potential", r.potentials));
                    }
                    if !used.is_empty() {
                        text.push_str(&format!("  ({})", used.join(", ")));
                    }
                    if !r.listed {
                        text.push_str("  not listed");
                    }
                    let on = self
                        .picked_termination
                        .as_deref()
                        .is_some_and(|p| wc_core::termination::same(p, &r.name));
                    if ui.selectable_label(on, text).clicked() {
                        picked = Some(r.name.clone());
                    }
                }
            });
        if let Some(name) = picked {
            self.termination_name = name.clone();
            self.picked_termination = Some(name);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(
                egui::TextEdit::singleline(&mut self.termination_name)
                    .hint_text("e.g. ferrule 1.5 mm² 8 mm")
                    .desired_width(260.0),
            );
        });
        let picked = self.picked_termination.clone();
        let listed = picked.as_deref().is_some_and(|p| {
            open.project
                .meta
                .terminations
                .iter()
                .any(|t| wc_core::termination::same(t, p))
        });
        ui.horizontal(|ui| {
            if ui
                .button("Add to list")
                .on_hover_text("Add the name typed to the project's list")
                .clicked()
            {
                self.add_termination(open);
            }
            if ui
                .add_enabled(picked.is_some(), egui::Button::new("Rename"))
                .on_hover_text("Give the picked type the name typed, on every wire end that uses it too")
                .clicked()
            {
                self.rename_termination(open);
            }
            if ui
                .add_enabled(listed, egui::Button::new("Remove from list"))
                .on_hover_text("Take the picked type off the list; the wire ends that use it keep it")
                .clicked()
            {
                self.remove_termination(open);
            }
        });
    }

    /// Add the name typed to the project's list of termination types.
    pub fn add_termination(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let name = self.termination_name.trim().to_owned();
        self.message = match add_termination(open, &name) {
            Ok(()) => {
                self.picked_termination = Some(name.clone());
                format!("Added {name}.")
            }
            Err(e) => format!("Not added: {e}"),
        };
    }

    /// Give the picked termination type the name typed.
    pub fn rename_termination(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(old) = self.picked_termination.clone() else {
            return;
        };
        let rows = wc_core::termination::rows(&open.project);
        if !rows.iter().any(|r| wc_core::termination::same(&r.name, &old)) {
            self.picked_termination = None;
            self.message = format!("Not renamed: {old} is no longer used or listed.");
            return;
        }
        let new = self.termination_name.trim().to_owned();
        self.message = match rename_termination(open, &old, &new) {
            Ok(ends) => {
                self.picked_termination = Some(new.clone());
                format!(
                    "Renamed {old} to {new} ({ends} wire end{}).",
                    if ends == 1 { "" } else { "s" }
                )
            }
            Err(e) => format!("Not renamed: {e}"),
        };
    }

    /// Take the picked termination type off the list.
    pub fn remove_termination(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(name) = self.picked_termination.clone() else {
            return;
        };
        self.message = if remove_termination(open, &name) {
            format!("Removed {name} from the list; the wire ends that use it keep it.")
        } else {
            format!("{name} is not listed.")
        };
    }
}

impl LibraryManager {
    fn terminal_types_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(TERMINAL_TYPES_NOTE).color(theme.faint));
        let rows = self.terminal_type_rows(open).to_vec();
        // A pick that no longer exists (taken back by Undo, say) is dropped: Rename and Remove
        // would find nothing to change.
        if self
            .picked_terminal_type
            .as_deref()
            .is_some_and(|p| !rows.iter().any(|r| wc_core::terminal_type::same(p, &r.name)))
        {
            self.picked_terminal_type = None;
        }
        if rows.is_empty() {
            ui.label(RichText::new("No terminal types yet: add one below.").color(theme.faint));
        }
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("library manager terminal types")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for r in &rows {
                    let mut text = r.name.clone();
                    if r.terminals > 0 {
                        let s = if r.terminals == 1 { "" } else { "s" };
                        text.push_str(&format!("  ({} terminal{s})", r.terminals));
                    }
                    if !r.listed {
                        text.push_str("  not listed");
                    }
                    let on = self
                        .picked_terminal_type
                        .as_deref()
                        .is_some_and(|p| wc_core::terminal_type::same(p, &r.name));
                    if ui.selectable_label(on, text).clicked() {
                        picked = Some(r.name.clone());
                    }
                }
            });
        if let Some(name) = picked {
            self.terminal_type_name = name.clone();
            self.picked_terminal_type = Some(name);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(
                egui::TextEdit::singleline(&mut self.terminal_type_name)
                    .hint_text("e.g. feed-through 2.5 mm²")
                    .desired_width(260.0),
            );
        });
        let picked = self.picked_terminal_type.clone();
        let listed = picked.as_deref().is_some_and(|p| {
            open.project
                .meta
                .terminal_types
                .iter()
                .any(|t| wc_core::terminal_type::same(t, p))
        });
        ui.horizontal(|ui| {
            if ui
                .button("Add to list")
                .on_hover_text("Add the name typed to the project's list")
                .clicked()
            {
                self.add_terminal_type(open);
            }
            if ui
                .add_enabled(picked.is_some(), egui::Button::new("Rename"))
                .on_hover_text("Give the picked type the name typed, on every terminal that has it too")
                .clicked()
            {
                self.rename_terminal_type(open);
            }
            if ui
                .add_enabled(listed, egui::Button::new("Remove from list"))
                .on_hover_text("Take the picked type off the list; the terminals that have it keep it")
                .clicked()
            {
                self.remove_terminal_type(open);
            }
        });
    }

    /// Add the name typed to the project's list of terminal types.
    pub fn add_terminal_type(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let name = self.terminal_type_name.trim().to_owned();
        self.message = match add_terminal_type(open, &name) {
            Ok(()) => {
                self.picked_terminal_type = Some(name.clone());
                format!("Added {name}.")
            }
            Err(e) => format!("Not added: {e}"),
        };
    }

    /// Give the picked terminal type the name typed.
    pub fn rename_terminal_type(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(old) = self.picked_terminal_type.clone() else {
            return;
        };
        let rows = wc_core::terminal_type::rows(&open.project);
        if !rows.iter().any(|r| wc_core::terminal_type::same(&r.name, &old)) {
            self.picked_terminal_type = None;
            self.message = format!("Not renamed: {old} is no longer used or listed.");
            return;
        }
        let new = self.terminal_type_name.trim().to_owned();
        self.message = match rename_terminal_type(open, &old, &new) {
            Ok(n) => {
                self.picked_terminal_type = Some(new.clone());
                format!(
                    "Renamed {old} to {new} ({n} terminal{}).",
                    if n == 1 { "" } else { "s" }
                )
            }
            Err(e) => format!("Not renamed: {e}"),
        };
    }

    /// Take the picked terminal type off the list.
    pub fn remove_terminal_type(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(name) = self.picked_terminal_type.clone() else {
            return;
        };
        self.message = if remove_terminal_type(open, &name) {
            format!("Removed {name} from the list; the terminals that have it keep it.")
        } else {
            format!("{name} is not listed.")
        };
    }
}

impl LibraryManager {
    fn classification_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        use wc_core::classification::same;
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(CLASSIFICATION_NOTE).color(theme.faint));
        let rows = self.category_rows(open).to_vec();
        // A pick that no longer exists (taken back by Undo, say) is dropped.
        if self
            .picked_category
            .as_deref()
            .is_some_and(|p| !rows.iter().any(|r| same(p, &r.path)))
        {
            self.picked_category = None;
        }
        if rows.is_empty() {
            ui.label(RichText::new("No categories yet: add one below.").color(theme.faint));
        }
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("library manager classification")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for r in &rows {
                    let mut text = format!("{}{}", "    ".repeat(r.depth), r.name());
                    let mut uses = Vec::new();
                    if r.symbols > 0 {
                        uses.push(format!("{} symbol{}", r.symbols, if r.symbols == 1 { "" } else { "s" }));
                    }
                    if r.parts > 0 {
                        uses.push(format!("{} part{}", r.parts, if r.parts == 1 { "" } else { "s" }));
                    }
                    if !uses.is_empty() {
                        text.push_str(&format!("  ({})", uses.join(", ")));
                    }
                    if !r.listed {
                        text.push_str("  not listed");
                    }
                    let on = self.picked_category.as_deref().is_some_and(|p| same(p, &r.path));
                    if ui.selectable_label(on, text).on_hover_text(&r.path).clicked() {
                        picked = Some(r.path.clone());
                    }
                }
            });
        if let Some(path) = picked {
            self.category_path = path.clone();
            self.picked_category = Some(path);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Category");
            ui.add(
                egui::TextEdit::singleline(&mut self.category_path)
                    .hint_text("e.g. Motors/AC motors")
                    .desired_width(260.0),
            );
        });
        let picked = self.picked_category.clone();
        let listed = picked
            .as_deref()
            .is_some_and(|p| open.project.meta.classification.iter().any(|c| same(c, p)));
        ui.horizontal(|ui| {
            if ui
                .button("Add to list")
                .on_hover_text("Add the category typed to the project's tree")
                .clicked()
            {
                self.add_category(open);
            }
            if ui
                .add_enabled(picked.is_some(), egui::Button::new("Rename"))
                .on_hover_text(
                    "Give the picked category the path typed; the categories below it and the project's own symbol and part copies filed there follow",
                )
                .clicked()
            {
                self.rename_category(open);
            }
            if ui
                .add_enabled(listed, egui::Button::new("Remove from list"))
                .on_hover_text("Take the picked category off the list; what is filed under it keeps it")
                .clicked()
            {
                self.remove_category(open);
            }
        });
    }

    /// Add the category typed to the project's classification.
    pub fn add_category(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let path = wc_core::classification::normalize(&self.category_path);
        self.message = match add_category(open, &path) {
            Ok(()) => {
                self.picked_category = Some(path.clone());
                format!("Added {path}.")
            }
            Err(e) => format!("Not added: {e}"),
        };
    }

    /// Give the picked category the path typed, on the project's own copies filed there too.
    pub fn rename_category(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(old) = self.picked_category.clone() else {
            return;
        };
        if !self
            .category_rows(open)
            .iter()
            .any(|r| wc_core::classification::same(&r.path, &old))
        {
            self.picked_category = None;
            self.message = format!("Not renamed: {old} is no longer used or listed.");
            return;
        }
        let new = wc_core::classification::normalize(&self.category_path);
        self.message = match open.rename_category(&old, &new) {
            Ok((symbols, parts)) => {
                self.picked_category = Some(new.clone());
                self.follow_category_rename(&old, &new);
                format!(
                    "Renamed {old} to {new} ({symbols} symbol cop{}, {parts} part cop{} of the project; a library source's items keep theirs).",
                    if symbols == 1 { "y" } else { "ies" },
                    if parts == 1 { "y" } else { "ies" },
                )
            }
            Err(e) => format!("Not renamed: {e}"),
        };
    }

    /// Keep the Symbols tab's Category field and the part form's `Category` property on a
    /// renamed category, so a later Set category or Save changes does not put the old one
    /// back. Other edits typed in the form stay.
    fn follow_category_rename(&mut self, old: &str, new: &str) {
        use wc_core::classification::renamed;
        if let Some(c) = renamed(&self.category, old, new) {
            self.category = c;
        }
        self.part_form.properties = category_renamed(&self.part_form.properties, old, new);
        // The values the form was filled with follow too: the rename is a change made
        // elsewhere, so an Undo of it is not saved back over by Save changes (#2172 review).
        self.part_loaded.properties = category_renamed(&self.part_loaded.properties, old, new);
    }

    /// Take the picked category off the list.
    pub fn remove_category(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(path) = self.picked_category.clone() else {
            return;
        };
        self.message = if remove_category(open, &path) {
            format!("Removed {path} from the list; what is filed under it keeps it.")
        } else {
            format!("{path} is not listed.")
        };
    }
}

impl LibraryManager {
    fn cables_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(CABLES_NOTE).color(theme.faint));
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.add(
                egui::TextEdit::singleline(&mut self.cable_query)
                    .hint_text("maker, order number, description or core")
                    .desired_width(260.0),
            );
            if ui
                .button("New cable type")
                .on_hover_text("Make a cable type of the project's own: fill in the form below, then Create")
                .clicked()
            {
                self.start_new_cable();
            }
        });
        self.part_rows(open);
        if let Some(p) = &self.part_rows_problem {
            ui.label(RichText::new(p).color(theme.error));
        }
        // A pick that no longer exists (taken back by Undo, say) is dropped.
        if let Some(key) = &self.picked_cable
            && !cable_rows(&self.part_rows)
                .iter()
                .any(|r| (&r.origin, &r.part.id) == (&key.0, &key.1))
        {
            self.picked_cable = None;
        }
        let mut picked = None;
        let cables: Vec<PartRow> = cable_rows(&self.part_rows).into_iter().cloned().collect();
        let groups = grouped_parts(&cables, &self.cable_query, PartGroup::Maker);
        if groups.is_empty() {
            ui.label(RichText::new("No cable types match.").color(theme.faint));
        }
        egui::ScrollArea::vertical()
            .id_salt("library manager cables")
            .max_height(240.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let searching = !self.cable_query.trim().is_empty();
                for (group, rows) in &groups {
                    egui::CollapsingHeader::new(format!("{group} ({})", rows.len()))
                        .id_salt(("cables", group))
                        .open(searching.then_some(true))
                        .show(ui, |ui| {
                            for row in rows {
                                let p = &row.part;
                                let key = (row.origin.clone(), p.id.clone());
                                let c = wc_core::cable_type::CableType::of(p);
                                let mut text = format!(
                                    "{}  {}  {} core{}",
                                    p.order_number,
                                    p.description,
                                    c.cores.len(),
                                    if c.cores.len() == 1 { "" } else { "s" }
                                );
                                if !c.section.is_empty() {
                                    text.push_str(&format!(" x {}", c.section));
                                }
                                text.push_str(&format!("  [{}]", row.origin.label()));
                                if let Some(w) = &row.hidden_by {
                                    text.push_str(&format!("  (not used: {w} wins)"));
                                }
                                let on = !self.new_cable && self.picked_cable.as_ref() == Some(&key);
                                if ui.selectable_label(on, text).on_hover_text(&p.id).clicked() {
                                    picked = Some(key);
                                }
                            }
                        });
                }
            });
        if let Some(p) = picked {
            self.pick_cable(p);
        }
        ui.separator();
        self.cable_form_ui(ui, open);
    }

    fn cable_form_ui(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let faint = Theme::of(ui.ctx()).faint;
        let picked = self.picked_cable.clone().filter(|_| !self.new_cable);
        if picked.is_none() && !self.new_cable {
            ui.label(RichText::new("Pick a cable type to edit it, or make a New cable type.").color(faint));
            return;
        }
        let own = self.new_cable || picked.as_ref().is_some_and(|(o, _)| *o == Origin::Project);
        match &picked {
            Some((origin, id)) => {
                ui.label(RichText::new(format!("{id} ({})", origin.label())).strong());
            }
            None => {
                let id = wc_core::Part::make_id(&self.cable_form.manufacturer, &self.cable_form.order_number);
                ui.label(RichText::new(format!("New cable type {id}")).strong());
            }
        }
        ui.add_enabled_ui(own, |ui| {
            egui::Grid::new("library manager cable")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for (label, field, hint) in [
                        ("Maker", &mut self.cable_form.manufacturer, ""),
                        ("Order number", &mut self.cable_form.order_number, ""),
                        (
                            "Description",
                            &mut self.cable_form.description,
                            "e.g. Control cable 3G1.5",
                        ),
                        (
                            "Core cross-section",
                            &mut self.cable_form.section,
                            "e.g. 1.5 mm² or 18 AWG",
                        ),
                        ("Outer diameter", &mut self.cable_form.diameter, "e.g. 8.4 mm"),
                    ] {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(field).hint_text(hint).desired_width(300.0));
                        ui.end_row();
                    }
                    let n = wc_core::cable_type::CableType::parse_cores(&self.cable_form.cores).len();
                    ui.label(format!("Cores ({n})"));
                    ui.add(
                        egui::TextEdit::multiline(&mut self.cable_form.cores)
                            .hint_text("One core a line: name, then colour (1 BN)")
                            .desired_rows(5)
                            .desired_width(300.0),
                    );
                    ui.end_row();
                });
        });
        ui.horizontal(|ui| match &picked {
            None => {
                if ui
                    .button("Create")
                    .on_hover_text(
                        "Make this cable type in the project; its id is made from the maker and order number",
                    )
                    .clicked()
                {
                    self.apply_cable(open, PartChange::Create);
                }
                if ui.button("Cancel").clicked() {
                    self.cancel_new_cable();
                }
            }
            Some(_) if own => {
                if ui
                    .button("Save changes")
                    .on_hover_text("Give the project's cable type these values; its other properties stay")
                    .clicked()
                {
                    self.apply_cable(open, PartChange::Save);
                }
                if ui
                    .button("Delete")
                    .on_hover_text("Delete the project's cable type; refused while a device uses it")
                    .clicked()
                {
                    self.apply_cable(open, PartChange::Delete);
                }
            }
            Some(_) => {
                ui.label(
                    RichText::new("This is a library source's cable type: it is changed in its library, not here.")
                        .color(faint),
                );
            }
        });
    }

    /// Empty the form for a new cable type.
    pub fn start_new_cable(&mut self) {
        self.new_cable = true;
        self.cable_form = CableForm::default();
    }

    /// Drop the new cable type's form: the picked one's values show again.
    pub fn cancel_new_cable(&mut self) {
        self.new_cable = false;
        match self.picked_cable.clone() {
            Some(key) => self.pick_cable(key),
            None => self.cable_form = CableForm::default(),
        }
    }

    /// Pick a cable type in the list: its values fill the form.
    pub fn pick_cable(&mut self, key: (Origin, String)) {
        self.cable_form = self
            .part_rows
            .iter()
            .find(|r| (&r.origin, &r.part.id) == (&key.0, &key.1))
            .map(|row| CableForm::of(&row.part))
            .unwrap_or_default();
        self.cable_loaded = self.cable_form.clone();
        self.new_cable = false;
        self.picked_cable = Some(key);
    }

    /// The form to save over cable type `now`: each field the user left as it was filled
    /// takes `now`'s value. A field changed both here and elsewhere since is refused.
    fn cable_form_over(&self, now: &wc_core::Part) -> Result<CableForm, String> {
        let now = CableForm::of(now);
        let loaded = &self.cable_loaded;
        let mut out = self.cable_form.clone();
        let fields = [
            ("Maker", &mut out.manufacturer, &loaded.manufacturer, &now.manufacturer),
            (
                "Order number",
                &mut out.order_number,
                &loaded.order_number,
                &now.order_number,
            ),
            (
                "Description",
                &mut out.description,
                &loaded.description,
                &now.description,
            ),
            ("Cores", &mut out.cores, &loaded.cores, &now.cores),
            ("Core cross-section", &mut out.section, &loaded.section, &now.section),
            ("Outer diameter", &mut out.diameter, &loaded.diameter, &now.diameter),
        ];
        for (name, mine, loaded, now) in fields {
            if !merge_field(mine, loaded, now) {
                return Err(format!(
                    "{name} was changed elsewhere since this cable type was picked: pick it again to see its values."
                ));
            }
        }
        Ok(out)
    }

    /// Make, save or delete a cable type as the form and the picked one say; the outcome
    /// shows as the message.
    pub fn apply_cable(&mut self, open: &mut Open, change: PartChange) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let picked = self.picked_cable.clone().filter(|_| !self.new_cable);
        let result = match (change, picked) {
            (PartChange::Create, _) => self
                .cable_form
                .part(None)
                .and_then(|p| open.create_part_copy(p))
                .map(|id| {
                    self.new_cable = false;
                    self.picked_cable = Some((Origin::Project, id.clone()));
                    self.refill_cable_form(open, &id, true);
                    format!("Made cable type {id} in the project; Undo takes it back.")
                }),
            (_, None) => Err("Pick a cable type first.".to_owned()),
            (_, Some((Origin::Source(source), id))) => Err(format!(
                "Cable type {id} is library {source}'s: the project has no copy of it to change here."
            )),
            (PartChange::Save, Some((Origin::Project, id))) => open.part_copy(&id).and_then(|(old, _)| {
                let p = self.cable_form_over(&old)?.part(Some(&old))?;
                open.edit_part_copy(&id, &p)?;
                self.refill_part_form(open, &id, false);
                self.refill_cable_form(open, &id, true);
                Ok(format!("Saved cable type {id}."))
            }),
            (PartChange::Delete, Some((Origin::Project, id))) => open.delete_part_copy(&id).map(|()| {
                self.picked_cable = None;
                format!("Deleted the project's cable type {id}; Undo brings it back.")
            }),
        };
        self.message = match result {
            Ok(m) => m,
            Err(e) => e,
        };
    }
}

impl LibraryManager {
    fn title_blocks_tab(&mut self, ui: &mut egui::Ui, open: &mut Open) {
        let theme = Theme::of(ui.ctx());
        ui.label(RichText::new(TITLE_BLOCKS_NOTE).color(theme.faint));
        let rows = wc_core::title_blocks::rows(&open.project);
        // A pick that no longer exists (taken back by Undo, say) is dropped, and said so.
        if let Some(gone) = self
            .picked_title_block
            .take_if(|p| !rows.iter().any(|r| wc_core::title_blocks::same(p, &r.name)))
        {
            self.message = format!("{gone} is no longer saved: pick another title block.");
        }
        if rows.is_empty() {
            ui.label(RichText::new("No saved title blocks yet: save the one in use below.").color(theme.faint));
        }
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("library manager title blocks")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for r in &rows {
                    let s = if r.boxes == 1 { "" } else { "es" };
                    let mut text = format!("{}  ({} columns, {} box{s})", r.name, r.columns, r.boxes);
                    if r.in_use {
                        text.push_str("  in use");
                    }
                    if let Some(count) = pages_count(&r.pages) {
                        text.push_str("  ");
                        text.push_str(&count);
                    }
                    let on = self
                        .picked_title_block
                        .as_deref()
                        .is_some_and(|p| wc_core::title_blocks::same(p, &r.name));
                    let mut label = ui.selectable_label(on, text);
                    if !r.pages.is_empty() {
                        label = label.on_hover_text(format!("Drawn with it as their own: {}", page_numbers(&r.pages)));
                    }
                    if label.clicked() {
                        picked = Some(r.name.clone());
                    }
                }
            });
        if let Some(name) = picked {
            self.title_block_name = name.clone();
            self.picked_title_block = Some(name);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(
                egui::TextEdit::singleline(&mut self.title_block_name)
                    .hint_text("e.g. A3 landscape")
                    .desired_width(260.0),
            );
        });
        let picked = self.picked_title_block.is_some();
        ui.horizontal(|ui| {
            if ui
                .button("Save current as")
                .on_hover_text("Save the page template in use under the name typed")
                .clicked()
            {
                self.save_title_block(open);
            }
            if ui
                .add_enabled(picked, egui::Button::new("Use for project"))
                .on_hover_text("Draw every page with the picked title block")
                .clicked()
            {
                self.use_title_block(open);
            }
            if ui
                .add_enabled(picked, egui::Button::new("Update from current"))
                .on_hover_text("Replace the picked title block with the page template in use")
                .clicked()
            {
                self.update_title_block(open);
            }
            if ui
                .add_enabled(picked, egui::Button::new("Rename"))
                .on_hover_text("Give the picked title block the name typed")
                .clicked()
            {
                self.rename_title_block(open);
            }
            if ui
                .add_enabled(picked, egui::Button::new("Delete"))
                .on_hover_text("Delete the picked title block; the page template in use stays, and pages drawn with it go back to that")
                .clicked()
            {
                self.remove_title_block(open);
            }
        });
    }

    /// The picked saved title block, or `None` with a message when there is none or Undo took
    /// it back.
    fn picked_saved_title_block(&mut self, open: &Open, verb: &str) -> Option<String> {
        let name = self.picked_title_block.clone()?;
        let saved = open
            .project
            .meta
            .saved_title_blocks
            .iter()
            .any(|s| wc_core::title_blocks::same(&s.name, &name));
        if saved {
            Some(name)
        } else {
            self.picked_title_block = None;
            self.message = format!("Not {verb}: {name} is no longer saved.");
            None
        }
    }

    /// Save the page template in use under the name typed.
    pub fn save_title_block(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let name = self.title_block_name.trim().to_owned();
        self.message = match save_title_block(open, &name) {
            Ok(()) => {
                self.picked_title_block = Some(name.clone());
                format!("Saved the page template in use as {name}.")
            }
            Err(e) => format!("Not saved: {e}"),
        };
    }

    /// Draw every page with the picked saved title block.
    pub fn use_title_block(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(name) = self.picked_saved_title_block(open, "used") else {
            return;
        };
        self.message = match use_title_block(open, &name) {
            Ok(()) => format!("Every page is drawn with {name} now."),
            Err(e) => format!("Not used: {e}"),
        };
    }

    /// Replace the picked saved title block with the page template in use.
    pub fn update_title_block(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(name) = self.picked_saved_title_block(open, "updated") else {
            return;
        };
        update_title_block(open, &name);
        self.message = format!("{name} now holds the page template in use.");
    }

    /// Give the picked saved title block the name typed.
    pub fn rename_title_block(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(old) = self.picked_saved_title_block(open, "renamed") else {
            return;
        };
        let new = self.title_block_name.trim().to_owned();
        self.message = match rename_title_block(open, &old, &new) {
            Ok(()) => {
                self.picked_title_block = Some(new.clone());
                format!("Renamed {old} to {new}.")
            }
            Err(e) => format!("Not renamed: {e}"),
        };
    }

    /// Delete the picked saved title block.
    pub fn remove_title_block(&mut self, open: &mut Open) {
        if self.shared {
            self.message = SHARED_NOTE.into();
            return;
        }
        let Some(name) = self.picked_saved_title_block(open, "deleted") else {
            return;
        };
        let pages = wc_core::title_blocks::pages_using(&open.project, &name);
        remove_title_block(open, &name);
        self.picked_title_block = None;
        self.message = if pages.is_empty() {
            format!("Deleted {name}; the page template in use stays.")
        } else {
            let (s, go) = if pages.len() == 1 { ("", "goes") } else { ("s", "go") };
            format!(
                "Deleted {name}; the page template in use stays, and page{s} {} {go} back to it.",
                page_numbers(&pages)
            )
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The texts a frame of the window paints (two frames, so the layout has settled).
    fn texts(ctx: &egui::Context, m: &mut LibraryManager, o: &mut Open) -> Vec<String> {
        let mut syncs = Syncs::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            m.show(ctx, o, &mut syncs);
        });
        ctx.run(egui::RawInput::default(), |ctx| {
            m.show(ctx, o, &mut syncs);
        })
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
    }

    fn names(o: &Open) -> Vec<String> {
        o.project.meta.libraries.iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn sources_are_listed_in_order_and_added_moved_and_removed_as_undo_steps() -> Result<(), String> {
        let (tmp, mut o) = crate::state::tests::project();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t == "starter"), "{shown:?}");
        assert!(
            shown.iter().any(|t| t.starts_with("Sources higher in the list win")),
            "{shown:?}"
        );

        std::fs::create_dir_all(tmp.path().join("shop").join("symbols")).map_err(|e| e.to_string())?;
        m.new_name = "shop".into();
        m.new_location = "../shop".into();
        m.add(&mut o);
        assert_eq!(names(&o), ["starter", "shop"], "{}", m.message);
        assert!(m.new_name.is_empty(), "the form is emptied");
        // The same name again is refused as `lib add` refuses it.
        m.new_name = "SHOP".into();
        m.new_location = "x".into();
        m.add(&mut o);
        assert!(m.message.contains("exists"), "{}", m.message);
        assert_eq!(names(&o), ["starter", "shop"]);
        // A git source shows its reference; the location shows without a password.
        m.new_name = "web".into();
        m.new_kind = "git".into();
        m.new_location = "https://user:secret@example.com/lib.git".into();
        m.new_reference = "v2".into();
        m.add(&mut o);
        assert_eq!(names(&o), ["starter", "shop", "web"]);
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t == "v2"), "{shown:?}");
        assert!(shown.iter().any(|t| t == "Sync"), "{shown:?}");
        assert!(!shown.iter().any(|t| t.contains("secret")), "{shown:?}");

        move_source(&mut o, 2, true);
        assert_eq!(names(&o), ["starter", "web", "shop"]);
        move_source(&mut o, 0, true);
        move_source(&mut o, 2, false);
        assert_eq!(names(&o), ["starter", "web", "shop"], "nothing moves past an end");
        remove_source(&mut o, 0);
        assert_eq!(names(&o), ["web", "shop"]);
        // Each change is its own undo step, saved with the project.
        o.undo();
        assert_eq!(names(&o), ["starter", "web", "shop"]);
        o.undo();
        assert_eq!(names(&o), ["starter", "shop", "web"]);
        o.save()?;
        let saved = wc_core::store::load(&o.dir).map_err(|e| e.to_string())?;
        assert_eq!(
            saved.meta.libraries.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["starter", "shop", "web"]
        );
        Ok(())
    }

    /// A macro of one line, named `name`, written as `<root>/macros/<id>.json`.
    fn write_macro(root: &std::path::Path, id: &str, name: &str, description: &str) -> std::path::PathBuf {
        let m = wc_core::macros::Macro {
            name: name.into(),
            description: description.into(),
            graphics: vec![wc_core::Shape::Line {
                a: wc_core::geom::Point::new(0.0, 0.0),
                b: wc_core::geom::Point::new(10.0, 0.0),
            }],
            ..Default::default()
        };
        wc_core::macros::write_macro(root, id, &m).unwrap()
    }

    /// The macros tab lists the project's macros, then each library source's, searched by
    /// name, file id and description; a project macro is renamed, moved to a library and
    /// deleted, a library's is copied into the project, each one undo step (#2035).
    #[test]
    fn macros_are_listed_renamed_copied_moved_and_deleted_as_undo_steps() -> Result<(), String> {
        let (tmp, mut o) = crate::state::tests::project();
        // A folder library of the test's own (the starter library is the repository's).
        let lib_root = tmp.path().join("shop");
        std::fs::create_dir_all(lib_root.join("symbols")).map_err(|e| e.to_string())?;
        let mut m = LibraryManager::for_project(&o);
        m.new_name = "shop".into();
        m.new_location = "../shop".into();
        m.add(&mut o);
        let starter = "shop".to_owned();
        let motor = write_macro(&o.dir, "motor", "Motor", "DOL starter");
        write_macro(&lib_root, "lamp", "Lamp", "Pilot light");
        m.tab = Tab::Macros;
        let rows = m.macro_rows(&o).to_vec();
        let groups = grouped_macros(&rows, "");
        assert_eq!(groups.first().map(|(g, _)| g.as_str()), Some("project"), "{groups:?}");
        assert!(
            groups
                .iter()
                .any(|(g, l)| *g == starter && l.iter().any(|e| e.name == "Lamp"))
        );
        let found = grouped_macros(&rows, "dol");
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].1.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["Motor"]
        );
        assert!(grouped_macros(&rows, "pilot lamp").iter().any(|(_, l)| l.len() == 1));
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t.starts_with("Motor")), "{shown:?}");
        // A macro saved with Save as macro shows at once, without a project edit.
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let listed = m.macro_rows(&o).len();
        let saved = o.save_page_macro(1, "Whole page", "")?;
        assert_eq!(m.macro_rows(&o).len(), listed + 1);
        o.delete_macro(&saved)?;

        // Rename: the file takes the new name's id; Undo puts the old file back.
        m.pick_macro(motor.clone());
        m.macro_name = "Motor starter".into();
        m.apply_macro(&mut o, MacroChange::Rename);
        let renamed = o.dir.join("macros").join("motor-starter.json");
        assert!(renamed.is_file() && !motor.exists(), "{}", m.message);
        assert_eq!(m.picked_macro.as_ref(), Some(&renamed));
        let back = wc_core::macros::read_macro(&renamed).map_err(|e| e.to_string())?;
        assert_eq!(back.name, "Motor starter");
        o.undo();
        assert!(motor.is_file() && !renamed.exists(), "undo puts the old file back");
        o.redo();
        assert!(renamed.is_file() && !motor.exists(), "redo renames it again");
        // A name whose id another macro has is refused, and nothing changes.
        write_macro(&o.dir, "pump", "Pump", "");
        m.pick_macro(renamed.clone());
        m.macro_name = "PUMP".into();
        m.apply_macro(&mut o, MacroChange::Rename);
        assert!(m.message.contains("already"), "{}", m.message);
        assert!(renamed.is_file());

        // Delete, then Undo.
        m.apply_macro(&mut o, MacroChange::Delete);
        assert!(!renamed.exists(), "{}", m.message);
        assert_eq!(m.picked_macro, None);
        o.undo();
        assert!(renamed.is_file(), "undo brings it back");

        // A library macro is copied into the project, and is not deleted from here.
        let lamp = lib_root.join("macros").join("lamp.json");
        m.pick_macro(lamp.clone());
        m.apply_macro(&mut o, MacroChange::Delete);
        assert!(lamp.is_file() && m.message.contains("library"), "{}", m.message);
        m.pick_macro(lamp.clone());
        m.apply_macro(&mut o, MacroChange::CopyToProject);
        let copied = o.dir.join("macros").join("lamp.json");
        assert!(copied.is_file() && lamp.is_file(), "{}", m.message);
        o.undo();
        assert!(!copied.exists(), "undo takes the copy back");

        // Move to the library: written there, the project's copy deleted (Undo brings it back).
        m.pick_macro(renamed.clone());
        m.apply_macro(&mut o, MacroChange::MoveTo(starter.clone()));
        let moved = lib_root.join("macros").join("motor-starter.json");
        assert!(moved.is_file() && !renamed.exists(), "{}", m.message);
        o.undo();
        assert!(
            renamed.is_file() && moved.is_file(),
            "the copy is back, the library keeps its file"
        );
        // Moving it again is refused: the library has that macro now.
        m.pick_macro(renamed.clone());
        m.apply_macro(&mut o, MacroChange::MoveTo(starter));
        assert!(m.message.contains("already") && renamed.is_file(), "{}", m.message);

        // A git source is refused: its next sync would drop the file.
        o.project.meta.libraries.push(LibrarySource {
            name: "web".into(),
            kind: "git".into(),
            location: "https://example.com/lib.git".into(),
            reference: None,
        });
        m.pick_macro(renamed.clone());
        m.apply_macro(&mut o, MacroChange::MoveTo("web".into()));
        assert!(m.message.contains("git source") && renamed.is_file(), "{}", m.message);

        // A shared session changes nothing.
        m.shared = true;
        m.apply_macro(&mut o, MacroChange::Delete);
        assert_eq!(m.message, SHARED_NOTE);
        assert!(renamed.is_file());
        Ok(())
    }

    #[test]
    fn symbols_are_grouped_by_category_and_searched() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let mut m = LibraryManager::for_project(&o);
        let rows = m.rows(&o).to_vec();
        // The project's copy comes first, the starter library's symbol of the same id is
        // listed as not used.
        let coil: Vec<&SymbolRow> = rows.iter().filter(|r| r.id == "wc.coil").collect();
        assert_eq!(coil.len(), 2, "{coil:?}");
        assert_eq!(coil[0].origin, Origin::Project);
        assert_eq!(coil[0].hidden_by, None);
        assert_eq!(coil[1].origin, Origin::Source("starter".into()));
        assert!(coil[1].hidden_by.is_some());
        let groups = grouped(&rows, "");
        let cats: Vec<&str> = groups.iter().map(|(c, _)| c.as_str()).collect();
        let mut sorted = cats.clone();
        sorted.sort_by_key(|c| c.to_lowercase());
        assert_eq!(cats, sorted);
        assert!(groups.len() > 1, "{cats:?}");
        let coil_cat = &coil[0].category;
        let found = grouped(&rows, "wc.coil");
        assert!(
            found
                .iter()
                .all(|(_, list)| list.iter().all(|r| r.id.contains("wc.coil")))
        );
        assert!(found.iter().any(|(c, _)| c == coil_cat || coil_cat.is_empty()));
        assert!(grouped(&rows, "no-such-symbol-anywhere").is_empty());

        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        m.tab = Tab::Symbols;
        m.query = "wc.coil".into();
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t == READ_ONLY_NOTE), "{shown:?}");
        assert!(
            shown
                .iter()
                .any(|t| t.starts_with("wc.coil") && t.contains("[project copy]")),
            "{shown:?}"
        );
        Ok(())
    }

    #[test]
    fn a_symbol_category_is_picked_from_the_listed_categories() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::Symbols;
        m.query = "wc.coil".into();
        m.pick((Origin::Project, "wc.coil".into()));
        // The texts a frame paints, with where each one is, after `events`.
        let mut syncs = Syncs::default();
        let mut frame = |m: &mut LibraryManager, o: &mut Open, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    m.show(ctx, o, &mut syncs);
                },
            )
            .shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.rect.center().to_vec2())),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        let click = |pos: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let find = |texts: &[(String, egui::Pos2)], want: &str| texts.iter().find(|(t, _)| t == want).map(|(_, p)| *p);

        // With no categories listed, the field has no ▾.
        // A few frames, so the window and its grid columns have their sizes.
        for _ in 0..4 {
            let _ = frame(&mut m, &mut o, Vec::new());
        }
        let texts = frame(&mut m, &mut o, Vec::new());
        assert!(find(&texts, "Set category").is_some(), "{texts:?}");
        assert!(find(&texts, "▾").is_none(), "{texts:?}");

        add_category(&mut o, "Relays")?;
        add_category(&mut o, "Motors/AC motors")?;
        // A few frames, so the window and its grid columns have their sizes.
        for _ in 0..4 {
            let _ = frame(&mut m, &mut o, Vec::new());
        }
        let texts = frame(&mut m, &mut o, Vec::new());
        let arrow = find(&texts, "▾").ok_or_else(|| format!("a ▾ by the category: {texts:?}"))?;
        let _ = frame(&mut m, &mut o, click(arrow));
        let mut texts = frame(&mut m, &mut o, Vec::new());
        if find(&texts, "Relays").is_none() {
            texts = frame(&mut m, &mut o, Vec::new());
        }
        // Both listed categories, as full paths; "Motors" above is not listed itself.
        assert!(find(&texts, "Relays").is_some(), "{texts:?}");
        assert!(find(&texts, "Motors").is_none(), "{texts:?}");
        let item = find(&texts, "Motors/AC motors").ok_or_else(|| format!("the menu lists the paths: {texts:?}"))?;
        let steps = o.undo_steps();
        let _ = frame(&mut m, &mut o, click(item));
        assert_eq!(m.category, "Motors/AC motors");
        assert_eq!(o.undo_steps(), steps, "picking only fills the field");

        // Set category files the copy under it, as one undo step.
        // A few frames, so the window and its grid columns have their sizes.
        for _ in 0..4 {
            let _ = frame(&mut m, &mut o, Vec::new());
        }
        let texts = frame(&mut m, &mut o, Vec::new());
        let set = find(&texts, "Set category").ok_or_else(|| format!("Set category: {texts:?}"))?;
        let _ = frame(&mut m, &mut o, click(set));
        assert_eq!(
            o.symbols.get("wc.coil").map(|s| s.category.as_str()),
            Some("Motors/AC motors"),
            "{}",
            m.message
        );
        assert_eq!(o.undo_steps(), steps + 1);
        Ok(())
    }

    #[test]
    fn a_project_copy_is_renamed_recategorised_and_deleted_as_undo_steps_and_a_library_symbol_is_not()
    -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let placed = o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let mut m = LibraryManager::for_project(&o);
        let at = |o: &Open| -> Option<String> {
            o.project.pages[1]
                .symbols
                .iter()
                .find(|s| s.id == placed)
                .map(|s| s.symbol.clone())
        };
        // A library source's symbol is not changed from here.
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.contact.no", Change::Rename);
        assert!(m.message.contains("no copy"), "{}", m.message);

        // A copy is renamed; the placed symbol follows, and the lock pins the new id.
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert_eq!(m.message, "Renamed wc.coil to my.coil.");
        assert_eq!(at(&o).as_deref(), Some("my.coil"));
        assert!(o.project.lock.symbols.contains_key("my.coil"));
        assert!(!o.project.lock.symbols.contains_key("wc.coil"));
        let file = wc_core::store::read_vendored_symbol(&o.dir, "my.coil").map_err(|e| e.to_string())?;
        assert_eq!(file.id, "my.coil");
        // An id a library has is refused.
        m.rename = "wc.contact.no".into();
        m.apply(&mut o, "my.coil", Change::Rename);
        assert!(m.message.contains("pick another id"), "{}", m.message);

        m.category = "My relays".into();
        m.apply(&mut o, "my.coil", Change::Category);
        assert_eq!(o.symbols.get("my.coil").map(|s| s.category.as_str()), Some("My relays"));
        assert_eq!(
            o.project.lock.symbols.get("my.coil").map(|e| e.hash.clone()),
            o.symbols.get("my.coil").map(|s| s.hash())
        );

        // Used on page 2: not deleted, and the page is named.
        m.apply(&mut o, "my.coil", Change::Delete);
        assert!(m.message.contains("used on page 2"), "{}", m.message);
        assert!(o.project.lock.symbols.contains_key("my.coil"));

        // Undo takes back the category, then the rename.
        o.undo();
        assert_ne!(o.symbols.get("my.coil").map(|s| s.category.as_str()), Some("My relays"));
        o.undo();
        assert_eq!(at(&o).as_deref(), Some("wc.coil"));
        assert!(o.project.lock.symbols.contains_key("wc.coil"));
        let back = wc_core::store::read_vendored_symbol(&o.dir, "wc.coil").map_err(|e| e.to_string())?;
        assert_eq!(back.id, "wc.coil");
        o.redo();
        assert_eq!(at(&o).as_deref(), Some("my.coil"));

        // Unused, the copy is deleted; Undo brings its file back.
        o.delete_page(1)?;
        assert!(!o.project.used_symbols().contains("my.coil"));
        m.apply(&mut o, "my.coil", Change::Delete);
        assert!(m.message.starts_with("Deleted"), "{}", m.message);
        assert!(!o.project.lock.symbols.contains_key("my.coil"));
        o.undo();
        assert!(o.project.lock.symbols.contains_key("my.coil"));
        assert!(wc_core::store::read_vendored_symbol(&o.dir, "my.coil").is_ok());
        // The file goes with the save that no longer pins it.
        o.redo();
        assert!(
            wc_core::store::read_vendored_symbol(&o.dir, "my.coil").is_ok(),
            "kept until saved"
        );
        o.save()?;
        assert!(wc_core::store::read_vendored_symbol(&o.dir, "my.coil").is_err());
        assert!(wc_core::store::read_vendored_symbol(&o.dir, "wc.coil").is_err());
        whole_on_disk(&o.dir)
    }

    /// The project as saved on disk opens whole: every symbol its lock pins has its file in the
    /// pinned version, and every placed symbol is pinned.
    fn whole_on_disk(dir: &std::path::Path) -> Result<(), String> {
        let saved = wc_core::store::load(dir).map_err(|e| e.to_string())?;
        for (id, pin) in &saved.lock.symbols {
            let file = wc_core::store::read_vendored_symbol(dir, id).map_err(|e| format!("symbol {id}: {e}"))?;
            if file.hash() != pin.hash || file.id != *id {
                return Err(format!("symbol {id}: the file is not the pinned version"));
            }
        }
        for page in &saved.pages {
            for s in &page.symbols {
                if !saved.lock.symbols.contains_key(&s.symbol) {
                    return Err(format!("page {} places {}, which is not pinned", page.number, s.symbol));
                }
            }
        }
        let back = Open::load(dir)?;
        for page in &back.project.pages {
            for s in &page.symbols {
                if !back.symbols.contains_key(&s.symbol) {
                    return Err(format!("page {} places {}, which does not load", page.number, s.symbol));
                }
            }
        }
        Ok(())
    }

    /// The file names in the project's vendored symbol folder, as stored.
    fn symbol_file_names(dir: &std::path::Path) -> Result<Vec<String>, String> {
        let path = wc_core::store::vendor_path(dir, ItemKind::Symbol, "x").map_err(|e| e.to_string())?;
        let Some(folder) = path.parent() else {
            unreachable!("a vendored file lies in a folder")
        };
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }

    #[test]
    fn a_rename_that_only_changes_letter_case_is_refused_and_nothing_on_disk_changes() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save()?;
        let lock = o.project.lock.symbols.clone();
        let files = symbol_file_names(&o.dir)?;
        assert!(files.iter().any(|f| f == "wc.coil.json"), "{files:?}");
        let mut m = LibraryManager::for_project(&o);
        m.rename = "WC.Coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert!(m.message.contains("only in letter case"), "{}", m.message);
        assert_eq!(o.project.lock.symbols, lock);
        assert!(o.symbols.contains_key("wc.coil"));
        o.save()?;
        assert_eq!(symbol_file_names(&o.dir)?, files);
        whole_on_disk(&o.dir)
    }

    #[test]
    fn a_rename_or_delete_left_without_saving_keeps_every_pinned_symbol_file() -> Result<(), String> {
        // Rename, then Don't save: the project as last saved still opens with its symbols.
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save()?;
        let mut m = LibraryManager::for_project(&o);
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert_eq!(m.message, "Renamed wc.coil to my.coil.");
        let dir = o.dir.clone();
        drop(o);
        whole_on_disk(&dir)?;
        let o = Open::load(&dir)?;
        assert!(o.project.pages[1].symbols.iter().any(|s| s.symbol == "wc.coil"));

        // Delete an unused pinned copy, then Don't save: still there for the saved lock.
        let (_tmp2, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.delete_page(1)?;
        o.save()?;
        assert!(o.project.lock.symbols.contains_key("wc.coil"));
        let mut m = LibraryManager::for_project(&o);
        m.apply(&mut o, "wc.coil", Change::Delete);
        assert!(m.message.starts_with("Deleted"), "{}", m.message);
        let dir = o.dir.clone();
        drop(o);
        whole_on_disk(&dir)?;
        let saved = wc_core::store::load(&dir).map_err(|e| e.to_string())?;
        assert!(saved.lock.symbols.contains_key("wc.coil"));
        Ok(())
    }

    #[test]
    fn a_new_category_reaches_the_symbol_file_only_with_the_save() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save()?;
        let read =
            |dir: &std::path::Path| wc_core::store::read_vendored_symbol(dir, "wc.coil").map_err(|e| e.to_string());
        let before = read(&o.dir)?;
        let mut m = LibraryManager::for_project(&o);
        m.category = "My relays".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        assert_eq!(o.symbols.get("wc.coil").map(|s| s.category.as_str()), Some("My relays"));
        // Not saved yet: the file is still the version the saved lock pins.
        assert_eq!(read(&o.dir)?, before);
        whole_on_disk(&o.dir)?;
        // Saved: the file and the lock both have the new version.
        o.save()?;
        let after = read(&o.dir)?;
        assert_eq!(after.category, "My relays");
        assert_eq!(
            o.project.lock.symbols.get("wc.coil").map(|e| e.hash.clone()),
            Some(after.hash())
        );
        whole_on_disk(&o.dir)?;

        // Another category, then Don't save: the project as last saved opens whole.
        m.category = "Other".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        let dir = o.dir.clone();
        drop(o);
        assert_eq!(read(&dir)?, after);
        whole_on_disk(&dir)
    }

    #[test]
    fn an_undone_saved_category_left_without_saving_keeps_the_saved_symbol_file() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save()?;
        let read =
            |dir: &std::path::Path| wc_core::store::read_vendored_symbol(dir, "wc.coil").map_err(|e| e.to_string());
        let before = read(&o.dir)?;
        let mut m = LibraryManager::for_project(&o);
        m.category = "My relays".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        o.save()?;
        let after = read(&o.dir)?;
        assert_eq!(after.category, "My relays");
        // Set category, Save, Undo: the old version is back in the project, not yet on disk.
        assert!(o.undo(), "{:?}", o.take_undo_error());
        assert_eq!(o.symbols.get("wc.coil"), Some(&before));
        // Don't save: the file is the version the saved lock pins.
        let dir = o.dir.clone();
        drop(o);
        assert_eq!(read(&dir)?, after);
        whole_on_disk(&dir)?;
        // Saved after the Undo instead: the old version reaches the file with the lock.
        let mut o = Open::load(&dir)?;
        m.category = "Other".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        o.save()?;
        assert!(o.undo(), "{:?}", o.take_undo_error());
        o.save()?;
        assert_eq!(read(&dir)?, after);
        whole_on_disk(&dir)
    }

    #[test]
    fn a_redone_category_left_without_saving_keeps_the_saved_symbol_file() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save()?;
        let read =
            |dir: &std::path::Path| wc_core::store::read_vendored_symbol(dir, "wc.coil").map_err(|e| e.to_string());
        let before = read(&o.dir)?;
        let mut m = LibraryManager::for_project(&o);
        m.category = "My relays".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        // Set category, Undo, Redo: the new version is in the project, not yet on disk.
        assert!(o.undo(), "{:?}", o.take_undo_error());
        assert!(o.redo(), "{:?}", o.take_undo_error());
        assert_eq!(o.symbols.get("wc.coil").map(|s| s.category.as_str()), Some("My relays"));
        assert_eq!(read(&o.dir)?, before);
        // Saved, the new version reaches the file with the lock.
        o.save()?;
        assert_eq!(read(&o.dir)?.category, "My relays");
        whole_on_disk(&o.dir)?;
        // Another category, Undo, Redo, Don't save: the file is the version the saved lock pins.
        let saved = read(&o.dir)?;
        m.category = "Other".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        assert!(o.undo(), "{:?}", o.take_undo_error());
        assert!(o.redo(), "{:?}", o.take_undo_error());
        let dir = o.dir.clone();
        drop(o);
        assert_eq!(read(&dir)?, saved);
        whole_on_disk(&dir)
    }

    #[test]
    fn a_copy_a_library_sources_part_names_is_not_renamed_while_no_source_has_the_symbol() -> Result<(), String> {
        let (tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let mut m = LibraryManager::for_project(&o);
        // my.coil is only the project's: no library source has a symbol with that id.
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert_eq!(m.message, "Renamed wc.coil to my.coil.");
        // A library source's part names it.
        let lib = wc_library::Library::open(&o.dir, &o.project).map_err(|e| e.to_string())?;
        let Some(any) = lib.index(ItemKind::Part).keys().next().cloned() else {
            unreachable!("the starter library has parts")
        };
        let (mut part, _) = lib.part(&any).map_err(|e| e.to_string())?;
        part.id = "shop.relay".into();
        part.symbol = Some("my.coil".into());
        let shop = tmp.path().join("shop");
        std::fs::create_dir_all(shop.join("symbols")).map_err(|e| e.to_string())?;
        wc_library::write_part(&shop, &part).map_err(|e| e.to_string())?;
        m.new_name = "shop".into();
        m.new_location = "../shop".into();
        m.add(&mut o);
        assert!(m.message.starts_with("Added shop"), "{}", m.message);

        m.rename = "your.coil".into();
        m.apply(&mut o, "my.coil", Change::Rename);
        assert!(
            m.message.contains("part shop.relay of library shop names it"),
            "{}",
            m.message
        );
        assert!(o.project.lock.symbols.contains_key("my.coil"));
        assert!(!o.project.lock.symbols.contains_key("your.coil"));
        Ok(())
    }

    #[test]
    fn a_second_sync_of_a_source_is_refused_while_one_runs() -> Result<(), String> {
        let mut syncs = Syncs::default();
        let (go, wait) = mpsc::channel::<()>();
        let dir = PathBuf::from("project");
        syncs.start_with("shop", dir.clone(), move || {
            let _ = wait.recv();
            Ok("shop: updated".into())
        })?;
        assert!(syncs.running("shop"));
        // The same source (in any letter case, as its cache folder) does not start again.
        let again = syncs.start_with("SHOP", dir.clone(), || Ok(String::new()));
        assert!(again.is_err_and(|e| e.contains("syncing already")));
        assert!(syncs.poll().is_empty());
        let _ = go.send(());
        let mut done = Vec::new();
        for _ in 0..500 {
            done = syncs.poll();
            if !done.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            done,
            [SyncDone {
                dir,
                message: "Synced: shop: updated".into(),
                ok: true
            }]
        );
        assert!(!syncs.running("shop"));
        Ok(())
    }

    #[test]
    fn a_copy_a_project_macro_names_is_not_renamed_or_deleted() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        o.save_page_macro(1, "Coil", "")?;
        o.delete_page(1)?;
        let mut m = LibraryManager::for_project(&o);
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert!(m.message.contains("macro coil names it"), "{}", m.message);
        m.apply(&mut o, "wc.coil", Change::Delete);
        assert!(m.message.contains("not deleted: macro coil"), "{}", m.message);
        assert!(o.project.lock.symbols.contains_key("wc.coil"));
        assert!(wc_core::store::read_vendored_symbol(&o.dir, "wc.coil").is_ok());
        Ok(())
    }

    #[test]
    fn nothing_is_changed_in_a_shared_session_and_a_source_needs_a_location() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let mut m = LibraryManager::for_project(&o);
        let steps = o.undo_steps();
        m.new_name = "shop".into();
        m.add(&mut o);
        assert!(m.message.contains("no location"), "{}", m.message);
        m.shared = true;
        m.new_location = "../shop".into();
        m.add(&mut o);
        assert_eq!(m.message, SHARED_NOTE);
        m.rename = "my.coil".into();
        m.apply(&mut o, "wc.coil", Change::Rename);
        assert_eq!(m.message, SHARED_NOTE);
        assert_eq!(names(&o), ["starter"]);
        assert!(o.project.lock.symbols.contains_key("wc.coil"));
        assert_eq!(o.undo_steps(), steps);
        Ok(())
    }

    #[test]
    fn a_symbol_opens_in_the_symbol_editor_from_its_source_or_the_project_copy() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let mut m = LibraryManager::for_project(&o);
        let Outcome::Edit { id, source, .. } = m.edit(&o, &Origin::Source("starter".into()), "wc.contact.no") else {
            unreachable!("{}", m.message)
        };
        assert_eq!((id.as_str(), source.as_str()), ("wc.contact.no", "starter"));
        let Outcome::Edit { symbol, source, .. } = m.edit(&o, &Origin::Project, "wc.coil") else {
            unreachable!("{}", m.message)
        };
        assert_eq!((symbol.id.as_str(), source.as_str()), ("wc.coil", "starter"));
        assert!(matches!(m.edit(&o, &Origin::Project, "nothing"), Outcome::None));
        assert!(m.message.contains("could not be opened"), "{}", m.message);
        Ok(())
    }

    const CONTACTOR: &str = "example.ex-ct-9-24dc";

    #[test]
    fn parts_are_grouped_by_maker_and_category_and_searched() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        let rows = m.part_rows(&o).to_vec();
        let Some(ct) = rows.iter().find(|r| r.part.id == CONTACTOR) else {
            unreachable!("the starter library has {CONTACTOR}: {rows:?}")
        };
        assert_eq!(ct.origin, Origin::Source("starter".into()));
        // No Category property: the category of the symbol it is drawn with.
        let coil = m
            .rows(&o)
            .iter()
            .find(|r| r.id == "wc.coil")
            .map(|r| r.category.clone());
        assert_eq!(Some(ct.category.clone()), coil);
        let by_maker = grouped_parts(&rows, "", PartGroup::Maker);
        assert!(
            by_maker
                .iter()
                .any(|(g, list)| g == "Example" && list.iter().any(|r| r.part.id == CONTACTOR))
        );
        let by_cat = grouped_parts(&rows, "", PartGroup::Category);
        let cats: Vec<&str> = by_cat.iter().map(|(c, _)| c.as_str()).collect();
        let mut sorted = cats.clone();
        sorted.sort_by_key(|c| c.to_lowercase());
        assert_eq!(cats, sorted);
        // Search finds a property's value, the order number and the maker.
        for q in ["24 v dc", "EX-CT-9", "example contactor"] {
            let found = grouped_parts(&rows, q, PartGroup::Maker);
            assert!(
                found.iter().any(|(_, l)| l.iter().any(|r| r.part.id == CONTACTOR)),
                "{q}"
            );
        }
        assert!(grouped_parts(&rows, "no-such-part-anywhere", PartGroup::Maker).is_empty());

        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        m.tab = Tab::Parts;
        m.part_query = "EX-CT-9-24DC".into();
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t == PARTS_READ_ONLY_NOTE), "{shown:?}");
        assert!(
            shown
                .iter()
                .any(|t| t.starts_with("EX-CT-9-24DC") && t.contains("[library starter]")),
            "{shown:?}"
        );
        Ok(())
    }

    #[test]
    fn a_part_is_made_edited_and_deleted_in_the_project_as_undo_steps() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form = PartForm {
            manufacturer: "Acme".into(),
            order_number: "R-1".into(),
            description: "Relay".into(),
            symbol: "wc.coil".into(),
            properties: "Coil voltage = 24 V\n\nCategory = Relays\n".into(),
        };
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.starts_with("Made part acme.r-1"), "{}", m.message);
        let pin = o.project.lock.parts.get("acme.r-1").cloned();
        let Some(pin) = pin else { unreachable!("pinned") };
        assert_eq!(pin.source, crate::state::OWN_PART_SOURCE);
        assert!(
            wc_core::store::read_vendored_part(&o.dir, "acme.r-1").is_err(),
            "written by the next save"
        );
        let file = o.vendored_part("acme.r-1")?;
        assert_eq!(file.hash(), pin.hash);
        assert_eq!(file.properties.get("Coil voltage").map(String::as_str), Some("24 V"));
        assert_eq!(file.symbol.as_deref(), Some("wc.coil"));
        // Listed as the project's copy under its Category, and offered in the part picker.
        let rows = m.part_rows(&o).to_vec();
        assert!(
            rows.iter()
                .any(|r| r.part.id == "acme.r-1" && r.origin == Origin::Project && r.category == "Relays")
        );
        assert!(o.part_library.iter().any(|(id, _)| id == "acme.r-1"));

        // The same id in another letter case, a library's part, and no order number: refused.
        m.start_new_part();
        m.part_form.manufacturer = "ACME".into();
        m.part_form.order_number = "r-1".into();
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.contains("already has a part acme.r-1"), "{}", m.message);
        m.part_form.manufacturer = "Example".into();
        m.part_form.order_number = "EX-CT-9-24DC".into();
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.contains("Library starter has a part"), "{}", m.message);
        m.part_form.order_number.clear();
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.contains("needs a maker and an order number"), "{}", m.message);
        m.part_form.order_number = "X".into();
        m.part_form.properties = "no equals sign".into();
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.contains("Property line 1"), "{}", m.message);

        // Edited: the copy and the pin follow; Undo brings the old version back.
        m.pick_part((Origin::Project, "acme.r-1".into()));
        assert_eq!(m.part_form.description, "Relay");
        m.part_form.description = "Relay 24 V".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, "Saved part acme.r-1.");
        let file = o.vendored_part("acme.r-1")?;
        assert_eq!(file.description, "Relay 24 V");
        assert_eq!(
            o.project.lock.parts.get("acme.r-1").map(|e| e.hash.clone()),
            Some(file.hash())
        );
        o.undo();
        let file = o.vendored_part("acme.r-1")?;
        assert_eq!(file.description, "Relay");
        assert_eq!(
            o.project.lock.parts.get("acme.r-1").map(|e| e.hash.clone()),
            Some(file.hash())
        );
        o.redo();
        // The save writes the copy the lock pins.
        o.save()?;
        let file = wc_core::store::read_vendored_part(&o.dir, "acme.r-1").map_err(|e| e.to_string())?;
        assert_eq!(file.description, "Relay 24 V");
        assert_eq!(
            o.project.lock.parts.get("acme.r-1").map(|e| e.hash.clone()),
            Some(file.hash())
        );

        // Used by a device: not deleted, and the device is named.
        let k1 = wc_core::DeviceTag::parse("-K1").map_err(|e| e.to_string())?;
        o.set_device_part(&k1, Some("acme.r-1"))?;
        m.apply_part(&mut o, PartChange::Delete);
        assert!(m.message.contains("not deleted: it is used by -K1"), "{}", m.message);
        assert!(o.project.lock.parts.contains_key("acme.r-1"));
        o.set_device_part(&k1, None)?;

        // Unused: deleted; the file stays until the save, Undo brings the pin back.
        m.apply_part(&mut o, PartChange::Delete);
        assert!(m.message.starts_with("Deleted"), "{}", m.message);
        assert!(!o.project.lock.parts.contains_key("acme.r-1"));
        assert!(
            wc_core::store::read_vendored_part(&o.dir, "acme.r-1").is_ok(),
            "kept until saved"
        );
        o.undo();
        assert!(o.project.lock.parts.contains_key("acme.r-1"));
        o.redo();
        o.save()?;
        assert!(wc_core::store::read_vendored_part(&o.dir, "acme.r-1").is_err());
        // Undo after the save writes the copy back from the version kept.
        o.undo();
        let back = wc_core::store::read_vendored_part(&o.dir, "acme.r-1").map_err(|e| e.to_string())?;
        assert_eq!(
            o.project.lock.parts.get("acme.r-1").map(|e| e.hash.clone()),
            Some(back.hash())
        );
        assert_eq!(back.description, "Relay 24 V");
        Ok(())
    }

    #[test]
    fn an_undone_new_part_leaves_the_picker_and_its_file_goes_with_the_save() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form.manufacturer = "Acme".into();
        m.part_form.order_number = "R-2".into();
        m.apply_part(&mut o, PartChange::Create);
        o.save()?;
        assert!(o.part_library.iter().any(|(id, _)| id == "acme.r-2"));
        assert!(
            wc_core::store::read_vendored_part(&o.dir, "acme.r-2").is_ok(),
            "pinned: kept"
        );
        o.undo();
        assert!(!o.project.lock.parts.contains_key("acme.r-2"));
        assert!(
            !o.part_library.iter().any(|(id, _)| id == "acme.r-2"),
            "{:?}",
            o.part_library
        );
        o.save()?;
        assert!(wc_core::store::read_vendored_part(&o.dir, "acme.r-2").is_err());
        // Redo writes it back from the version kept.
        o.redo();
        assert!(wc_core::store::read_vendored_part(&o.dir, "acme.r-2").is_ok());
        assert!(o.part_library.iter().any(|(id, _)| id == "acme.r-2"));
        Ok(())
    }

    /// The part file and the lock as a project loaded from disk has them: the pin, and whether
    /// the file is the version it pins (what `lib take` checks before it takes a part again).
    fn saved_part(dir: &std::path::Path, id: &str) -> Result<(Option<String>, Option<wc_core::Part>), String> {
        let saved = crate::state::Open::load(dir)?;
        let pin = saved.project.lock.parts.get(id).map(|e| e.hash.clone());
        Ok((pin, wc_core::store::read_vendored_part(dir, id).ok()))
    }

    #[test]
    fn an_edited_part_left_without_saving_leaves_the_saved_copy_and_pin() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form.manufacturer = "Acme".into();
        m.part_form.order_number = "R-3".into();
        m.part_form.description = "Relay".into();
        m.apply_part(&mut o, PartChange::Create);
        o.save()?;
        m.pick_part((Origin::Project, "acme.r-3".into()));
        m.part_form.description = "Relay 24 V".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, "Saved part acme.r-3.");
        assert_eq!(o.vendored_part("acme.r-3")?.description, "Relay 24 V");
        // "Don't save": the window goes, the project is loaded again from disk.
        let dir = o.dir.clone();
        drop(o);
        let (pin, file) = saved_part(&dir, "acme.r-3")?;
        let Some(file) = file else {
            unreachable!("the saved copy stays")
        };
        assert_eq!(file.description, "Relay", "the edit thrown away stays away");
        assert_eq!(pin, Some(file.hash()), "no local change against the saved pin");
        // And a device can use it again: the copy is the version the lock pins.
        let mut again = crate::state::Open::load(&dir)?;
        let k1 = wc_core::DeviceTag::parse("-K1").map_err(|e| e.to_string())?;
        again.set_device_part(&k1, Some("acme.r-3"))?;
        Ok(())
    }

    #[test]
    fn an_undone_or_redone_part_edit_left_without_saving_keeps_the_saved_copy() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form.manufacturer = "Acme".into();
        m.part_form.order_number = "R-5".into();
        m.part_form.description = "Relay".into();
        m.apply_part(&mut o, PartChange::Create);
        o.save()?;
        let edit = |m: &mut LibraryManager, o: &mut Open, description: &str| {
            m.pick_part((Origin::Project, "acme.r-5".into()));
            m.part_form.description = description.into();
            m.apply_part(o, PartChange::Save);
        };
        // Edit, Save, Undo, Don't save: the file is the version the saved lock pins.
        edit(&mut m, &mut o, "Relay 24 V");
        o.save()?;
        assert!(o.undo(), "{:?}", o.take_undo_error());
        assert_eq!(o.vendored_part("acme.r-5")?.description, "Relay");
        let dir = o.dir.clone();
        drop(o);
        let (pin, file) = saved_part(&dir, "acme.r-5")?;
        let Some(file) = file else {
            unreachable!("the saved copy stays")
        };
        assert_eq!(file.description, "Relay 24 V");
        assert_eq!(pin, Some(file.hash()));

        // Edit, Undo, Redo, Don't save: the same.
        let mut o = Open::load(&dir)?;
        edit(&mut m, &mut o, "Relay 230 V");
        assert!(o.undo(), "{:?}", o.take_undo_error());
        assert!(o.redo(), "{:?}", o.take_undo_error());
        assert_eq!(o.vendored_part("acme.r-5")?.description, "Relay 230 V");
        drop(o);
        let (pin, file) = saved_part(&dir, "acme.r-5")?;
        let Some(file) = file else {
            unreachable!("the saved copy stays")
        };
        assert_eq!(file.description, "Relay 24 V");
        assert_eq!(pin, Some(file.hash()));
        Ok(())
    }

    #[test]
    fn a_new_part_left_without_saving_leaves_no_file() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form.manufacturer = "Acme".into();
        m.part_form.order_number = "R-4".into();
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.starts_with("Made part acme.r-4"), "{}", m.message);
        assert!(o.part_library.iter().any(|(id, _)| id == "acme.r-4"), "offered at once");
        let dir = o.dir.clone();
        drop(o);
        assert_eq!(saved_part(&dir, "acme.r-4")?, (None, None), "no pin and no file");
        Ok(())
    }

    #[test]
    fn the_form_says_whether_a_part_has_a_footprint_and_a_model() {
        let mut p = wc_core::Part::default();
        assert_eq!(drawings_line(&p), "Footprint drawing: none. 3D model: none.");
        p.model = Some(wc_core::part::ModelSize {
            width: 45.0,
            height: 85.0,
            depth: 80.0,
        });
        assert!(
            drawings_line(&p).contains("3D model: 45 x 85 x 80 mm"),
            "{}",
            drawings_line(&p)
        );
    }

    #[test]
    fn a_library_part_is_not_changed_and_nothing_changes_in_a_shared_session() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.part_rows(&o);
        m.pick_part((Origin::Source("starter".into()), CONTACTOR.into()));
        assert_eq!(m.part_form.order_number, "EX-CT-9-24DC");
        let steps = o.undo_steps();
        m.part_form.description = "changed".into();
        m.apply_part(&mut o, PartChange::Save);
        assert!(m.message.contains("no copy of it"), "{}", m.message);
        m.apply_part(&mut o, PartChange::Delete);
        assert!(m.message.contains("no copy of it"), "{}", m.message);
        // Nor through the project: it has no copy of it.
        assert!(o.edit_part_copy(CONTACTOR, &wc_core::Part::default()).is_err());
        // The panel layout's attach is asked for, for any part.
        let Outcome::Attach(kind, id) = m.attach(crate::panels::Attach::Footprint, CONTACTOR) else {
            unreachable!("attach asked for")
        };
        assert_eq!((kind, id.as_str()), (crate::panels::Attach::Footprint, CONTACTOR));

        m.shared = true;
        m.start_new_part();
        m.part_form.manufacturer = "Acme".into();
        m.part_form.order_number = "R-1".into();
        m.apply_part(&mut o, PartChange::Create);
        assert_eq!(m.message, SHARED_NOTE);
        assert!(matches!(
            m.attach(crate::panels::Attach::Model, CONTACTOR),
            Outcome::None
        ));
        assert!(o.project.lock.parts.is_empty());
        assert_eq!(o.undo_steps(), steps);
        let lib = wc_library::Library::open(&o.dir, &o.project).map_err(|e| e.to_string())?;
        assert_ne!(
            lib.part(CONTACTOR).map(|(p, _)| p.description).ok().as_deref(),
            Some("changed")
        );
        Ok(())
    }

    /// The Wire terminations tab lists the project's termination types and those only wire ends
    /// use; Add, Rename (on every wire end too) and Remove are each one undo step, kept in
    /// project.toml, and refused in a shared session (#2035).
    #[test]
    fn termination_types_are_listed_added_renamed_and_removed_as_undo_steps() -> Result<(), String> {
        use wc_core::project::{Endpoint, Wire};
        let (_tmp, mut o) = crate::state::tests::project();
        let at = |x| Endpoint::Point {
            at: wc_core::Point::new(x, 0.0),
        };
        o.project.pages[0].wires.push(Wire {
            id: "wt".into(),
            from: at(0.0),
            to: at(10.0),
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: wc_core::WireSpec {
                from_end: Some("ring lug M5".into()),
                ..Default::default()
            },
        });
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::Terminations;
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(
            shown.iter().any(|t| t == "ring lug M5  (1 wire end)  not listed"),
            "{shown:?}"
        );
        let steps = o.undo_steps();
        m.termination_name = "ferrule 1.5 mm²".into();
        m.add_termination(&mut o);
        assert_eq!(o.project.meta.terminations, ["ferrule 1.5 mm²"], "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1);
        m.add_termination(&mut o);
        assert!(m.message.contains("listed already"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1, "a refused add is no undo step");

        m.picked_termination = Some("ring lug M5".into());
        m.termination_name = "ring lug M6".into();
        m.rename_termination(&mut o);
        assert_eq!(m.message, "Renamed ring lug M5 to ring lug M6 (1 wire end).");
        let end = |o: &Open| o.project.pages[0].wires.last().and_then(|w| w.spec.from_end.clone());
        assert_eq!(end(&o).as_deref(), Some("ring lug M6"));

        // A pick taken back by Undo is not renamed again as if it were there.
        m.termination_name = "ferrule 2.5 mm²".into();
        m.add_termination(&mut o);
        m.picked_termination = Some("ferrule 2.5 mm²".into());
        m.termination_name = "ferrule 4 mm²".into();
        m.rename_termination(&mut o);
        assert_eq!(m.message, "Renamed ferrule 2.5 mm² to ferrule 4 mm² (0 wire ends).");
        o.undo();
        o.undo();
        assert_eq!(o.project.meta.terminations, ["ferrule 1.5 mm²"]);
        let steps = o.undo_steps();
        m.termination_name = "ferrule 6 mm²".into();
        m.rename_termination(&mut o);
        assert!(m.message.contains("no longer used or listed"), "{}", m.message);
        assert_eq!(m.picked_termination, None);
        assert_eq!(o.undo_steps(), steps);

        m.picked_termination = Some("ferrule 1.5 mm²".into());
        m.remove_termination(&mut o);
        assert!(o.project.meta.terminations.is_empty(), "{}", m.message);
        o.undo();
        assert_eq!(o.project.meta.terminations, ["ferrule 1.5 mm²"]);
        o.undo();
        assert_eq!(end(&o).as_deref(), Some("ring lug M5"), "the rename is one step");
        o.save()?;
        let saved = wc_core::store::load(&o.dir).map_err(|e| e.to_string())?;
        assert_eq!(saved.meta.terminations, ["ferrule 1.5 mm²"]);

        m.shared = true;
        m.termination_name = "ring lug M8".into();
        m.add_termination(&mut o);
        assert_eq!(m.message, SHARED_NOTE);
        assert_eq!(o.project.meta.terminations, ["ferrule 1.5 mm²"]);
        Ok(())
    }

    /// The Terminal types tab lists the project's terminal types and those only terminals
    /// have; Add, Rename (on every terminal too) and Remove are each one undo step, kept in
    /// project.toml, and refused in a shared session (#2035).
    #[test]
    fn terminal_types_are_listed_added_renamed_and_removed_as_undo_steps() -> Result<(), String> {
        use wc_core::terminal_type::PROPERTY;
        let (_tmp, mut o) = crate::state::tests::project();
        let x1 = wc_core::DeviceTag::parse("-X1.1").map_err(|e| e.to_string())?;
        o.project
            .devices
            .entry(x1.clone())
            .or_default()
            .properties
            .insert(PROPERTY.into(), "feed-through".into());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::TerminalTypes;
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(
            shown.iter().any(|t| t == "feed-through  (1 terminal)  not listed"),
            "{shown:?}"
        );
        let steps = o.undo_steps();
        m.terminal_type_name = "PE".into();
        m.add_terminal_type(&mut o);
        assert_eq!(o.project.meta.terminal_types, ["PE"], "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1);
        m.add_terminal_type(&mut o);
        assert!(m.message.contains("listed already"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1, "a refused add is no undo step");

        m.picked_terminal_type = Some("feed-through".into());
        m.terminal_type_name = "feed-through 2.5 mm²".into();
        m.rename_terminal_type(&mut o);
        assert_eq!(m.message, "Renamed feed-through to feed-through 2.5 mm² (1 terminal).");
        let ty = |o: &Open| {
            o.project
                .devices
                .get(&x1)
                .and_then(|d| d.properties.get(PROPERTY))
                .cloned()
        };
        assert_eq!(ty(&o).as_deref(), Some("feed-through 2.5 mm²"));

        // A pick taken back by Undo is not renamed again as if it were there.
        m.terminal_type_name = "fuse".into();
        m.add_terminal_type(&mut o);
        o.undo();
        let steps = o.undo_steps();
        m.picked_terminal_type = Some("fuse".into());
        m.terminal_type_name = "fuse 5x20".into();
        m.rename_terminal_type(&mut o);
        assert!(m.message.contains("no longer used or listed"), "{}", m.message);
        assert_eq!(m.picked_terminal_type, None);
        assert_eq!(o.undo_steps(), steps);

        m.picked_terminal_type = Some("pe".into());
        m.remove_terminal_type(&mut o);
        assert!(o.project.meta.terminal_types.is_empty(), "{}", m.message);
        o.undo();
        assert_eq!(o.project.meta.terminal_types, ["PE"]);
        o.undo();
        assert_eq!(ty(&o).as_deref(), Some("feed-through"), "the rename is one step");
        o.save()?;
        let saved = wc_core::store::load(&o.dir).map_err(|e| e.to_string())?;
        assert_eq!(saved.meta.terminal_types, ["PE"]);

        m.shared = true;
        m.terminal_type_name = "disconnect".into();
        m.add_terminal_type(&mut o);
        assert_eq!(m.message, SHARED_NOTE);
        assert_eq!(o.project.meta.terminal_types, ["PE"]);
        Ok(())
    }

    /// The Title blocks tab saves the page template in use under a name, puts a saved one in
    /// use, updates, renames and deletes them, each one undo step, kept in project.toml, and
    /// refused in a shared session (#2035).
    #[test]
    fn title_blocks_are_saved_used_renamed_and_deleted_as_undo_steps() -> Result<(), String> {
        use wc_core::template::PageTemplate;
        let (_tmp, mut o) = crate::state::tests::project();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::TitleBlocks;
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(
            shown.iter().any(|t| t.starts_with("No saved title blocks yet")),
            "{shown:?}"
        );
        let standard = o.project.meta.template.clone();
        let steps = o.undo_steps();
        m.title_block_name = "Standard".into();
        m.save_title_block(&mut o);
        assert_eq!(m.message, "Saved the page template in use as Standard.");
        assert_eq!(o.undo_steps(), steps + 1);
        m.save_title_block(&mut o);
        assert!(m.message.contains("saved already"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1, "a refused save is no undo step");
        let shown = texts(&ctx, &mut m, &mut o);
        let boxes = standard.boxes.len();
        let row = format!("Standard  ({} columns, {boxes} boxes)  in use", standard.columns);
        assert!(shown.contains(&row), "{shown:?}");

        let wide = PageTemplate {
            columns: 8,
            ..standard.clone()
        };
        o.checkpoint();
        o.project.meta.template = wide.clone();
        m.title_block_name = "Eight columns".into();
        m.save_title_block(&mut o);
        m.picked_title_block = Some("standard".into());
        m.use_title_block(&mut o);
        assert_eq!(m.message, "Every page is drawn with standard now.");
        assert_eq!(o.project.meta.template, standard);
        o.undo();
        assert_eq!(o.project.meta.template, wide, "using one is one undo step");

        m.picked_title_block = Some("Standard".into());
        m.title_block_name = "Plain".into();
        m.rename_title_block(&mut o);
        assert_eq!(m.message, "Renamed Standard to Plain.");
        m.update_title_block(&mut o);
        assert_eq!(o.project.meta.saved_title_blocks[0].template, wide);
        o.undo();
        assert_eq!(o.project.meta.saved_title_blocks[0].template, standard);

        m.picked_title_block = Some("Eight columns".into());
        m.remove_title_block(&mut o);
        assert_eq!(o.project.meta.saved_title_blocks.len(), 1, "{}", m.message);
        assert_eq!(o.project.meta.template, wide, "deleting keeps the template in use");

        // A pick that is gone (deleted, or taken back by Undo) is not used as if it were there.
        let steps = o.undo_steps();
        m.picked_title_block = Some("Eight columns".into());
        m.use_title_block(&mut o);
        assert_eq!(m.message, "Not used: Eight columns is no longer saved.");
        assert_eq!(m.picked_title_block, None);
        assert_eq!(o.undo_steps(), steps);

        o.save()?;
        let saved = wc_core::store::load(&o.dir).map_err(|e| e.to_string())?;
        assert_eq!(saved.meta.saved_title_blocks, o.project.meta.saved_title_blocks);
        assert_eq!(saved.meta.saved_title_blocks.len(), 1);

        // Undo taking back the picked one drops the pick with a message when the tab is drawn.
        m.title_block_name = "Undone".into();
        m.save_title_block(&mut o);
        assert_eq!(m.picked_title_block.as_deref(), Some("Undone"));
        o.undo();
        texts(&ctx, &mut m, &mut o);
        assert_eq!(m.picked_title_block, None);
        assert_eq!(m.message, "Undone is no longer saved: pick another title block.");

        // In a shared session every action is refused and changes nothing, with a valid pick and
        // name that would change the project otherwise.
        let saved = o.project.meta.saved_title_blocks.clone();
        let name = saved[0].name.clone();
        // The picked one differs from the template in use, so Use and Update would change it.
        assert_eq!(saved[0].template, standard);
        assert_eq!(o.project.meta.template, wide);
        let template = o.project.meta.template.clone();
        let steps = o.undo_steps();
        m.shared = true;
        type Action = fn(&mut LibraryManager, &mut Open);
        let actions: [(&str, Action); 5] = [
            ("save", LibraryManager::save_title_block),
            ("use", LibraryManager::use_title_block),
            ("update", LibraryManager::update_title_block),
            ("rename", LibraryManager::rename_title_block),
            ("delete", LibraryManager::remove_title_block),
        ];
        for (what, act) in actions {
            m.picked_title_block = Some(name.clone());
            m.title_block_name = "Shared".into();
            m.message.clear();
            act(&mut m, &mut o);
            assert_eq!(m.message, SHARED_NOTE, "{what}");
            assert_eq!(o.project.meta.saved_title_blocks, saved, "{what}");
            assert_eq!(o.project.meta.template, template, "{what}");
            assert_eq!(o.undo_steps(), steps, "{what}");
        }
        Ok(())
    }

    /// Each saved title block's row says how many pages are drawn with it as their own (their
    /// numbers on hover), and deleting one that pages use says they go back to the project's
    /// template (#2174).
    #[test]
    fn title_block_rows_count_the_pages_drawn_with_them() {
        let (_tmp, mut o) = crate::state::tests::project();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::TitleBlocks;
        m.title_block_name = "Wide".into();
        m.save_title_block(&mut o);
        m.title_block_name = "Spare".into();
        m.save_title_block(&mut o);
        let numbers: Vec<String> = o.project.pages.iter().map(|p| p.number.clone()).collect();
        assert!(numbers.len() >= 2, "{numbers:?}");
        for page in &mut o.project.pages {
            page.template = Some("wide".into());
        }
        let t = o.project.meta.template.clone();
        let boxes = t.boxes.len();
        let shown = texts(&ctx, &mut m, &mut o);
        let wide = format!(
            "Wide  ({} columns, {boxes} boxes)  in use  {} pages",
            t.columns,
            numbers.len()
        );
        assert!(shown.contains(&wide), "{shown:?}");
        let spare = format!("Spare  ({} columns, {boxes} boxes)  in use", t.columns);
        assert!(shown.contains(&spare), "a block no page names has no count: {shown:?}");
        assert_eq!(pages_count(&numbers[..1]).as_deref(), Some("1 page"));
        assert_eq!(pages_count(&[]), None);

        m.picked_title_block = Some("Spare".into());
        m.remove_title_block(&mut o);
        assert_eq!(m.message, "Deleted Spare; the page template in use stays.");
        o.project.pages[1].template = None;
        m.picked_title_block = Some("Wide".into());
        m.remove_title_block(&mut o);
        assert_eq!(
            m.message,
            format!(
                "Deleted Wide; the page template in use stays, and page {} goes back to it.",
                numbers[0]
            )
        );
        for page in &mut o.project.pages {
            page.template = Some("Gone".into());
        }
        m.title_block_name = "Gone".into();
        m.save_title_block(&mut o);
        m.remove_title_block(&mut o);
        assert_eq!(
            m.message,
            format!(
                "Deleted Gone; the page template in use stays, and pages {} go back to it.",
                numbers.join(", ")
            )
        );
    }

    /// A list edit right after a terminal moved keeps the jumper that followed the move: the
    /// move is settled before the project is copied (#2159 review).
    #[test]
    fn a_list_edit_after_a_terminal_move_keeps_the_followed_jumper() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o
            .project
            .pages
            .iter()
            .position(|p| p.id == "p0002")
            .ok_or("no page p0002")?;
        let x1 = wc_core::DeviceTag::parse("-X1").map_err(|e| e.to_string())?;
        let mut ids = Vec::new();
        for at in [10.0, 20.0, 30.0] {
            let id = o
                .place(page, "wc.terminal", wc_core::Point::new(at, 20.0))
                .map_err(|e| e.to_string())?;
            if let Some(s) = o.project.pages[page].symbols.iter_mut().find(|s| s.id == id) {
                s.tag = Some(x1.clone());
            }
            ids.push(id);
        }
        o.add_jumper(&x1, &["1".into(), "2".into()])
            .map_err(|e| e.to_string())?;
        // Move the first terminal past the others: it becomes 3, and the jumper 1 and 3.
        o.checkpoint();
        if let Some(s) = o.project.pages[page].symbols.iter_mut().find(|s| s.id == ids[0]) {
            s.at = wc_core::Point::new(40.0, 20.0);
        }
        add_terminal_type(&mut o, "PE")?;
        assert_eq!(o.project.meta.jumpers[0].terminals, ["1", "3"]);
        add_termination(&mut o, "ring lug M5")?;
        assert_eq!(o.project.meta.jumpers[0].terminals, ["1", "3"]);
        Ok(())
    }

    #[test]
    fn categories_are_listed_as_a_tree_added_renamed_and_removed_as_undo_steps() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.place(1, "wc.coil", wc_core::geom::Point::new(40.0, 40.0))?;
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut m = LibraryManager::for_project(&o);
        m.category = "Switchgear / Coils".into();
        m.apply(&mut o, "wc.coil", Change::Category);
        m.start_new_part();
        m.part_form = PartForm {
            manufacturer: "Acme".into(),
            order_number: "R-1".into(),
            description: "Relay".into(),
            symbol: "wc.coil".into(),
            properties: "category = Switchgear\n".into(),
        };
        m.apply_part(&mut o, PartChange::Create);
        assert!(m.message.starts_with("Made part"), "{}", m.message);

        m.tab = Tab::Classification;
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(
            shown.iter().any(|t| t == "Switchgear  (1 part)  not listed"),
            "{shown:?}"
        );
        let coils = m
            .category_rows(&o)
            .iter()
            .find(|r| r.path == "Switchgear/Coils")
            .cloned();
        let Some(coils) = coils else {
            unreachable!("listed below Switchgear")
        };
        assert_eq!(
            (coils.name(), coils.depth, coils.listed, coils.symbols),
            ("Coils", 1, false, 1)
        );

        let steps = o.undo_steps();
        m.category_path = " switchgear ".into();
        m.add_category(&mut o);
        assert_eq!(o.project.meta.classification, ["switchgear"], "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1);
        m.category_path = "Switchgear".into();
        m.add_category(&mut o);
        assert!(m.message.contains("listed already"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps + 1, "a refused add is no undo step");
        let shown = texts(&ctx, &mut m, &mut o);
        assert!(shown.iter().any(|t| t == "switchgear  (1 part)"), "{shown:?}");

        // The rename moves the category below it and the project's own copies filed there, as
        // one undo step.
        m.picked_category = Some("Switchgear".into());
        m.category_path = "Panel / Switchgear".into();
        m.rename_category(&mut o);
        assert_eq!(
            m.message,
            "Renamed Switchgear to Panel/Switchgear (1 symbol copy, 1 part copy of the project; a library source's items keep theirs)."
        );
        assert_eq!(o.project.meta.classification, ["Panel/Switchgear"]);
        let symbol = |o: &Open| o.symbols.get("wc.coil").map(|s| s.category.clone());
        let part = |o: &Open| {
            o.vendored_part("acme.r-1")
                .ok()
                .and_then(|p| p.properties.get("category").cloned())
        };
        assert_eq!(symbol(&o).as_deref(), Some("Panel/Switchgear/Coils"));
        assert_eq!(part(&o).as_deref(), Some("Panel/Switchgear"));
        assert!(
            m.part_form.properties.contains("Panel/Switchgear"),
            "the open part form follows: {}",
            m.part_form.properties
        );
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(part(&o).as_deref(), Some("Panel/Switchgear"), "{}", m.message);
        // A draft that does not parse yet still follows, and keeps its other lines.
        m.part_form.properties = "Voltage\ncategory = Panel/Switchgear\n".into();
        m.follow_category_rename("panel", "Cabinet");
        assert_eq!(m.part_form.properties, "Voltage\ncategory = Cabinet/Switchgear\n");
        m.part_form.properties = "category = Panel/Switchgear\n".into();
        assert_eq!(
            o.project.lock.symbols.get("wc.coil").map(|e| e.hash.clone()),
            o.symbols.get("wc.coil").map(|s| s.hash())
        );
        assert_eq!(o.undo_steps(), steps + 2);
        let rows = m.category_rows(&o).to_vec();
        let paths: Vec<_> = rows.iter().map(|r| r.path.as_str()).collect();
        assert!(
            paths
                .windows(3)
                .any(|w| w == ["Panel", "Panel/Switchgear", "Panel/Switchgear/Coils"]),
            "{paths:?}"
        );

        // A pick taken back by Undo is not renamed again as if it were there.
        m.category_path = "Fuses".into();
        m.add_category(&mut o);
        o.undo();
        let steps = o.undo_steps();
        m.picked_category = Some("Fuses".into());
        m.category_path = "Fuses/Glass".into();
        m.rename_category(&mut o);
        assert!(m.message.contains("no longer used or listed"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps);

        m.picked_category = Some("panel/switchgear".into());
        m.remove_category(&mut o);
        assert!(o.project.meta.classification.is_empty(), "{}", m.message);
        assert_eq!(symbol(&o).as_deref(), Some("Panel/Switchgear/Coils"), "kept");
        o.undo();
        o.undo();
        assert_eq!(o.project.meta.classification, ["switchgear"], "the rename is one step");
        assert_eq!(symbol(&o).as_deref(), Some("Switchgear / Coils"), "as it was typed");
        assert_eq!(part(&o).as_deref(), Some("Switchgear"));

        m.shared = true;
        m.category_path = "Motors".into();
        m.add_category(&mut o);
        assert_eq!(m.message, SHARED_NOTE);
        Ok(())
    }

    /// Save changes on the Cable types tab does not write a value changed meanwhile back over
    /// (#2164 review): unchanged fields follow the cable type as it is now, a field changed
    /// both here and elsewhere is refused, and a parts form showing the cable type is filled
    /// again. Cancel on a new cable type shows the picked one again, and a stored core count
    /// that gives no cores is not saved over with none.
    #[test]
    fn cable_type_saves_keep_changes_made_meanwhile() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_cable();
        m.cable_form = CableForm {
            manufacturer: "Acme".into(),
            order_number: "CC-3".into(),
            cores: "1\n2\n3".into(),
            section: "1.5 mm²".into(),
            diameter: "8 mm".into(),
            ..CableForm::default()
        };
        m.apply_cable(&mut o, PartChange::Create);
        let id = "acme.cc-3";
        assert!(m.message.starts_with("Made cable type"), "{}", m.message);
        let key = (Origin::Project, id.to_owned());
        let prop = |o: &Open, name: &str| -> Result<Option<String>, String> {
            Ok(o.vendored_part(id)?.properties.get(name).cloned())
        };
        let edit_elsewhere = |o: &mut Open, name: &str, value: &str| -> Result<(), String> {
            let mut p = o.vendored_part(id)?;
            p.properties.insert(name.into(), value.into());
            o.edit_part_copy(id, &p)
        };

        // Picked, then the cross-section is changed elsewhere: saving the diameter keeps it.
        let _ = m.part_rows(&o);
        m.pick_cable(key.clone());
        edit_elsewhere(&mut o, "Core cross-section", "2.5 mm²")?;
        m.cable_form.diameter = "9 mm".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert_eq!(prop(&o, "Core cross-section")?.as_deref(), Some("2.5 mm²"));
        assert_eq!(prop(&o, "Outer diameter")?.as_deref(), Some("9 mm"));
        assert_eq!(m.cable_form.section, "2.5 mm²", "the form shows the saved values");

        // Changed both here and elsewhere: refused, nothing changes.
        edit_elsewhere(&mut o, "Core cross-section", "4 mm²")?;
        m.cable_form.section = "6 mm²".into();
        let steps = o.undo_steps();
        m.apply_cable(&mut o, PartChange::Save);
        assert!(
            m.message.starts_with("Core cross-section was changed elsewhere"),
            "{}",
            m.message
        );
        assert_eq!(o.undo_steps(), steps);
        assert_eq!(prop(&o, "Core cross-section")?.as_deref(), Some("4 mm²"));

        // A parts form showing the cable type is filled again after a cable type save.
        let _ = m.part_rows(&o);
        m.pick_part(key.clone());
        m.pick_cable(key.clone());
        m.cable_form.diameter = "10 mm".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert!(m.part_form.properties.contains("10 mm"), "{}", m.part_form.properties);
        // And the cable form after a parts save.
        m.part_form.description = "Control cable".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(m.cable_form.description, "Control cable");
        // A form with edits of its own is not filled again by a save on the other tab.
        m.part_form.description = "Draft".into();
        m.cable_form.diameter = "11 mm".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert_eq!(m.part_form.description, "Draft", "the parts draft is kept");
        m.cable_form.section = "16 mm²".into();
        m.part_form.description = "Control cable".into();
        let _ = m.part_rows(&o);
        m.pick_part(key.clone());
        m.part_form.description = "Shield cable".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(m.cable_form.section, "16 mm²", "the cable draft is kept");
        assert_eq!(m.cable_form.description, "Control cable");
        // Saved later, the draft keeps the parts tab's change (the form's untouched fields
        // follow the copy as it is then).
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert_eq!(o.vendored_part(id)?.description, "Shield cable");
        assert_eq!(prop(&o, "Core cross-section")?.as_deref(), Some("16 mm²"));

        // Cancel on a new cable type shows the picked one's values again, not the draft.
        let _ = m.part_rows(&o);
        m.pick_cable(key.clone());
        let picked = m.cable_form.clone();
        m.start_new_cable();
        m.cable_form.diameter = "1 mm".into();
        m.cancel_new_cable();
        assert!(!m.new_cable);
        assert_eq!(m.picked_cable.as_ref(), Some(&key));
        assert_eq!(m.cable_form, picked);

        // A stored core count that gives no cores is not saved over with none.
        let mut imported = o.vendored_part(id)?;
        imported.properties.remove("Core colours");
        imported.properties.insert("Cores".into(), "501".into());
        o.edit_part_copy(id, &imported)?;
        let _ = m.part_rows(&o);
        m.pick_cable(key.clone());
        assert_eq!(m.cable_form.cores, "");
        m.cable_form.description = "Big cable".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert!(m.message.contains("cannot be read as cores"), "{}", m.message);
        assert_eq!(prop(&o, "Cores")?.as_deref(), Some("501"));
        m.cable_form.cores = "1\n2".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert_eq!(prop(&o, "Cores")?.as_deref(), Some("2"));
        Ok(())
    }

    /// The parts form does not save its stale values back over a change made after it was
    /// filled: Undo, another tab's save, or a property changed elsewhere (#2169).
    #[test]
    fn part_saves_keep_changes_made_meanwhile() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form = PartForm {
            manufacturer: "Acme".into(),
            order_number: "R-9".into(),
            description: "Relay".into(),
            properties: "Coil = 24 V\nKind = Cable\nOuter diameter = 8 mm".into(),
            ..PartForm::default()
        };
        m.apply_part(&mut o, PartChange::Create);
        let id = "acme.r-9";
        assert!(m.message.starts_with("Made part"), "{}", m.message);
        let key = (Origin::Project, id.to_owned());
        let prop = |o: &Open, name: &str| -> Result<Option<String>, String> {
            Ok(o.vendored_part(id)?.properties.get(name).cloned())
        };

        // Saved, then Undo: saving the form again leaves the undone value undone.
        let _ = m.part_rows(&o);
        m.pick_part(key.clone());
        m.part_form.description = "Relay 24 V".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        o.undo();
        assert_eq!(o.vendored_part(id)?.description, "Relay");
        let steps = o.undo_steps();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(
            o.vendored_part(id)?.description,
            "Relay",
            "the undone value stays undone"
        );
        assert_eq!(o.undo_steps(), steps, "nothing to save");

        // Description drafted here, a new outer diameter saved on the Cable types tab, then the
        // draft saved: the new diameter stays (#2164 review).
        let _ = m.part_rows(&o);
        m.pick_part(key.clone());
        m.part_form.description = "Control cable".into();
        m.pick_cable(key.clone());
        m.cable_form.diameter = "9 mm".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        assert_eq!(m.part_form.description, "Control cable", "the parts draft is kept");
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(o.vendored_part(id)?.description, "Control cable");
        assert_eq!(prop(&o, "Outer diameter")?.as_deref(), Some("9 mm"));
        assert!(
            m.part_form.properties.contains("9 mm"),
            "the form shows the saved values"
        );

        // One property changed here and another elsewhere: both stay.
        let mut p = o.vendored_part(id)?;
        p.properties.insert("Outer diameter".into(), "10 mm".into());
        o.edit_part_copy(id, &p)?;
        m.part_form.properties = m.part_form.properties.replace("24 V", "230 V");
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(prop(&o, "Coil")?.as_deref(), Some("230 V"));
        assert_eq!(prop(&o, "Outer diameter")?.as_deref(), Some("10 mm"));

        // Changed both here and elsewhere: refused, naming it, and nothing changes.
        let mut p = o.vendored_part(id)?;
        p.description = "Elsewhere".into();
        p.properties.insert("Coil".into(), "12 V".into());
        o.edit_part_copy(id, &p)?;
        m.part_form.description = "Here".into();
        let steps = o.undo_steps();
        m.apply_part(&mut o, PartChange::Save);
        assert!(
            m.message.starts_with("Description was changed elsewhere"),
            "{}",
            m.message
        );
        assert_eq!(o.undo_steps(), steps);
        m.part_form.description = "Elsewhere".into();
        m.part_form.properties = m.part_form.properties.replace("230 V", "48 V");
        m.apply_part(&mut o, PartChange::Save);
        assert!(
            m.message.starts_with("Property Coil was changed elsewhere"),
            "{}",
            m.message
        );
        assert_eq!(o.undo_steps(), steps);
        assert_eq!(prop(&o, "Coil")?.as_deref(), Some("12 V"));
        Ok(())
    }

    /// A value typed here that only differs by spaces from one saved elsewhere is no conflict,
    /// and a category rename the parts form followed is not saved back after its Undo
    /// (#2172 review).
    #[test]
    fn part_saves_ignore_spaces_and_an_undone_category_rename() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.start_new_part();
        m.part_form = PartForm {
            manufacturer: "Acme".into(),
            order_number: "R-9".into(),
            description: "Relay".into(),
            properties: "Category = Relays\nCoil = 24 V".into(),
            ..PartForm::default()
        };
        m.apply_part(&mut o, PartChange::Create);
        let id = "acme.r-9";
        assert!(m.message.starts_with("Made part"), "{}", m.message);
        let _ = m.part_rows(&o);
        m.pick_part((Origin::Project, id.to_owned()));

        // The same description typed here with a space after it, as saved elsewhere.
        let mut p = o.vendored_part(id)?;
        p.description = "New".into();
        o.edit_part_copy(id, &p)?;
        m.part_form.description = "New ".into();
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(o.vendored_part(id)?.description, "New");
        // A different one is still refused.
        let mut p = o.vendored_part(id)?;
        p.description = "Elsewhere".into();
        o.edit_part_copy(id, &p)?;
        m.part_form.description = "Here".into();
        m.apply_part(&mut o, PartChange::Save);
        assert!(
            m.message.starts_with("Description was changed elsewhere"),
            "{}",
            m.message
        );
        m.part_form.description = "Elsewhere".into();

        // Its category renamed, the rename undone, then Save changes: the category stays
        // undone.
        let category = |o: &Open| -> Result<Option<String>, String> {
            Ok(o.vendored_part(id)?.properties.get("Category").cloned())
        };
        let _ = m.category_rows(&o);
        m.picked_category = Some("Relays".into());
        m.category_path = "Coils".into();
        m.rename_category(&mut o);
        assert!(m.message.starts_with("Renamed"), "{}", m.message);
        assert_eq!(category(&o)?.as_deref(), Some("Coils"));
        assert!(
            m.part_form.properties.contains("Category = Coils"),
            "{}",
            m.part_form.properties
        );
        o.undo();
        assert_eq!(category(&o)?.as_deref(), Some("Relays"));
        m.part_form.properties = m.part_form.properties.replace("24 V", "230 V");
        m.apply_part(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved part {id}."));
        assert_eq!(
            category(&o)?.as_deref(),
            Some("Relays"),
            "the undone rename stays undone"
        );
        assert_eq!(
            o.vendored_part(id)?.properties.get("Coil").map(String::as_str),
            Some("230 V")
        );
        Ok(())
    }

    #[test]
    fn cable_types_are_listed_made_edited_and_deleted_as_undo_steps() -> Result<(), String> {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut m = LibraryManager::for_project(&o);
        m.tab = Tab::Cables;
        let ctx = egui::Context::default();
        let t = texts(&ctx, &mut m, &mut o);
        assert!(t.iter().any(|s| s == "Cable types"), "{t:?}");
        assert!(t.iter().any(|s| s == "No cable types match."), "{t:?}");

        // Made with its cores, cross-section and diameter as properties.
        m.start_new_cable();
        m.cable_form = CableForm {
            manufacturer: "Acme".into(),
            order_number: "CC-3G1.5".into(),
            description: "Control cable".into(),
            cores: "1 BN\n2 BU\nPE GNYE\n".into(),
            section: "1.5 mm²".into(),
            diameter: "8.4 mm".into(),
        };
        m.apply_cable(&mut o, PartChange::Create);
        assert!(m.message.starts_with("Made cable type acme.cc-3g1-5"), "{}", m.message);
        let id = "acme.cc-3g1-5";
        let part = o.vendored_part(id)?;
        assert!(wc_core::cable_type::is_cable(&part));
        assert_eq!(part.properties.get("Cores").map(String::as_str), Some("3"));
        assert_eq!(
            part.properties.get("Core colours").map(String::as_str),
            Some("1 BN, 2 BU, PE GNYE")
        );
        assert_eq!(
            part.properties.get("Outer diameter").map(String::as_str),
            Some("8.4 mm")
        );
        // Listed here and on the parts tab, but an ordinary part is not a cable type.
        let rows = m.part_rows(&o).to_vec();
        let cables = cable_rows(&rows);
        assert_eq!(cables.len(), 1);
        assert!(cables.iter().all(|r| r.part.id == id && r.origin == Origin::Project));
        assert!(rows.iter().any(|r| r.part.id == CONTACTOR));
        // While searching every group is open.
        m.cable_query = "control".into();
        let t = texts(&ctx, &mut m, &mut o);
        assert!(t.iter().any(|s| s.contains("3 cores x 1.5 mm²")), "{t:?}");
        m.cable_query.clear();

        // A bad value is refused and changes nothing.
        let steps = o.undo_steps();
        m.start_new_cable();
        m.cable_form.manufacturer = "Acme".into();
        m.cable_form.order_number = "CC-2".into();
        m.cable_form.cores = "1\n1".into();
        m.apply_cable(&mut o, PartChange::Create);
        assert!(m.message.contains("Two cores are named 1"), "{}", m.message);
        m.cable_form.cores = "1\n2".into();
        m.cable_form.diameter = "huge".into();
        m.apply_cable(&mut o, PartChange::Create);
        assert!(m.message.contains("outer diameter"), "{}", m.message);
        assert_eq!(o.undo_steps(), steps);

        // Edited: a property the tab does not show is kept; Undo brings the old version back.
        let mut with_category = part.clone();
        with_category.properties.insert("Category".into(), "Cables".into());
        o.edit_part_copy(id, &with_category)?;
        m.pick_cable((Origin::Project, id.into()));
        assert_eq!(m.cable_form.cores, "1 BN\n2 BU\nPE GNYE\n");
        assert_eq!(m.cable_form.section, "1.5 mm²");
        m.cable_form.cores = "1 BK\n2 BK\n3 BK\nPE GNYE".into();
        m.cable_form.section = "2.5 mm²".into();
        m.apply_cable(&mut o, PartChange::Save);
        assert_eq!(m.message, format!("Saved cable type {id}."));
        let saved = o.vendored_part(id)?;
        assert_eq!(saved.properties.get("Cores").map(String::as_str), Some("4"));
        assert_eq!(
            saved.properties.get("Core cross-section").map(String::as_str),
            Some("2.5 mm²")
        );
        assert_eq!(saved.properties.get("Category").map(String::as_str), Some("Cables"));
        assert_eq!(saved.description, "Control cable");
        o.undo();
        assert_eq!(
            o.vendored_part(id)?.properties.get("Cores").map(String::as_str),
            Some("3")
        );
        o.redo();

        // Used by a device: not deleted. Unused: deleted, and Undo brings it back.
        let k1 = wc_core::DeviceTag::parse("-K1").map_err(|e| e.to_string())?;
        o.set_device_part(&k1, Some(id))?;
        m.apply_cable(&mut o, PartChange::Delete);
        assert!(m.message.contains("used by -K1"), "{}", m.message);
        o.set_device_part(&k1, None)?;
        m.apply_cable(&mut o, PartChange::Delete);
        assert!(m.message.starts_with("Deleted"), "{}", m.message);
        assert!(!o.project.lock.parts.contains_key(id));
        assert!(m.picked_cable.is_none());
        o.undo();
        assert!(o.project.lock.parts.contains_key(id));

        // A library source's cable type is not changed, and nothing changes in a shared session.
        m.picked_cable = Some((Origin::Source("starter".into()), id.into()));
        m.new_cable = false;
        m.apply_cable(&mut o, PartChange::Save);
        assert!(m.message.contains("no copy of it"), "{}", m.message);
        m.shared = true;
        m.start_new_cable();
        m.cable_form.manufacturer = "Acme".into();
        m.cable_form.order_number = "CC-9".into();
        m.apply_cable(&mut o, PartChange::Create);
        assert_eq!(m.message, SHARED_NOTE);
        assert!(!o.project.lock.parts.contains_key("acme.cc-9"));
        Ok(())
    }
}
