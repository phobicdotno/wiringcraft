//! Side panels: page navigator and devices on the left, symbol library picker, properties on
//! the right, and the status bar.

use eframe::egui::{self, RichText};
use wc_core::DeviceTag;
use wc_core::geom::{Rotation, Shape};

use crate::actions::Action;
use crate::canvas::Editor;
use crate::state::{Open, Selection, SpecPart, Tool};
use crate::theme::Theme;

#[derive(Default)]
pub struct PanelState {
    pub search: String,
    /// Where the last frame drew the Core list's button, then its open list's cores, so a test
    /// can click them (#2162).
    #[cfg(test)]
    core_list_rects: Vec<egui::Rect>,
    /// Edit buffers for the properties panel and the selection they belong to.
    /// The page and item the fields were loaded from: the same item id on another page is
    /// another item.
    loaded_for: Option<(usize, Selection)>,
    tag: String,
    description: String,
    number: String,
    potential: String,
    text: String,
    text_height: f64,
    /// Edit buffer for a free drawing's own values (a circle's centre and radius, an arc's
    /// radius and angles, a polyline closed or open).
    shape: Option<Shape>,
    /// Which of `shape`'s fields (as [`shape_fields`] lists them) are being typed in or dragged:
    /// those are not read again from the drawing meanwhile. The others are, each frame, so a
    /// drawing moved on the canvas is not put back by the next value set here.
    shape_in_use: Vec<bool>,
    /// The drawing's values when each field was read: a field is applied only when it differs
    /// from these, to the drawing as it is then (moved meanwhile, it stays where it went).
    shape_base: Option<Shape>,
    /// Why values set for the drawing were refused, as shown: those of `shape_refused`.
    shape_error: Option<String>,
    /// The fields whose values were refused, each with its reason: a reason stays until a
    /// value is entered in its own field again, and is taken (or changes nothing).
    shape_refused: std::collections::BTreeMap<usize, String>,
    /// Which of `shape`'s fields have been typed in or dragged since they took the focus: a
    /// field only tabbed through enters nothing.
    shape_touched: Vec<bool>,
    /// The page, index and [`PanelState::drawing_gen`] of the drawing `shape` was read for.
    shape_slot: Option<(usize, usize, u64)>,
    /// The drawing whose properties are shown: its page and index, a hash of the drawings
    /// before it, how many the page had, and its kind. Another drawing at that index is told by these.
    drawing_seen: Option<(usize, usize, u64, usize, std::mem::Discriminant<Shape>)>,
    /// Counts the drawings shown: one more each time another drawing takes the place.
    drawing_gen: u64,
    /// A picture's Width and Height are set on their own, not keeping its proportions
    /// ("Keep proportions" unticked; ticked by default) (#2144).
    picture_free: bool,
    cable: String,
    core: String,
    cable_error: Option<String>,
    part_search: String,
    part_error: Option<String>,
    accessory_search: String,
    new_key: String,
    /// The project version the device property rows were last read for (see [`sync_props`]).
    props_for: Option<u64>,
    new_value: String,
    /// Edit buffers for the device's own properties, by key.
    props: Vec<(String, String)>,
    tag_error: Option<String>,
    /// A reply being written to the comment shown.
    reply: String,
    /// Edit state for the selected wires' section, colour, type and end treatments, in `SpecPart::ALL` order, and
    /// the wires it belongs to.
    spec: [SpecField; 5],
    spec_for: (usize, Vec<String>),
    /// The form for the selected black box's size and points: the page, item and symbol
    /// version it was read from (another version, after an Undo say, reads it again).
    black_box: Option<((usize, String, String), crate::black_box_tool::BoxEdit)>,
    /// Edit buffers for the shown panel layout's name, plate width, plate height, enclosure
    /// size and location, and the id of the panel they belong to.
    panel_for: Option<String>,
    panel_fields: [PanelField; 5],
    /// Why the last name or size entered for the panel layout was refused.
    panel_error: Option<String>,
}

impl PanelState {
    /// A fresh state for a newly opened project: nothing typed in it carries over. The device
    /// search stays.
    pub fn reset(&mut self) {
        *self = Self {
            search: std::mem::take(&mut self.search),
            ..Self::default()
        };
    }
}

/// The edit state of one wire spec field.
#[derive(Default)]
struct SpecField {
    /// What the field shows.
    buffer: String,
    /// The value it was loaded with (empty when the wires differ).
    loaded: String,
    /// Whether the wires differ in it.
    mixed: bool,
    /// Whether the user typed in it since it was loaded or committed.
    dirty: bool,
}

/// Keep the spec buffers in step with the given wires of a page: refilled when the selection
/// changes, and a field the user is not editing follows changes made elsewhere (undo, the agent).
/// A cable type's core as the Core list shows it: its name, colour and whether another wire of
/// the cable is on it (#2162).
fn core_choice_text(c: &crate::state::CoreChoice) -> String {
    let mut text = c.name.clone();
    if !c.colour.is_empty() {
        text = format!("{text}  {}", c.colour);
    }
    if c.used {
        text.push_str("  (used)");
    }
    text
}

/// A core picked in the Core list goes into the field; returns that it was picked, so the
/// wire's cable and core are committed ([`commit_wire_cable`]).
fn pick_core(ps: &mut PanelState, c: &crate::state::CoreChoice) -> bool {
    ps.core = c.name.clone();
    true
}

/// Put wire `id` into the cable and core the fields name, or take it out of its cable when
/// Cable is empty, as one undo step; a cable tag that cannot be read is shown as the error.
fn commit_wire_cable(open: &mut Open, page_idx: usize, id: &str, ps: &mut PanelState) {
    let cable = ps.cable.trim();
    if cable.is_empty() {
        ps.cable_error = None;
        open.set_wire_cable(page_idx, id, None);
        return;
    }
    match DeviceTag::parse(cable) {
        Ok(tag) => {
            ps.cable_error = None;
            open.set_wire_cable(
                page_idx,
                id,
                Some(wc_core::CableCore {
                    cable: tag,
                    core: ps.core.trim().to_owned(),
                }),
            );
        }
        Err(e) => ps.cable_error = Some(e.to_string()),
    }
}

fn load_spec(open: &Open, page: usize, ids: &[String], ps: &mut PanelState) {
    let fresh = ps.spec_for.0 != page || ps.spec_for.1 != ids;
    if fresh {
        ps.spec_for = (page, ids.to_vec());
        for f in &mut ps.spec {
            f.dirty = false;
        }
    }
    let Some(p) = open.project.pages.get(page) else {
        return;
    };
    let wires: Vec<&wc_core::Wire> = p.wires.iter().filter(|w| ids.contains(&w.id)).collect();
    for (part, f) in SpecPart::ALL.into_iter().zip(&mut ps.spec) {
        let values: std::collections::BTreeSet<Option<&String>> =
            wires.iter().map(|w| part.of(&w.spec).as_ref()).collect();
        let mixed = values.len() > 1;
        let common = if mixed {
            String::new()
        } else {
            values.into_iter().next().flatten().cloned().unwrap_or_default()
        };
        if fresh || (!f.dirty && (common != f.loaded || mixed != f.mixed)) {
            f.buffer = common.clone();
            f.loaded = common;
            f.mixed = mixed;
        }
    }
}

/// Forget the wire spec drafts when this frame shows no wire rows (a panel, a symbol, a comment,
/// the page): coming back to the same wires then reloads their values instead of an old draft.
fn forget_spec_unless_wires(ed: &Editor, ps: &mut PanelState) {
    let wires =
        ed.panel.is_none() && !ed.selection.is_empty() && ed.selection.iter().all(|s| matches!(s, Selection::Wire(_)));
    if !wires {
        ps.spec_for = Default::default();
    }
}

/// Rows for cross-section, colour and type of the given wires, inside a two-column grid. A value
/// typed in is set on all of them; emptying a field clears it on all of them. A field nobody typed
/// in changes nothing, so tabbing through a field the wires differ in keeps their own values.
fn spec_rows(ui: &mut egui::Ui, open: &mut Open, page: usize, ids: &[String], ps: &mut PanelState) {
    load_spec(open, page, ids, ps);
    // The project's termination types, offered on the end treatment fields (#2035).
    let terminations = open.project.meta.terminations.clone();
    for (part, f) in SpecPart::ALL.into_iter().zip(&mut ps.spec) {
        ui.label(part.label());
        let hint = if f.mixed { "several values" } else { part.hint() };
        let ends = matches!(part, SpecPart::FromEnd | SpecPart::ToEnd) && !terminations.is_empty();
        let (r, pick) = ui
            .horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut f.buffer).hint_text(hint));
                let mut pick = None;
                if ends {
                    ui.menu_button("▾", |ui| {
                        for t in &terminations {
                            if ui.button(t).clicked() {
                                pick = Some(t.clone());
                                ui.close_menu();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Pick one of the project's termination types (Library manager)");
                }
                (r, pick)
            })
            .inner;
        if r.changed() {
            f.dirty = true;
        }
        let picked = pick.is_some();
        if let Some(t) = pick {
            f.buffer = t;
            f.dirty = true;
        }
        if (committed(&r) || picked) && f.dirty {
            f.dirty = false;
            let value = wc_core::WireSpec::value(&f.buffer);
            open.set_wire_spec(page, ids, part, value.clone());
            f.buffer = value.unwrap_or_default();
            f.loaded = f.buffer.clone();
            f.mixed = false;
        }
        ui.end_row();
    }
}

/// Jumper controls for selected terminal symbols: several terminals of one strip can be jumpered
/// together; a jumpered terminal shows what it is jumpered with and can leave its jumper.
fn jumper_controls(ui: &mut egui::Ui, open: &mut Open, page: usize, ids: &[String]) {
    let Some(p) = open.project.pages.get(page) else {
        return;
    };
    // Each terminal's strip and number as the terminal plan has them, so a terminal tagged
    // with only its strip (numbered automatically) is offered the same as a numbered one.
    let numbers = open.terminal_numbers();
    let mut terms: Vec<(DeviceTag, String)> = Vec::new();
    for id in ids {
        if p.symbol(id).is_none() {
            return;
        }
        let Some(term) = numbers.get(&(p.id.clone(), id.clone())) else {
            return;
        };
        terms.push(term.clone());
    }
    let Some((strip, number)) = terms.first().cloned() else {
        return;
    };
    if terms.iter().any(|(s, _)| *s != strip) {
        return;
    }
    if terms.len() == 1 {
        let others = jumper_with(open, &strip, &number).map(|j| {
            j.terminals
                .iter()
                .filter(|t| **t != number)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        });
        if let Some(others) = others {
            ui.horizontal(|ui| {
                ui.label(format!("Jumpered with {others}"));
                if ui.button("Remove from jumper").clicked() {
                    open.remove_from_jumper(&strip, &number);
                }
            });
            jumper_part(ui, open, &strip, &number);
        }
    } else {
        let numbers: Vec<String> = terms.into_iter().map(|(_, n)| n).collect();
        // Only offered when it changes something; when it cannot be done, say why.
        match open.jumper_offer(&strip, &numbers) {
            Ok(true) => {
                if ui
                    .button(format!("Jumper these {} terminals of {strip}", numbers.len()))
                    .clicked()
                    && let Err(why) = open.add_jumper(&strip, &numbers)
                {
                    ui.label(why);
                }
            }
            Ok(false) => {}
            Err(why) => {
                ui.weak(format!("No jumper: {why}"));
            }
        }
    }
}

/// The jumper that holds terminal `number` of `strip`.
fn jumper_with<'a>(open: &'a Open, strip: &DeviceTag, number: &str) -> Option<&'a wc_core::project::Jumper> {
    open.project
        .meta
        .jumpers
        .iter()
        .find(|j| j.strip == *strip && j.terminals.iter().any(|t| t == number))
}

/// The part of the jumper that holds terminal `number` of `strip`: pick one from the project's
/// and the libraries' parts, or none.
fn jumper_part(ui: &mut egui::Ui, open: &mut Open, strip: &DeviceTag, number: &str) {
    let current = jumper_with(open, strip, number).and_then(|j| j.part.clone());
    let search_id = ui.id().with("jumper part search");
    let mut search: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
    let pick = ui
        .horizontal(|ui| {
            ui.label("Jumper part");
            part_picker(
                ui,
                "jumper part",
                200.0,
                &open.part_library,
                current.as_deref(),
                &mut search,
            )
        })
        .inner;
    ui.data_mut(|d| d.insert_temp(search_id, search));
    let error_id = ui.id().with("jumper part error");
    if let Some(choice) = pick {
        let result = open.set_jumper_part(strip, number, choice.as_deref()).err();
        ui.data_mut(|d| d.insert_temp(error_id, result));
    }
    if let Some(Some(e)) = ui.data(|d| d.get_temp::<Option<String>>(error_id)) {
        ui.label(RichText::new(e).color(Theme::of(ui.ctx()).error).small());
    }
}

/// A panel section title: small capitals in the muted colour, with an optional count on the
/// right.
pub fn section(ui: &mut egui::Ui, title: &str, count: Option<usize>) {
    let t = Theme::of(ui.ctx());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title.to_uppercase())
                .font(crate::theme::strong(10.5))
                .extra_letter_spacing(0.8)
                .color(t.muted),
        );
        // A docked panel's heading carries the small menu that moves or hides it (#2034).
        let docked = crate::dock::Pane::of_title(title).is_some();
        if count.is_some() || docked {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::dock::header_menu(ui, title);
                if let Some(n) = count {
                    ui.add_space(4.0);
                    badge(ui, &n.to_string(), &t);
                }
            });
        }
    });
    ui.add_space(2.0);
}

/// A sub-heading inside the properties panel.
fn subsection(ui: &mut egui::Ui, title: &str) {
    let t = Theme::of(ui.ctx());
    ui.add_space(8.0);
    ui.label(RichText::new(title).font(crate::theme::strong(12.0)).color(t.text));
}

/// A small rounded count.
fn badge(ui: &mut egui::Ui, text: &str, t: &Theme) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), t.muted);
    let size = egui::vec2((galley.size().x + 10.0).max(18.0), 16.0);
    let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(r, 8.0, t.hover);
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, t.muted);
}

/// What sits at the start of a list row.
pub enum Lead<'a> {
    /// A page number in a small box.
    Number(&'a str),
    /// A coloured dot.
    Dot(egui::Color32),
}

/// A full-width list row with hover and selection states. Returns the click response. Text
/// given a colour keeps it (a muted entry stays muted); other text takes the row's colour.
pub fn row(ui: &mut egui::Ui, selected: bool, lead: Lead, text: RichText, mono: bool) -> egui::Response {
    let t = Theme::of(ui.ctx());
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(r, 6.0, t.accent_soft);
        p.rect_filled(
            egui::Rect::from_min_size(r.min + egui::vec2(0.0, 6.0), egui::vec2(3.0, r.height() - 12.0)),
            1.5,
            t.accent,
        );
    } else if resp.hovered() {
        p.rect_filled(r, 6.0, t.hover);
    }
    let mut x = r.left() + 10.0;
    match lead {
        Lead::Number(n) => {
            let g = p.layout_no_wrap(n.to_string(), egui::FontId::monospace(11.0), t.muted);
            let bw = (g.size().x + 10.0).max(24.0);
            let b = egui::Rect::from_min_size(egui::pos2(x, r.center().y - 9.0), egui::vec2(bw, 18.0));
            let (fill, fg) = if selected {
                (t.accent, egui::Color32::WHITE)
            } else {
                (t.hover, t.muted)
            };
            p.rect_filled(b, 4.0, fill);
            let g = p.layout_no_wrap(n.to_string(), egui::FontId::monospace(11.0), fg);
            p.galley(b.center() - g.size() / 2.0, g, fg);
            x = b.right() + 8.0;
        }
        Lead::Dot(c) => {
            p.circle_filled(egui::pos2(x + 3.0, r.center().y), 3.0, c);
            x += 14.0;
        }
    }
    let color = if selected { t.text } else { t.text.gamma_multiply(0.92) };
    let text = if mono { text.monospace() } else { text };
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        r.right() - x - 6.0,
        egui::TextStyle::Body,
    );
    ui.painter()
        .galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// The Pages panel: the pages and their folders.
pub fn pages(ui: &mut egui::Ui, open: &Open, ed: &mut Editor, out: &mut Vec<Action>) {
    section(ui, "Pages", Some(open.project.pages.len()));
    egui::ScrollArea::vertical()
        .id_salt("pages")
        .max_height(ui.available_height() * 0.5)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let folders = open.project.page_folders();
            for entry in page_tree(&open.project) {
                match entry {
                    TreeEntry::Page(i) => page_row(ui, open, ed, out, i, &folders, false),
                    TreeEntry::Folder(name, pages) => {
                        let shut = ed.folded.contains(&name);
                        let t = Theme::of(ui.ctx());
                        let r = row(
                            ui,
                            false,
                            Lead::Dot(t.muted),
                            RichText::new(format!("{} {name}", if shut { "▸" } else { "▾" })).strong(),
                            false,
                        )
                        .on_hover_text(format!(
                            "Folder of {} page(s): click to {}; drop a page here to move it in",
                            pages.len(),
                            if shut { "open it" } else { "close it" }
                        ));
                        if r.clicked() && !ed.folded.remove(&name) {
                            ed.folded.insert(name.clone());
                        }
                        if let Some(from) = r.dnd_release_payload::<PageDrag>() {
                            ed.page_drop = drop_page(&open.project, &from.0, DropOn::Folder(&name));
                        }
                        r.context_menu(|ui| {
                            if let Some(&first) = pages.first() {
                                pick_page(ed, first);
                            }
                            if ui.button(Action::RenamePageFolder.info().label).clicked() {
                                out.push(Action::RenamePageFolder);
                                ui.close_menu();
                            }
                        });
                        if !shut {
                            for i in pages {
                                page_row(ui, open, ed, out, i, &folders, true);
                            }
                        }
                    }
                }
            }
            if open.project.cover_page().is_none() {
                ui.add_space(4.0);
                if ui
                    .small_button("+ Cover page")
                    .on_hover_text(Action::CoverPage.info().tip)
                    .clicked()
                {
                    out.push(Action::CoverPage);
                }
            }
        });
}

/// The page being dragged in the Pages panel, by id.
#[derive(Clone, Debug)]
struct PageDrag(String);

/// A page move the Pages panel asks for: the page at index `page` goes to index `to`, and with
/// `Some(folder)` into that folder (`None` inside: outside every folder).
#[derive(Clone, Debug, PartialEq)]
pub struct PageDrop {
    pub page: usize,
    pub to: usize,
    pub folder: Option<Option<String>>,
}

/// Where a dragged page is dropped in the Pages panel.
#[derive(Clone, Copy, Debug)]
pub enum DropOn<'a> {
    /// On another page's row: the page takes that page's place and its folder.
    Page(usize),
    /// On a folder's row: the page goes into it, directly after its last page.
    Folder(&'a str),
}

/// The move a page dragged by id `from` and dropped `on` something asks for; `None` when it
/// changes nothing or the page is gone.
pub fn drop_page(project: &wc_core::Project, from: &str, on: DropOn) -> Option<PageDrop> {
    let page = project.pages.iter().position(|p| p.id == from)?;
    let (to, folder) = match on {
        DropOn::Page(j) => (j, project.pages.get(j)?.folder.clone()),
        // Directly after the folder's last page, so its pages stay together.
        DropOn::Folder(f) => (project.folder_place(page, Some(f)), Some(f.to_owned())),
    };
    let same_folder = project.pages.get(page).is_some_and(|p| p.folder == folder);
    if to == page && same_folder {
        return None;
    }
    Some(PageDrop {
        page,
        to,
        folder: Some(folder),
    })
}

/// One entry of the Pages panel's tree.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeEntry {
    /// A page outside every folder, by index.
    Page(usize),
    /// A folder and its pages' indexes, shown where its first page comes in the page order.
    Folder(String, Vec<usize>),
}

/// The Pages panel's tree: the pages in page order, the pages of a folder together under it.
pub fn page_tree(project: &wc_core::Project) -> Vec<TreeEntry> {
    let mut out: Vec<TreeEntry> = Vec::new();
    for (i, p) in project.pages.iter().enumerate() {
        match &p.folder {
            None => out.push(TreeEntry::Page(i)),
            Some(f) => {
                let found = out.iter_mut().find_map(|e| match e {
                    TreeEntry::Folder(name, pages) if name == f => Some(pages),
                    _ => None,
                });
                match found {
                    Some(pages) => pages.push(i),
                    None => out.push(TreeEntry::Folder(f.clone(), vec![i])),
                }
            }
        }
    }
    out
}

/// Show page `i` in the editor, as a click on its row does.
fn pick_page(ed: &mut Editor, i: usize) {
    if ed.panel.take().is_some() {
        ed.view.fit = true;
    }
    if ed.page != i {
        ed.page = i;
        ed.selection.clear();
        ed.wire = None;
        ed.view.fit = true;
    }
}

/// One page's row in the Pages panel, indented under its folder when `nested`.
fn page_row(
    ui: &mut egui::Ui,
    open: &Open,
    ed: &mut Editor,
    out: &mut Vec<Action>,
    i: usize,
    folders: &[String],
    nested: bool,
) {
    let Some(p) = open.project.pages.get(i) else {
        return;
    };
    let body = |ui: &mut egui::Ui, ed: &mut Editor, out: &mut Vec<Action>| {
        let title = match ed.held_by.get(&p.id) {
            Some(name) => RichText::new(format!("{}  · {name}", p.title)).italics(),
            None => RichText::new(&p.title),
        };
        let r = row(
            ui,
            ed.page == i && ed.panel.is_none(),
            Lead::Number(&p.number),
            title,
            false,
        );
        // A row is dragged to another place or onto a folder, as Page up / Page down move it.
        let r = r.interact(egui::Sense::click_and_drag());
        if r.drag_started() {
            // The cover page stays first and outside every folder.
            if p.cover {
                ed.message = crate::state::capital(wc_core::COVER_STAYS);
            } else {
                egui::DragAndDrop::set_payload(ui.ctx(), PageDrag(p.id.clone()));
            }
        }
        if let Some(from) = r.dnd_release_payload::<PageDrag>() {
            ed.page_drop = drop_page(&open.project, &from.0, DropOn::Page(i));
        }
        if r.dnd_hover_payload::<PageDrag>().is_some() {
            let t = Theme::of(ui.ctx());
            ui.painter()
                .hline(r.rect.x_range(), r.rect.top(), egui::Stroke::new(2.0_f32, t.accent));
        }
        let r = match ed.held_by.get(&p.id) {
            Some(name) => r.on_hover_text(format!("Open by {name}: read-only for you")),
            None => r,
        };
        if r.clicked() {
            pick_page(ed, i);
        }
        // The cover page opens its form; other pages their properties.
        let r = if p.cover {
            r.on_hover_text("Cover page: double-click to edit the project's name and fields")
        } else {
            r
        };
        if r.double_clicked() {
            out.push(if p.cover { Action::CoverPage } else { Action::PageProps });
        }
        r.context_menu(|ui| {
            pick_page(ed, i);
            for a in [
                Action::CoverPage,
                Action::PageProps,
                Action::DuplicatePage,
                Action::PageUp,
                Action::PageDown,
                Action::NewPageFolder,
                Action::MovePageToFolder,
                Action::RenamePageFolder,
                Action::DeletePage,
            ] {
                if a == Action::CoverPage && !p.cover {
                    continue;
                }
                if a == Action::MovePageToFolder {
                    // The folders there are, then out of every folder, then a new one.
                    ui.menu_button(a.info().label, |ui| {
                        for f in folders {
                            if ui
                                .add_enabled(p.folder.as_ref() != Some(f), egui::Button::new(f.as_str()))
                                .clicked()
                            {
                                ed.page_drop = Some(PageDrop {
                                    page: i,
                                    to: open.project.folder_place(i, Some(f)),
                                    folder: Some(Some(f.clone())),
                                });
                                ui.close_menu();
                            }
                        }
                        if ui
                            .add_enabled(p.folder.is_some(), egui::Button::new("No folder"))
                            .clicked()
                        {
                            ed.page_drop = Some(PageDrop {
                                page: i,
                                to: open.project.folder_place(i, None),
                                folder: Some(None),
                            });
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(Action::NewPageFolder.info().label).clicked() {
                            out.push(Action::NewPageFolder);
                            ui.close_menu();
                        }
                    });
                    continue;
                }
                let enabled = match a {
                    Action::PageUp => open.page_step(i, true).is_some(),
                    Action::PageDown => open.page_step(i, false).is_some(),
                    Action::DeletePage => open.project.pages.len() > 1,
                    Action::RenamePageFolder => p.folder.is_some(),
                    _ => true,
                };
                if ui.add_enabled(enabled, egui::Button::new(a.info().label)).clicked() {
                    out.push(a);
                    ui.close_menu();
                }
            }
        });
    };
    if nested {
        ui.indent(("page in folder", i), |ui| body(ui, ed, out));
    } else {
        body(ui, ed, out);
    }
}

/// The Panels panel: the project's panel layouts. Shows nothing while there are none.
pub fn panel_list(ui: &mut egui::Ui, open: &Open, ed: &mut Editor, out: &mut Vec<Action>) {
    if !open.project.panels.is_empty() {
        section(ui, "Panels", Some(open.project.panels.len()));
        ui.spacing_mut().item_spacing.y = 1.0;
        let t = Theme::of(ui.ctx());
        for (i, p) in open.project.panels.iter().enumerate() {
            let r = row(
                ui,
                ed.panel == Some(i),
                Lead::Dot(t.accent),
                RichText::new(&p.name),
                false,
            )
            .on_hover_text(format!(
                "{} x {} mm, {} device(s){}",
                p.width,
                p.height,
                p.device_tags().len(),
                p.location
                    .as_deref()
                    .and_then(wc_core::panel::location_text)
                    .map(|l| format!(", in +{l}"))
                    .unwrap_or_default()
            ));
            if r.clicked() && ed.panel != Some(i) {
                ed.panel = Some(i);
                ed.panel_pick = None;
                ed.selection.clear();
                ed.view.fit = true;
            }
            r.context_menu(|ui| {
                for a in [Action::ArrangePanel, Action::CopyPanel, Action::DeletePanel] {
                    if ui.button(a.info().label).clicked() {
                        ed.panel = Some(i);
                        out.push(a);
                        ui.close_menu();
                    }
                }
            });
        }
    }
}

/// The Devices panel: every device tag and the pages it is on. With `last` it takes the rest
/// of the column's height, else half of what is left, so the panels under it still show.
pub fn devices(ui: &mut egui::Ui, open: &Open, ed: &mut Editor, out: &mut Vec<Action>, last: bool) {
    let index = open.project.tag_index();
    section(ui, "Devices", Some(index.len()));
    let t = Theme::of(ui.ctx());
    let height = if last {
        f32::INFINITY
    } else {
        ui.available_height() * 0.5
    };
    egui::ScrollArea::vertical()
        .id_salt("devices")
        .max_height(height)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (tag, uses) in index {
                let pages: Vec<String> = uses
                    .iter()
                    .filter_map(|(page_id, _)| open.project.page(page_id).map(|p| p.number.clone()))
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let selected = ed.selection.iter().any(|sel| match sel {
                    Selection::Symbol(id) => uses.iter().any(|(_, item)| item == id),
                    _ => false,
                }) && uses
                    .iter()
                    .any(|(pid, _)| open.project.pages.get(ed.page).is_some_and(|p| &p.id == pid));
                let r = row(ui, selected, Lead::Dot(t.muted), RichText::new(tag.to_string()), true)
                    .on_hover_text(format!("On page {}", pages.join(", ")));
                if r.clicked()
                    && let Some((page_id, item)) = uses.first()
                    && let Some(i) = open.project.pages.iter().position(|p| &p.id == page_id)
                {
                    show_device(ed, i, item);
                }
                // A terminal's strip can have its markers exported on their own.
                if let Some(strip) = terminal_strip_of(open, &tag, &uses) {
                    r.context_menu(|ui| {
                        if ui.button(format!("Export markers of {strip}...")).clicked() {
                            ed.marking_strip = Some(strip.clone());
                            out.push(Action::ExportWagoMarking);
                            ui.close_menu();
                        }
                    });
                }
            }
        });
}

/// The strip a terminal tag belongs to, named as the terminal plan names it (`-X1` of
/// `-X1.3`; a terminal tagged with only its strip is that strip), or `None` when no use of the
/// tag is a terminal.
pub fn terminal_strip_of(open: &Open, tag: &DeviceTag, uses: &[(String, String)]) -> Option<String> {
    let terminal = uses.iter().any(|(page, item)| {
        open.project
            .page(page)
            .and_then(|p| p.symbol(item))
            .and_then(|s| open.symbols.get(&s.symbol))
            .is_some_and(|y| y.role == wc_core::symbol::SymbolRole::Terminal)
    });
    if !terminal {
        return None;
    }
    Some(tag.terminal_parts().0.to_string())
}

pub fn library(ui: &mut egui::Ui, open: &Open, ed: &mut Editor, ps: &mut PanelState) {
    section(ui, "Symbols", Some(open.library.len()));
    ui.add(
        egui::TextEdit::singleline(&mut ps.search)
            .hint_text("🔍  Search symbols")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 5)),
    );
    ui.add_space(2.0);
    egui::ScrollArea::vertical()
        .id_salt("library")
        .max_height(ui.available_height() * 0.45)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let t = Theme::of(ui.ctx());
            for entry in &open.library {
                if !entry.matches(&ps.search) {
                    continue;
                }
                let (id, name) = (&entry.id, &entry.name);
                let picked = ed.place_symbol.as_deref() == Some(id.as_str()) && ed.tool == Tool::Place;
                let vendored = open.symbols.contains_key(id);
                let text = RichText::new(name);
                let lead = Lead::Dot(if vendored { t.accent } else { t.border });
                let whence = if vendored {
                    "In this project"
                } else {
                    "From the library; copied into the project when placed"
                };
                let hover = match entry.description.trim() {
                    "" => format!("{id}\n{whence}"),
                    d => format!("{id}\n{d}\n{whence}"),
                };
                let r = row(ui, picked, lead, if vendored { text } else { text.italics() }, false).on_hover_text(hover);
                if r.clicked() {
                    ed.place_symbol = Some(id.clone());
                    ed.set_tool(Tool::Place);
                    ed.wire = None;
                }
            }
        });
}

/// A click on a device in the Devices list: its page is shown (a panel layout shown closes, as
/// from the Pages list) with symbol `item` selected.
fn show_device(ed: &mut Editor, page: usize, item: &str) {
    ed.show_page(page);
    ed.select_only(Selection::Symbol(item.to_owned()));
    ed.view.fit = true;
}

fn load_buffers(open: &Open, ed: &Editor, ps: &mut PanelState) {
    let one = ed.one().cloned();
    let key = one.clone().map(|s| (ed.page, s));
    if ps.loaded_for == key {
        return;
    }
    ps.loaded_for = key;
    ps.tag_error = None;
    let Some(page) = open.project.pages.get(ed.page) else {
        return;
    };
    match &one {
        Some(Selection::Symbol(id)) => {
            let tag = page.symbol(id).and_then(|s| s.tag.clone());
            ps.tag = tag.as_ref().map(ToString::to_string).unwrap_or_default();
            let device = tag
                .and_then(|t| open.project.devices.get(&t).cloned())
                .unwrap_or_default();
            ps.description = device.description;
            ps.props = device.properties.into_iter().collect();
            ps.part_error = None;
        }
        Some(Selection::Wire(id)) => {
            let w = page.wires.iter().find(|w| &w.id == id);
            ps.number = w.and_then(|w| w.number.clone()).unwrap_or_default();
            ps.potential = w.and_then(|w| w.potential.clone()).unwrap_or_default();
            let c = w.and_then(|w| w.cable.clone());
            ps.cable = c.as_ref().map(|c| c.cable.to_string()).unwrap_or_default();
            ps.core = c.map(|c| c.core).unwrap_or_default();
            ps.cable_error = None;
        }
        Some(Selection::Graphic(i)) => {
            if let Some(Shape::Text { text, height, .. }) = page.graphics.get(*i) {
                ps.text = text.clone();
                ps.text_height = *height;
            }
            ps.shape_in_use.clear();
            ps.shape_touched.clear();
            ps.shape_error = None;
            ps.shape_refused.clear();
        }
        Some(Selection::Cloud(_) | Selection::RevisionTable) | None => {}
    }
}

/// What [`shape_rows`] commits: each field whose edit ended with another value, with that
/// value (each is set on its own), and the fields a value was entered in (typed or dragged,
/// changed or not).
struct ShapeCommit {
    changes: Vec<(usize, f64)>,
    entered: Vec<(usize, f64)>,
}

/// A number typed in a drawing's field, read as egui reads one: spaces ignored, and the minus
/// sign taken for a hyphen.
fn parse_number(text: &str) -> Option<f64> {
    text.split_whitespace()
        .collect::<String>()
        .replace('\u{2212}', "-")
        .parse()
        .ok()
}

/// The fields of a circle, an arc or a polyline (`drawing`, read into the edit buffer except
/// for a field in use). When values are committed (a drag ended, a typed value left its field,
/// the closed box was ticked), the fields that ended, with the drawing as it is now with those
/// of them that changed set. A field only tabbed through, or typed in with text that is not a
/// number, is no change, and a field still in use is left to its own commit.
fn shape_rows(
    ui: &mut egui::Ui,
    ps: &mut PanelState,
    drawing: &Shape,
    slot: (usize, usize, u64),
) -> Option<ShapeCommit> {
    let now = shape_fields(drawing);
    // A draft is for the drawing in its slot: another drawing taking its place drops it.
    if ps.shape_slot != Some(slot) || ps.shape_in_use.len() != now.len() {
        ps.shape_in_use = vec![false; now.len()];
        ps.shape_slot = Some(slot);
    }
    if ps.shape_touched.len() != now.len() {
        ps.shape_touched = vec![false; now.len()];
    }
    let mut draft = ps.shape.as_ref().map(shape_fields).unwrap_or_default();
    let mut base = ps.shape_base.as_ref().map(shape_fields).unwrap_or_default();
    if draft.len() != now.len() || base.len() != now.len() {
        (draft, base) = (now.clone(), now.clone());
    }
    for (((d, b), n), used) in draft.iter_mut().zip(base.iter_mut()).zip(&now).zip(&ps.shape_in_use) {
        if !used {
            (*d, *b) = (*n, *n);
        }
    }
    let mut shape = drawing.clone();
    set_shape_fields(&mut shape, &draft);
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    // Text typed, pasted or deleted, or a value stepped with an arrow key, this frame (it goes
    // to the field with focus; egui steps a value only for an arrow with no modifier). A field
    // left without any is no entry, even when egui reads its rounded text back as another number.
    let typing = ui.input(|i| {
        i.events.iter().any(|e| match e {
            egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => true,
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => match key {
                egui::Key::Backspace | egui::Key::Delete => true,
                egui::Key::ArrowUp | egui::Key::ArrowDown => modifiers.is_none(),
                _ => false,
            },
            _ => false,
        })
    });
    let mut ended = vec![false; now.len()];
    let mut in_use = vec![false; now.len()];
    let mut entered = vec![false; now.len()];
    let touched = &mut ps.shape_touched;
    let mut field = 0;
    let mut num = |ui: &mut egui::Ui, label: &str, v: &mut f64, suffix: &str| {
        ui.label(label);
        // Typed text is read when it leaves the field, not as it is typed: a number typed and
        // then spoiled ("7x") is no value, rather than its last good prefix.
        let read = std::cell::Cell::new(None);
        let r = ui.add(
            egui::DragValue::new(v)
                .speed(0.1)
                .max_decimals(SHAPE_DECIMALS)
                .update_while_editing(false)
                .custom_parser(|text| {
                    let v = parse_number(text);
                    read.set(Some(v.is_some()));
                    v
                })
                .suffix(suffix),
        );
        ui.end_row();
        let done = r.drag_stopped() || r.lost_focus();
        if let Some(e) = ended.get_mut(field) {
            *e = done;
        }
        // A value is entered when the field was typed in or dragged and what it holds is a
        // number; tabbing through it, or text that is no number, enters none.
        if let Some(t) = touched.get_mut(field) {
            // Text typed and entered in one frame is applied as the field loses focus.
            if r.changed() && (r.has_focus() || r.dragged() || (r.lost_focus() && !escape && typing)) {
                *t = true;
            }
            if done {
                if let Some(en) = entered.get_mut(field) {
                    *en = *t && read.get() != Some(false);
                }
                *t = false;
            }
        }
        // A field still in use, also one focus just moved to as another one ended.
        if let Some(u) = in_use.get_mut(field) {
            *u = (r.has_focus() || r.dragged()) && !done;
        }
        field += 1;
    };
    let mut typed: Option<Vec<f64>> = None;
    match &mut shape {
        Shape::Circle { center, radius, .. } => {
            num(ui, "Centre X", &mut center.x, " mm");
            num(ui, "Centre Y", &mut center.y, " mm");
            num(ui, "Radius", radius, " mm");
        }
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => {
            num(ui, "Centre X", &mut center.x, " mm");
            num(ui, "Centre Y", &mut center.y, " mm");
            num(ui, "Radius", radius, " mm");
            num(ui, "Start angle", start, "°");
            num(ui, "End angle", end, "°");
        }
        Shape::Polyline { points, closed, .. } => {
            ui.label("Points");
            ui.label(points.len().to_string());
            ui.end_row();
            ui.label("Closed");
            let can = *closed || points.len() >= 3;
            let r = ui
                .add_enabled(can, egui::Checkbox::without_text(closed))
                .on_disabled_hover_text("A polyline needs three points or more to close.");
            ui.end_row();
            if let Some(e) = ended.first_mut() {
                *e = r.changed();
            }
            if let Some(en) = entered.first_mut() {
                *en = r.changed();
            }
        }
        Shape::Picture { .. } => {
            let mut v = shape_fields(&shape);
            if let [x, y, w, h] = v.as_mut_slice() {
                num(ui, "X", x, " mm");
                num(ui, "Y", y, " mm");
                num(ui, "Width", w, " mm");
                num(ui, "Height", h, " mm");
            }
            set_shape_fields(&mut shape, &v);
            // The fields as typed: read back from the box, a negative Width or Height would
            // come back as its size, the box the other way round.
            typed = Some(v);
        }
        _ => {}
    }
    let mut draft = typed.unwrap_or_else(|| shape_fields(&shape));
    ps.shape_in_use = in_use;
    let fields: Vec<usize> = ended.iter().enumerate().filter_map(|(k, &e)| e.then_some(k)).collect();
    if fields.is_empty() {
        ps.shape = Some(shape);
        ps.shape_base = Some(with_fields(drawing, &base));
        return None;
    }
    // Escape drops what was entered in the fields it ended (an arrow key may already have
    // changed one).
    if escape {
        for (k, (d, b)) in draft.iter_mut().zip(&base).enumerate() {
            if ended.get(k).copied().unwrap_or(false) {
                *d = *b;
            }
        }
        ps.shape = Some(with_fields(drawing, &draft));
        ps.shape_base = Some(with_fields(drawing, &base));
        return None;
    }
    let mut changes = Vec::new();
    for (k, ((d, b), e)) in draft.iter().zip(base.iter_mut()).zip(&ended).enumerate() {
        if !e {
            continue;
        }
        // Not within reach of the shown value (a number that is not finite included).
        let shown = (d - *b).abs() <= SAME_VALUE;
        if !shown {
            changes.push((k, *d));
        }
        // What was entered is the baseline now.
        *b = *d;
    }
    ps.shape = Some(with_fields(drawing, &draft));
    ps.shape_base = Some(with_fields(drawing, &base));
    let entered = fields
        .iter()
        .copied()
        .filter(|&k| entered.get(k).copied().unwrap_or(false))
        .filter_map(|k| Some((k, *draft.get(k)?)))
        .collect();
    Some(ShapeCommit { changes, entered })
}

/// Decimals shown in a drawing's fields (egui may show fewer for a large value): the text
/// read back from a field left untouched is the value it showed to within [`SAME_VALUE`].
const SHAPE_DECIMALS: usize = 6;
/// A field whose value moved less than this (a ten-thousandth of a millimetre or a degree) from
/// what it showed was not changed.
const SAME_VALUE: f64 = 1e-4;

/// The values [`shape_rows`] shows for a drawing, in its order: a circle's centre x, centre y
/// and radius; an arc's, then its start and end angle; a polyline's closed box (1 when ticked).
fn shape_fields(s: &Shape) -> Vec<f64> {
    match s {
        Shape::Circle { center, radius, .. } => vec![center.x, center.y, *radius],
        Shape::Arc {
            center,
            radius,
            start,
            end,
        } => vec![center.x, center.y, *radius, *start, *end],
        Shape::Polyline { closed, .. } => vec![if *closed { 1.0 } else { 0.0 }],
        // Its box whichever way round it is stored: left, top, width, height.
        Shape::Picture { min, max, .. } => vec![
            min.x.min(max.x),
            min.y.min(max.y),
            (max.x - min.x).abs(),
            (max.y - min.y).abs(),
        ],
        _ => Vec::new(),
    }
}

/// Set `s`'s fields from `v`, in [`shape_fields`]' order.
fn set_shape_fields(s: &mut Shape, v: &[f64]) {
    match (s, v) {
        (Shape::Circle { center, radius, .. }, [x, y, r]) => {
            (center.x, center.y, *radius) = (*x, *y, *r);
        }
        (
            Shape::Arc {
                center,
                radius,
                start,
                end,
            },
            [x, y, r, a, b],
        ) => {
            (center.x, center.y, *radius, *start, *end) = (*x, *y, *r, *a, *b);
        }
        (Shape::Polyline { closed, .. }, [c]) => *closed = *c != 0.0,
        (Shape::Picture { min, max, .. }, [x, y, w, h]) => {
            *min = wc_core::geom::Point::new(*x, *y);
            *max = wc_core::geom::Point::new(x + w, y + h);
        }
        _ => {}
    }
}

/// A picture's fields (`v`, as [`shape_fields`] lists them) with the other side scaled to
/// match when its Width (field 2) or Height (field 3) is set to `to`, keeping its proportions.
/// A side of no size has no proportions to keep.
fn keep_proportions(v: &mut [f64], field: usize, to: f64) {
    let [_, _, w, h] = v else {
        return;
    };
    if !(*w > 0.0 && *h > 0.0) {
        return;
    }
    match field {
        2 => *h *= to / *w,
        3 => *w *= to / *h,
        _ => {}
    }
}

/// `s` with its fields set from `v`.
fn with_fields(s: &Shape, v: &[f64]) -> Shape {
    let mut out = s.clone();
    set_shape_fields(&mut out, v);
    out
}

/// The selected black box's size and connection points, changed together with Apply as one
/// undo step ([`Open::edit_black_box`]).
fn black_box_section(
    ui: &mut egui::Ui,
    open: &mut Open,
    ed: &mut Editor,
    ps: &mut PanelState,
    page: usize,
    id: &str,
    t: &Theme,
) {
    use crate::black_box_tool::BoxEdit;
    let Some(sym) = open
        .project
        .pages
        .get(page)
        .and_then(|p| p.symbol(id))
        .and_then(|s| open.symbols.get(&s.symbol))
    else {
        return;
    };
    let key = (page, id.to_owned(), sym.hash());
    if ps.black_box.as_ref().map(|(k, _)| k) != Some(&key) {
        ps.black_box = BoxEdit::load(sym).map(|f| (key.clone(), f));
    }
    let Some((_, form)) = ps.black_box.as_mut() else {
        return;
    };
    ui.add_space(6.0);
    subsection(ui, "Black box");
    // The fields belong to this box: a value half typed for another box is not carried over.
    let done = ui
        .push_id(&key, |ui| black_box_form(ui, open, ed, form, page, id, t))
        .inner;
    if done {
        ps.black_box = None;
    }
}

/// A size field of the black box form. A loaded size outside 1-5000 mm is kept until the user
/// types or drags a new one: egui clamps a field's value to its range whenever the field loses
/// focus, even untouched, so the range is applied here, to changes only.
fn box_size_field(ui: &mut egui::Ui, value: &mut f64) {
    let before = *value;
    // Shown in full, so that leaving the field untouched reads back the very same number.
    let r = ui.add(
        egui::DragValue::new(value)
            .speed(0.5)
            .suffix(" mm")
            .custom_formatter(|v, _| format!("{v}")),
    );
    if r.changed() && *value != before {
        *value = value.clamp(1.0, 5000.0);
    }
}

/// Whether the black box form of the box `id` on page `page` is the one the Properties panel
/// shows now: that box alone is selected on the page shown, with no panel layout open. A form
/// left behind when another item was picked is kept for when the box is picked again, but it
/// is neither applied by a save nor counted as refused (#1019).
fn black_box_form_shown(ed: &Editor, page: usize, id: &str) -> bool {
    ed.panel.is_none() && ed.page == page && matches!(ed.selection.as_slice(), [Selection::Symbol(s)] if s == id)
}

/// Whether the black box form shown holds a change that [`apply_black_box_draft`] refused: it
/// stays in the form, with its reason, for the person to correct.
pub fn black_box_draft_refused(ps: &PanelState, ed: &Editor) -> bool {
    ps.black_box.as_ref().is_some_and(|((page, id, _), form)| {
        form.error.is_some() && form.changed() && black_box_form_shown(ed, *page, id)
    })
}

/// Whether the black box form shown holds a change [`apply_black_box_draft`] would apply: the
/// box is still selected, the form was changed, and the box's symbol is still the one the
/// form was read from.
pub fn black_box_draft_applies(open: &Open, ps: &PanelState, ed: &Editor) -> bool {
    ps.black_box.as_ref().is_some_and(|((page, id, hash), form)| {
        black_box_form_shown(ed, *page, id)
            && form.changed()
            && open
                .project
                .pages
                .get(*page)
                .and_then(|p| p.symbol(id))
                .and_then(|s| open.symbols.get(&s.symbol))
                .is_some_and(|sym| &sym.hash() == hash)
    })
}

/// Whether the black box form shown holds a change not in the project: one
/// [`apply_black_box_draft`] would apply, or one it refused. Closing the window or opening
/// another project asks about it as about other unsaved changes (#1024).
pub fn black_box_draft_pending(open: &Open, ps: &PanelState, ed: &Editor) -> bool {
    black_box_draft_refused(ps, ed) || black_box_draft_applies(open, ps, ed)
}

/// Apply the black box form shown in the Properties panel when it has changes not applied yet
/// (a form of a box no longer selected is left alone),
/// as its Apply button does (one undo step): called before the project is saved (#932). A form
/// read for another version of the box (after an Undo, say) is left alone, as the panel reads
/// it again. Returns what to check after the change went in (`Ok(Some)`), or why it was refused
/// (`Err`), which the form also shows.
pub fn apply_black_box_draft(open: &mut Open, ed: &mut Editor, ps: &mut PanelState) -> Result<Option<String>, String> {
    if !black_box_draft_applies(open, ps, ed) {
        return Ok(None);
    }
    let Some(((page, id, _), form)) = ps.black_box.as_mut() else {
        return Ok(None);
    };
    match apply_box_form(open, ed, form, *page, id) {
        Ok(warnings) => {
            ps.black_box = None;
            Ok((!warnings.is_empty()).then(|| format!("Black box changed. Check: {}.", warnings.join("; "))))
        }
        Err(e) => {
            form.error = Some(e.clone());
            Err(format!("The black box was not changed: {e}"))
        }
    }
}

/// The black box form shown, for tests that type in it.
#[cfg(test)]
pub(crate) fn black_box_form_mut(ps: &mut PanelState) -> Option<&mut crate::black_box_tool::BoxEdit> {
    ps.black_box.as_mut().map(|(_, f)| f)
}

/// Apply the black box form to the box `id` on `page` as one undo step, for its Apply button
/// and before a save: the warnings, or why it was refused. A wire being drawn from a point the
/// change removed or renamed is dropped, as it could no longer be drawn.
fn apply_box_form(
    open: &mut Open,
    ed: &mut Editor,
    form: &crate::black_box_tool::BoxEdit,
    page: usize,
    id: &str,
) -> Result<Vec<String>, String> {
    let symbol_id = open
        .project
        .pages
        .get(page)
        .and_then(|p| p.symbol(id))
        .map(|placed| placed.symbol.clone())
        .unwrap_or_default();
    let (pins, renamed, removed) = (form.pins(), form.renamed(), form.removed());
    let warnings = open.edit_black_box(page, id, (form.width, form.height), &pins, &renamed, &removed)?;
    // A wire being drawn from a point of the box that was renamed, moved or taken off, or
    // whose name another point took (also a new point just like the one taken off), would be
    // saved on a stale point: it is dropped, as the assistant's black box edit does. So is one
    // whose start no longer resolves at all.
    let point_changed =
        |pin: &str| crate::black_box_tool::point_changed(pin, form.old_pins(), &pins, &renamed, &removed);
    let shown = open.project.pages.get(ed.page);
    let lost = ed.wire.as_ref().is_some_and(|(start, _)| {
        let changed = matches!(
            start,
            wc_core::Endpoint::Pin { item, pin }
                if shown.and_then(|p| p.symbol(item)).is_some_and(|s| s.symbol == symbol_id)
                    && point_changed(pin)
        );
        changed || shown.is_some_and(|pg| open.end_pos(pg, start).is_none())
    });
    if lost {
        ed.wire = None;
    }
    Ok(warnings)
}

/// The fields of the black box form; `true` when it is done with (applied or reset).
fn black_box_form(
    ui: &mut egui::Ui,
    open: &mut Open,
    ed: &mut Editor,
    form: &mut crate::black_box_tool::BoxEdit,
    page: usize,
    id: &str,
    t: &Theme,
) -> bool {
    use crate::black_box_tool::side_label;
    use wc_core::BoxSide;
    egui::Grid::new("box-size")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Width");
            box_size_field(ui, &mut form.width);
            ui.end_row();
            ui.label("Height");
            box_size_field(ui, &mut form.height);
            ui.end_row();
        });
    ui.label(RichText::new("Connection points: name, edge and mm along it").color(t.muted));
    let mut remove = None;
    egui::Grid::new("box-pins")
        .num_columns(4)
        .spacing([6.0, 4.0])
        .show(ui, |ui| {
            for (i, row) in form.rows.iter_mut().enumerate() {
                ui.add(egui::TextEdit::singleline(&mut row.name).desired_width(48.0));
                egui::ComboBox::from_id_salt(("box-side", i))
                    .width(70.0)
                    .selected_text(side_label(row.side))
                    .show_ui(ui, |ui| {
                        for side in [BoxSide::Top, BoxSide::Bottom, BoxSide::Left, BoxSide::Right] {
                            ui.selectable_value(&mut row.side, side, side_label(side));
                        }
                    });
                ui.add(egui::DragValue::new(&mut row.offset).speed(0.5).suffix(" mm"));
                if ui.small_button("\u{2715}").on_hover_text("Remove this point").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        form.rows.remove(i);
    }
    let (mut apply, mut reset) = (false, false);
    ui.horizontal(|ui| {
        if ui.small_button("+ Point").clicked() {
            form.add_row();
        }
        let changed = form.changed();
        apply = ui.add_enabled(changed, egui::Button::new("Apply")).clicked();
        reset = ui.add_enabled(changed, egui::Button::new("Reset")).clicked();
    });
    if reset {
        return true;
    }
    if apply {
        match apply_box_form(open, ed, form, page, id) {
            Ok(warnings) => {
                ed.message = if warnings.is_empty() {
                    "Black box changed.".into()
                } else {
                    format!("Black box changed. Check: {}.", warnings.join("; "))
                };
                return true;
            }
            Err(e) => form.error = Some(e),
        }
    }
    if let Some(err) = &form.error {
        ui.label(RichText::new(err).color(t.error).small());
    }
    false
}

/// The id of the selected symbol's device tag field.
pub(crate) const TAG_FIELD: &str = "wc.properties.device_tag";

fn committed(r: &egui::Response) -> bool {
    r.lost_focus() || (r.has_focus() && r.ctx.input(|i| i.key_pressed(egui::Key::Enter)))
}

/// How the Pins list of a placed symbol reads: the designations on one line, or, when a pin
/// has a description, one pin a line with its description after the designation (#1875).
fn pin_lines(pins: &[wc_core::symbol::Pin]) -> Vec<String> {
    if pins.iter().all(|p| p.description.is_empty()) {
        let names: Vec<&str> = pins.iter().map(|p| p.name.as_str()).collect();
        return vec![names.join("  ")];
    }
    pins.iter()
        .map(|p| {
            if p.description.is_empty() {
                p.name.clone()
            } else {
                format!("{}  {}", p.name, p.description)
            }
        })
        .collect()
}

pub fn properties(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, ps: &mut PanelState) {
    let t = Theme::of(ui.ctx());
    section(ui, "Properties", None);
    forget_spec_unless_wires(ed, ps);
    if let Some(pi) = ed.panel {
        panel_properties(ui, open, ed, ps, pi);
        return;
    }
    if let Some(refused) = enter_panel_draft(open, ps) {
        ed.message = refused;
    }
    if ed.selection.is_empty()
        && let Some(id) = ed.comment.clone()
    {
        comment_properties(ui, open, ed, ps, &id, &t);
        return;
    }
    if ed.selection.is_empty() {
        // The page and its comments: comments are not part of the page, so they stay usable on
        // a page someone else holds.
        if let Some(p) = open.project.pages.get(ed.page) {
            ui.label(format!("Page {} · {}", p.number, p.title));
            ui.label(RichText::new(format!("{} symbols, {} wires", p.symbols.len(), p.wires.len())).color(t.muted));
        }
        ui.label(RichText::new("Select an item on the sheet to edit it.").color(t.muted));
        return;
    }
    // On a page someone else holds the values are shown, not edited. A value half typed when
    // the page became held is dropped (the fields are read from the project again each frame),
    // and if a field still commits as it loses focus, the change and its undo step are taken back.
    let held = open
        .project
        .pages
        .get(ed.page)
        .is_some_and(|p| ed.held_by.contains_key(&p.id));
    if held {
        ps.loaded_for = None;
        ps.spec_for = Default::default();
        open.without_changes(|open| {
            ui.add_enabled_ui(false, |ui| selection_properties(ui, open, ed, ps, &t));
        });
    } else {
        selection_properties(ui, open, ed, ps, &t);
    }
}

/// The properties of the selected items (not a comment, not nothing).
fn selection_properties(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, ps: &mut PanelState, t: &Theme) {
    load_buffers(open, ed, ps);
    let page_idx = ed.page;
    if ed.selection.len() > 1 {
        let n = ed.selection.len();
        let wires: Vec<String> = ed
            .selection
            .iter()
            .filter_map(|s| match s {
                Selection::Wire(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let symbols: Vec<String> = ed
            .selection
            .iter()
            .filter_map(|s| match s {
                Selection::Symbol(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        if wires.len() == n {
            // Only wires: their section, colour and type can be set together.
            ui.label(format!("{n} wires selected"));
            egui::Grid::new("wires-props")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| spec_rows(ui, open, page_idx, &wires, ps));
            ui.label(RichText::new("A value typed here is set on all of them.").color(t.muted));
        } else {
            ui.label(format!("{n} items selected"));
        }
        if symbols.len() == n {
            jumper_controls(ui, open, page_idx, &symbols);
        }
        ui.label(RichText::new("Move, rotate, mirror, copy or delete them together.").color(t.muted));
        return;
    }
    match ed.one().cloned() {
        None => {
            if let Some(p) = open.project.pages.get(page_idx) {
                ui.label(format!("Page {} · {}", p.number, p.title));
                ui.label(RichText::new(format!("{} symbols, {} wires", p.symbols.len(), p.wires.len())).color(t.muted));
            }
            ui.label(RichText::new("Select an item on the sheet to edit it.").color(t.muted));
        }
        Some(Selection::Symbol(id)) => {
            let Some(placed) = open.project.pages.get(page_idx).and_then(|p| p.symbol(&id)).cloned() else {
                ed.selection.clear();
                return;
            };
            let sym_name = open
                .symbols
                .get(&placed.symbol)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "missing symbol".into());
            jumper_controls(ui, open, page_idx, std::slice::from_ref(&id));
            egui::Grid::new("sym-props")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Symbol");
                    ui.label(sym_name).on_hover_text(&placed.symbol);
                    ui.end_row();
                    ui.label("Device tag");
                    let r = ui.add(egui::TextEdit::singleline(&mut ps.tag).id(egui::Id::new(TAG_FIELD)));
                    if committed(&r) {
                        let new = if ps.tag.trim().is_empty() {
                            Ok(None)
                        } else {
                            DeviceTag::parse(ps.tag.trim()).map(Some)
                        };
                        match new {
                            Ok(tag) if tag != placed.tag => {
                                open.checkpoint();
                                if let Some(tg) = &tag {
                                    open.project.devices.entry(tg.clone()).or_default();
                                }
                                if let Some(s) = open
                                    .project
                                    .pages
                                    .get_mut(page_idx)
                                    .and_then(|p| p.symbols.iter_mut().find(|s| s.id == id))
                                {
                                    s.tag = tag;
                                }
                                ps.tag_error = None;
                                ps.loaded_for = None;
                            }
                            Ok(_) => ps.tag_error = None,
                            Err(e) => ps.tag_error = Some(e.to_string()),
                        }
                    }
                    ui.end_row();
                    if let Some(err) = &ps.tag_error {
                        ui.label("");
                        ui.label(RichText::new(err).color(t.error).small());
                        ui.end_row();
                    }
                    if let Some(tag) = placed.tag.clone() {
                        ui.label("Description");
                        let r = ui.text_edit_singleline(&mut ps.description);
                        if committed(&r)
                            && open.project.devices.get(&tag).map(|d| d.description.as_str())
                                != Some(ps.description.as_str())
                        {
                            open.checkpoint();
                            open.project.devices.entry(tag).or_default().description = ps.description.clone();
                        }
                        ui.end_row();
                    }
                    ui.label("Rotation");
                    let mut rot = placed.rotation;
                    egui::ComboBox::from_id_salt("rot")
                        .selected_text(rotation_label(rot))
                        .show_ui(ui, |ui| {
                            for r in [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270] {
                                ui.selectable_value(&mut rot, r, rotation_label(r));
                            }
                        });
                    if rot != placed.rotation {
                        open.checkpoint();
                        if let Some(s) = open
                            .project
                            .pages
                            .get_mut(page_idx)
                            .and_then(|p| p.symbols.iter_mut().find(|s| s.id == id))
                        {
                            s.rotation = rot;
                        }
                    }
                    ui.end_row();
                    ui.label("Position");
                    ui.label(format!("{:.1}, {:.1} mm", placed.at.x, placed.at.y));
                    ui.end_row();
                });
            if let Some(tag) = placed.tag.clone() {
                device_section(ui, open, ps, &tag, t);
            }
            if open
                .symbols
                .get(&placed.symbol)
                .is_some_and(|s| wc_core::black_box_layout(s).is_some())
            {
                black_box_section(ui, open, ed, ps, page_idx, &id, t);
            } else if let Some(sym) = open.symbols.get(&placed.symbol) {
                ui.add_space(6.0);
                subsection(ui, "Pins");
                for line in pin_lines(&sym.pins) {
                    ui.label(line);
                }
            }
        }
        Some(Selection::Cloud(i)) => {
            let Some(cloud) = open.project.pages.get(page_idx).and_then(|p| p.clouds.get(i)).cloned() else {
                ed.selection.clear();
                return;
            };
            ui.strong("Revision cloud");
            let letters: Vec<String> = open.project.meta.revisions.iter().map(|r| r.letter.clone()).collect();
            let mut chosen = cloud.revision.clone();
            ui.horizontal(|ui| {
                ui.label("Revision");
                egui::ComboBox::from_id_salt("cloud-revision")
                    .selected_text(chosen.as_str())
                    .show_ui(ui, |ui| {
                        for l in &letters {
                            ui.selectable_value(&mut chosen, l.clone(), l.as_str());
                        }
                    });
            });
            if chosen != cloud.revision {
                open.set_cloud_revision(page_idx, i, &chosen);
            }
            if let Some(r) = open.project.cloud_revision(&cloud.revision) {
                ui.label(RichText::new(format!("{} {}", r.date, r.text)).color(t.muted));
            } else {
                ui.colored_label(t.warning, format!("No revision {} in the project.", cloud.revision));
            }
            ui.label(RichText::new("Drag to move it; Delete takes it off.").color(t.muted));
        }
        Some(Selection::RevisionTable) => {
            ui.strong("Revision table");
            ui.label(format!("{} revisions", open.project.meta.revisions.len()));
            ui.label(
                RichText::new(
                    "Drag to move it; Delete takes it off the page. Revisions are listed in File → Project \
                     properties.",
                )
                .color(t.muted),
            );
        }
        Some(Selection::Graphic(i)) => {
            let Some(g) = open
                .project
                .pages
                .get(page_idx)
                .and_then(|p| p.graphics.get(i))
                .cloned()
            else {
                ed.selection.clear();
                return;
            };
            let kind = match &g {
                Shape::Line { .. } => "Line",
                Shape::Polyline { .. } => "Polyline",
                Shape::Mask { .. } => "Mask",
                Shape::Rect { .. } => "Rectangle",
                Shape::Picture { .. } => "Picture",
                Shape::Circle { .. } => "Circle",
                Shape::Arc { .. } => "Arc",
                Shape::Text { .. } => "Text",
                Shape::Dimension { .. } => "Dimension",
            };
            // The fields are this drawing's: one being typed in when another is selected goes
            // with its drawing, not into the same field of the next one. Drawings carry no id, so
            // the one at this index is taken for another when a drawing before it changes, or
            // when the page has fewer drawings (one deleted, this one maybe): the fields then
            // read it afresh and lose what was being typed. One appended after it leaves them be.
            let graphics = open
                .project
                .pages
                .get(page_idx)
                .map(|p| p.graphics.as_slice())
                .unwrap_or_default();
            let count = graphics.len();
            let before = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                format!("{:?}", graphics.get(..i).unwrap_or_default()).hash(&mut h);
                h.finish()
            };
            // A drawing of another kind in its place is another drawing too.
            let kind_now = std::mem::discriminant(&g);
            let same = matches!(ps.drawing_seen, Some((p, j, h, n, k))
                if p == page_idx && j == i && h == before && count >= n && k == kind_now);
            if !same {
                ps.drawing_gen += 1;
                if let Shape::Text { text, height, .. } = &g {
                    ps.text = text.clone();
                    ps.text_height = *height;
                }
                ps.shape = None;
                ps.shape_base = None;
                ps.shape_in_use.clear();
                ps.shape_touched.clear();
                ps.shape_error = None;
                ps.shape_refused.clear();
            }
            ps.drawing_seen = Some((page_idx, i, before, count, kind_now));
            let shown = ps.drawing_gen;
            ui.push_id(("gfx-props", page_idx, i, shown), |ui| {
                egui::Grid::new("gfx-props")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Drawing");
                        ui.label(kind);
                        ui.end_row();
                        if let Shape::Picture { file, .. } = &g {
                            ui.label("File");
                            ui.label(file);
                            ui.end_row();
                        }
                        if let Shape::Text { at, .. } = &g {
                            ui.label("Text");
                            let r = ui.text_edit_singleline(&mut ps.text);
                            ui.end_row();
                            ui.label("Height");
                            let h = ui.add(
                                egui::DragValue::new(&mut ps.text_height)
                                    .range(0.5..=50.0)
                                    .speed(0.1)
                                    .suffix(" mm"),
                            );
                            ui.end_row();
                            if committed(&r) || h.drag_stopped() || h.lost_focus() {
                                if ps.text.trim().is_empty() {
                                    // An empty text would vanish; put the old one back.
                                    ps.loaded_for = None;
                                } else {
                                    open.set_text(page_idx, i, ps.text.trim(), ps.text_height);
                                }
                            }
                            ui.label("Position");
                            ui.label(format!("{:.1}, {:.1} mm", at.x, at.y));
                            ui.end_row();
                        } else if matches!(
                            g,
                            Shape::Circle { .. } | Shape::Arc { .. } | Shape::Polyline { .. } | Shape::Picture { .. }
                        ) {
                            let picture = matches!(g, Shape::Picture { .. });
                            if let Some(c) = shape_rows(ui, ps, &g, (page_idx, i, shown)) {
                                // Each field is set on its own (one undo step each): a field
                                // refused (no radius, an arc of no angle) keeps its reason and
                                // reads the drawing's own value again, and does not take a good
                                // value entered in another field with it.
                                let mut cur = g.clone();
                                let mut refused = Vec::new();
                                for (k, v) in c.changes {
                                    // A negative Width or Height would be read back as the
                                    // box the other way round, of that size: refused instead.
                                    if picture && matches!(k, 2 | 3) && v < 0.0 {
                                        ps.shape_refused
                                            .insert(k, "A picture side must be 1 mm or more.".to_owned());
                                        refused.push(k);
                                        continue;
                                    }
                                    let mut values = shape_fields(&cur);
                                    if picture && !ps.picture_free {
                                        keep_proportions(&mut values, k, v);
                                    }
                                    if let Some(f) = values.get_mut(k) {
                                        *f = v;
                                    }
                                    let next = with_fields(&cur, &values);
                                    match open.set_shape(page_idx, i, next.clone()) {
                                        Ok(_) => cur = next,
                                        Err(why) => {
                                            ps.shape_refused.insert(k, why.to_owned());
                                            refused.push(k);
                                        }
                                    }
                                }
                                // A refused field entered again with a value that is taken (or
                                // changes nothing and would be taken) takes its reason back;
                                // another field doesn't. A value too near the stored one to be a
                                // change is still checked: 0 for a radius of 0.00005 is no radius.
                                for (k, v) in c.entered.iter().filter(|(k, _)| !refused.contains(k)) {
                                    let mut values = shape_fields(&cur);
                                    if let Some(f) = values.get_mut(*k) {
                                        *f = *v;
                                    }
                                    match open.shape_checked(page_idx, i, with_fields(&cur, &values)) {
                                        Ok(_) => {
                                            ps.shape_refused.remove(k);
                                        }
                                        Err(why) => {
                                            ps.shape_refused.insert(*k, why.to_owned());
                                        }
                                    }
                                }
                                let mut why: Vec<&str> = Vec::new();
                                for w in ps.shape_refused.values() {
                                    if !why.contains(&w.as_str()) {
                                        why.push(w);
                                    }
                                }
                                ps.shape_error = (!why.is_empty()).then(|| why.join(" "));
                            }
                            if picture {
                                ui.label("");
                                let mut keep = !ps.picture_free;
                                ui.checkbox(&mut keep, "Keep proportions")
                                    .on_hover_text("Width and Height change together, as dragging the corner does.");
                                ps.picture_free = !keep;
                                ui.end_row();
                            }
                            if let Some(err) = &ps.shape_error {
                                ui.label("");
                                ui.label(RichText::new(err).color(t.error).small());
                                ui.end_row();
                            }
                        } else {
                            for (label, value) in drawing_rows(&g) {
                                ui.label(label);
                                ui.label(value);
                                ui.end_row();
                            }
                        }
                    });
            });
        }
        Some(Selection::Wire(id)) => {
            let Some(wire) = open
                .project
                .pages
                .get(page_idx)
                .and_then(|p| p.wires.iter().find(|w| w.id == id))
                .cloned()
            else {
                ed.selection.clear();
                return;
            };
            egui::Grid::new("wire-props")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Wire number");
                    let r = ui.text_edit_singleline(&mut ps.number);
                    let number = Some(ps.number.trim().to_owned()).filter(|s| !s.is_empty());
                    if committed(&r) && number != wire.number {
                        open.checkpoint();
                        if let Some(w) = open
                            .project
                            .pages
                            .get_mut(page_idx)
                            .and_then(|p| p.wires.iter_mut().find(|w| w.id == id))
                        {
                            w.number = number;
                        }
                    }
                    ui.end_row();
                    ui.label("Potential");
                    let r = ui.text_edit_singleline(&mut ps.potential);
                    let potential = Some(ps.potential.trim().to_owned()).filter(|s| !s.is_empty());
                    if committed(&r) && potential != wire.potential {
                        open.checkpoint();
                        if let Some(w) = open
                            .project
                            .pages
                            .get_mut(page_idx)
                            .and_then(|p| p.wires.iter_mut().find(|w| w.id == id))
                        {
                            w.potential = potential;
                        }
                    }
                    ui.end_row();
                    ui.label("Cable");
                    let cables = open.cables();
                    let r = ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut ps.cable)
                                .hint_text("e.g. -W1")
                                .desired_width(110.0),
                        );
                        let mut picked = false;
                        if !cables.is_empty() {
                            egui::ComboBox::from_id_salt("cables")
                                .selected_text("")
                                .width(18.0)
                                .show_ui(ui, |ui| {
                                    for c in &cables {
                                        if ui.selectable_label(false, c.to_string()).clicked() {
                                            ps.cable = c.to_string();
                                            picked = true;
                                        }
                                    }
                                });
                        }
                        committed(&r) || picked
                    });
                    ui.end_row();
                    ui.label("Core");
                    // The cable type's cores, when the cable's part is one (#2162).
                    let cores = DeviceTag::parse(ps.cable.trim())
                        .map(|tag| open.cable_core_choices(&tag, page_idx, &id))
                        .unwrap_or_default();
                    let rc = ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut ps.core)
                                .hint_text("e.g. 1 or BN")
                                .desired_width(110.0),
                        );
                        let mut picked = false;
                        #[cfg(test)]
                        ps.core_list_rects.clear();
                        if !cores.is_empty() {
                            let list = egui::ComboBox::from_id_salt("cable cores")
                                .selected_text("")
                                .width(18.0)
                                .show_ui(ui, |ui| {
                                    for c in &cores {
                                        let on = c.name.trim().to_uppercase() == ps.core.trim().to_uppercase();
                                        let label = ui.selectable_label(on, core_choice_text(c));
                                        let label = if c.used {
                                            label.on_hover_text("Another wire of this cable is on this core")
                                        } else {
                                            label
                                        };
                                        #[cfg(test)]
                                        ps.core_list_rects.push(label.rect);
                                        if label.clicked() {
                                            picked = pick_core(ps, c);
                                        }
                                    }
                                });
                            #[cfg(test)]
                            ps.core_list_rects.insert(0, list.response.rect);
                            #[cfg(not(test))]
                            let _ = list;
                        }
                        committed(&r) || picked
                    });
                    ui.end_row();
                    if r.inner || rc.inner {
                        commit_wire_cable(open, page_idx, &id, ps);
                    }
                    if let Some(e) = &ps.cable_error {
                        ui.label("");
                        ui.label(RichText::new(e).color(t.error).small());
                        ui.end_row();
                    }
                    spec_rows(ui, open, page_idx, std::slice::from_ref(&id), ps);
                    ui.label("Bends");
                    ui.label(wire.via.len().to_string());
                    ui.end_row();
                    // Estimated from the panel layout both its devices sit on (#1917).
                    ui.label("Length");
                    let length = open
                        .project
                        .pages
                        .get(page_idx)
                        .and_then(|p| wc_core::wire_length::wire_length(&open.project, &p.id, &id));
                    match length {
                        Some(l) => ui
                            .label(format!("{:.0} mm", l.length))
                            .on_hover_text(format!(
                                "Estimated on panel layout {}: from {} into the nearest duct, along the ducts and out to {}.",
                                l.panel, l.from, l.to
                            )),
                        None => ui
                            .label(RichText::new("—").color(t.muted))
                            .on_hover_text("Measured when both its devices sit on one panel layout."),
                    };
                    ui.end_row();
                });
        }
    }
}

/// More parts of the device (auxiliary contact block, marker, end plate), each with a quantity.
fn accessories_section(ui: &mut egui::Ui, open: &mut Open, ps: &mut PanelState, tag: &DeviceTag, t: &Theme) {
    subsection(ui, "Accessories");
    let current: Vec<wc_core::DevicePart> = open
        .project
        .devices
        .get(tag)
        .map(|d| d.accessories.clone())
        .unwrap_or_default();
    let label = |id: &str| {
        open.part_library
            .iter()
            .find(|(p, _)| p == id)
            .map_or_else(|| id.to_owned(), |(_, l)| l.clone())
    };
    // Row edits are noted while drawing and applied after, so no index is shared between lists.
    let mut edit: Option<(usize, i8)> = None;
    for (i, a) in current.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("\u{2212}").on_hover_text("One less").clicked() {
                edit = Some((i, -1));
            }
            ui.label(format!("{} x", a.qty));
            if ui.small_button("+").on_hover_text("One more").clicked() {
                edit = Some((i, 1));
            }
            ui.add(egui::Label::new(label(&a.part)).truncate())
                .on_hover_text(&a.part);
        });
    }
    let mut next = current.clone();
    if let Some((i, step)) = edit
        && let Some(a) = next.get_mut(i)
    {
        if step > 0 {
            a.qty = a.qty.saturating_add(1);
        } else if a.qty > 1 {
            a.qty -= 1;
        } else {
            next.remove(i);
        }
    }
    let mut add = None;
    egui::ComboBox::from_id_salt("accessory")
        .width(ui.available_width().min(240.0))
        .selected_text("Add a part\u{2026}")
        .height(320.0)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut ps.accessory_search).hint_text("Search parts"));
            let q = ps.accessory_search.to_lowercase();
            for (id, l) in &open.part_library {
                if !q.is_empty() && !id.to_lowercase().contains(&q) && !l.to_lowercase().contains(&q) {
                    continue;
                }
                if ui.selectable_label(false, l).on_hover_text(id).clicked() {
                    add = Some(id.clone());
                }
            }
        });
    if let Some(id) = add {
        match next.iter_mut().find(|a| a.part == id) {
            Some(a) => a.qty = a.qty.saturating_add(1),
            None => next.push(wc_core::DevicePart { part: id, qty: 1 }),
        }
    }
    if next != current {
        ps.part_error = open.set_device_accessories(tag, next).err();
    }
    if current.is_empty() {
        ui.label(
            RichText::new("None. Add parts that come with the main part.")
                .color(t.muted)
                .small(),
        );
    }
}

/// A drop-down to pick a part from `library` (id, label), or none, with a search field
/// (`search`) at its top. Shows `current` by its label. Returns the pick, if one was made:
/// `Some(None)` for none.
fn part_picker(
    ui: &mut egui::Ui,
    salt: &str,
    max_width: f32,
    library: &[(String, String)],
    current: Option<&str>,
    search: &mut String,
) -> Option<Option<String>> {
    let label = current.map_or_else(
        || "none".to_owned(),
        |id| {
            library
                .iter()
                .find(|(p, _)| p == id)
                .map_or(id.to_owned(), |(_, l)| l.clone())
        },
    );
    let short: String = if label.chars().count() > 34 {
        format!("{}\u{2026}", label.chars().take(33).collect::<String>())
    } else {
        label
    };
    let mut pick = None;
    egui::ComboBox::from_id_salt(salt)
        .width(ui.available_width().min(max_width))
        .selected_text(short)
        .height(320.0)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(search).hint_text("Search parts"));
            if ui
                .selectable_label(current.is_none(), RichText::new("none").italics())
                .clicked()
            {
                pick = Some(None);
            }
            let q = search.to_lowercase();
            for (id, l) in library {
                if !q.is_empty() && !id.to_lowercase().contains(&q) && !l.to_lowercase().contains(&q) {
                    continue;
                }
                if ui
                    .selectable_label(current == Some(id.as_str()), l)
                    .on_hover_text(id)
                    .clicked()
                {
                    pick = Some(Some(id.clone()));
                }
            }
        });
    pick
}

/// Part and own properties of the selected symbol's device.
fn device_section(ui: &mut egui::Ui, open: &mut Open, ps: &mut PanelState, tag: &DeviceTag, t: &Theme) {
    subsection(ui, "Part");
    let current = open.project.devices.get(tag).and_then(|d| d.part.clone());
    let pick = part_picker(
        ui,
        "part",
        240.0,
        &open.part_library,
        current.as_deref(),
        &mut ps.part_search,
    );
    if let Some(choice) = pick {
        ps.part_error = open.set_device_part(tag, choice.as_deref()).err();
    }
    if let Some(e) = &ps.part_error {
        ui.label(RichText::new(e).color(t.error).small());
    }
    if let Some(part) = current.as_ref().and_then(|id| open.parts.get(id)) {
        let rows = [
            ("Manufacturer", part.manufacturer.as_str()),
            ("Order number", part.order_number.as_str()),
            ("Description", part.description.as_str()),
        ];
        for (k, v) in rows
            .into_iter()
            .chain(part.properties.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        {
            if !v.is_empty() {
                let mut job = egui::text::LayoutJob::default();
                let font = egui::TextStyle::Body.resolve(ui.style());
                job.append(&format!("{k}  "), 0.0, egui::TextFormat::simple(font.clone(), t.muted));
                job.append(v, 0.0, egui::TextFormat::simple(font, ui.visuals().text_color()));
                ui.add(egui::Label::new(job).wrap());
            }
        }
    }

    accessories_section(ui, open, ps, tag, t);

    sync_props(open, ps, tag);
    terminal_type_row(ui, open, ps, tag, t);

    subsection(ui, "Device properties");
    egui::Grid::new("dev-props")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            for (k, v) in &mut ps.props {
                ui.label(k.as_str());
                let r = ui.add(egui::TextEdit::singleline(v).desired_width(140.0));
                if committed(&r) {
                    open.set_device_property(tag, k, v);
                }
                ui.end_row();
            }
            ui.add(
                egui::TextEdit::singleline(&mut ps.new_key)
                    .hint_text("new property")
                    .desired_width(90.0),
            );
            let r = ui.add(
                egui::TextEdit::singleline(&mut ps.new_value)
                    .hint_text("value")
                    .desired_width(140.0),
            );
            if committed(&r) && !ps.new_key.trim().is_empty() && !ps.new_value.trim().is_empty() {
                open.set_device_property(tag, &ps.new_key, &ps.new_value);
                ps.props
                    .push((ps.new_key.trim().to_owned(), ps.new_value.trim().to_owned()));
                ps.new_key.clear();
                ps.new_value.clear();
            }
            ui.end_row();
        });
    ui.label(
        RichText::new("Shared by every symbol with this tag. Clear a value to remove it.")
            .color(t.muted)
            .small(),
    );
}

/// Read the device property rows again when the project changed since they were read: a change
/// made elsewhere (a terminal type renamed in the Library manager, Undo) then shows at once, and
/// a row left with the old value cannot write it back when its field loses focus (#2159
/// review). The project only changes when a field commits, so nothing half typed is lost.
fn sync_props(open: &Open, ps: &mut PanelState, tag: &DeviceTag) {
    let now = open.revision();
    if ps.props_for == Some(now) {
        return;
    }
    ps.props_for = Some(now);
    ps.props = open
        .project
        .devices
        .get(tag)
        .map(|d| d.properties.clone().into_iter().collect())
        .unwrap_or_default();
}

/// Whether a device is a terminal: one of its placed symbols is a terminal symbol, or, for a
/// symbol the project has no copy of, its tag has a terminal level (`-X1.3`), as in the
/// terminal plan.
fn is_terminal_device(open: &Open, tag: &DeviceTag) -> bool {
    open.project
        .pages
        .iter()
        .flat_map(|pg| &pg.symbols)
        .filter(|s| s.tag.as_ref() == Some(tag))
        .any(|s| match open.symbols.get(&s.symbol) {
            Some(y) => y.role == wc_core::symbol::SymbolRole::Terminal,
            None => wc_core::project::is_terminal(tag, None),
        })
}

/// A terminal's type, picked from the project's terminal types on a menu (#2035). Shown for a
/// terminal while the project lists any; the type is the device's Terminal type property, so it
/// is also in the properties below, where it can be typed or cleared.
fn terminal_type_row(ui: &mut egui::Ui, open: &mut Open, ps: &mut PanelState, tag: &DeviceTag, t: &Theme) {
    use wc_core::terminal_type::PROPERTY;
    let types = open.project.meta.terminal_types.clone();
    if types.is_empty() || !is_terminal_device(open, tag) {
        return;
    }
    let current = open
        .project
        .devices
        .get(tag)
        .and_then(|d| d.properties.get(PROPERTY))
        .cloned();
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(PROPERTY).color(t.muted));
        ui.label(current.as_deref().unwrap_or("none"));
        ui.menu_button("▾", |ui| {
            for ty in &types {
                if ui.button(ty).clicked() {
                    pick = Some(ty.clone());
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("Pick one of the project's terminal types (Library manager)");
    });
    if let Some(ty) = pick {
        open.set_device_property(tag, PROPERTY, &ty);
        match ps.props.iter_mut().find(|(k, _)| k == PROPERTY) {
            Some((_, v)) => *v = ty,
            None => ps.props.push((PROPERTY.to_owned(), ty)),
        }
    }
}

/// The page shown has review comments, so the Comments panel has something to show.
pub fn has_page_comments(open: &Open, ed: &Editor) -> bool {
    open.project
        .pages
        .get(ed.page)
        .is_some_and(|p| open.project.page_comments(&p.id).next().is_some())
}

/// The Comments panel: the review comments on the current page, open ones first; clicking one
/// shows it. Shows nothing while the page has none.
pub fn page_comments(ui: &mut egui::Ui, open: &Open, ed: &mut Editor) {
    let t = &Theme::of(ui.ctx());
    let Some(page) = open.project.pages.get(ed.page) else {
        return;
    };
    let mut list: Vec<&wc_core::Comment> = open.project.page_comments(&page.id).collect();
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|c| c.resolved);
    let open_count = list.iter().filter(|c| !c.resolved).count();
    section(ui, "Comments", Some(open_count));
    for c in list {
        let first: String = c.text.lines().next().unwrap_or_default().chars().take(40).collect();
        let text = RichText::new(format!("{}  {first}", c.id));
        let text = if c.resolved { text.color(t.muted) } else { text };
        if row(
            ui,
            false,
            Lead::Dot(if c.resolved { t.muted } else { t.accent }),
            text,
            false,
        )
        .on_hover_text(format!("{} · {}", c.author, wc_core::review::utc_date(c.time)))
        .clicked()
        {
            ed.comment = Some(c.id.clone());
        }
    }
}

/// One review comment: who wrote it and when, the text, the replies, and what can be done
/// with it.
fn comment_properties(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, ps: &mut PanelState, id: &str, t: &Theme) {
    let Some(c) = open.project.comments.iter().find(|c| c.id == id).cloned() else {
        ed.comment = None;
        return;
    };
    let number = open.project.page(&c.page).map(|p| p.number.clone()).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Comment {}", c.id)).strong());
        badge(ui, if c.resolved { "Resolved" } else { "Open" }, t);
    });
    ui.label(RichText::new(format!("Page {number}")).color(t.muted).small());
    ui.add_space(6.0);
    let entry = |ui: &mut egui::Ui, author: &str, time: i64, text: &str| {
        ui.label(
            RichText::new(format!("{author}  ·  {}", wc_core::review::utc_date(time)))
                .color(t.muted)
                .small(),
        );
        ui.add(egui::Label::new(text).wrap());
        ui.add_space(6.0);
    };
    entry(ui, &c.author, c.time, &c.text);
    for r in &c.replies {
        entry(ui, &r.author, r.time, &r.text);
    }
    ui.add(
        egui::TextEdit::multiline(&mut ps.reply)
            .hint_text("Reply")
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!ps.reply.trim().is_empty(), egui::Button::new("Reply"))
            .clicked()
        {
            let mut next = open.project.clone();
            if next
                .reply_to_comment(id, &crate::state::author_name(), crate::state::now_secs(), &ps.reply)
                .is_ok()
            {
                open.checkpoint();
                open.project = next;
                ps.reply.clear();
            }
        }
        let (label, to) = if c.resolved {
            ("Reopen", false)
        } else {
            ("Resolve", true)
        };
        if ui.button(label).clicked() {
            open.checkpoint();
            let _ = open.project.resolve_comment(id, to);
        }
        if ui.button("Delete").clicked() {
            open.checkpoint();
            let _ = open.project.remove_comment(id);
            ed.comment = None;
        }
    });
    ui.add_space(4.0);
    if ui.small_button("Back to the page").clicked() {
        ed.comment = None;
    }
}

fn rotation_label(r: Rotation) -> &'static str {
    match r {
        Rotation::R0 => "0°",
        Rotation::R90 => "90°",
        Rotation::R180 => "180°",
        Rotation::R270 => "270°",
    }
}

/// What was clicked in the status bar.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StatusClicks {
    /// The check while drawing's text: list its problems.
    pub check: bool,
    /// Cancel beside the running work (#2108).
    pub cancel: bool,
}

/// The status bar. `live` is the check while drawing's text, whether a check is pending and
/// whether the last one failed, or `None` when that is off. `busy` is work running on a worker
/// thread (Archive project, Unarchive: #2093) and whether it can still be cancelled, shown
/// first with a spinner and a Cancel button (#2108), also with no project open.
pub fn status_bar(
    ui: &mut egui::Ui,
    open: Option<&Open>,
    ed: &Editor,
    live: Option<(String, bool, bool)>,
    busy: Option<(&str, bool)>,
) -> StatusClicks {
    let mut clicks = StatusClicks::default();
    let t = Theme::of(ui.ctx());
    let sep = |ui: &mut egui::Ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(1.0, 14.0), egui::Sense::hover());
        ui.painter().line_segment(
            [r.center_top(), r.center_bottom()],
            egui::Stroke::new(1.0_f32, t.border),
        );
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if let Some((busy, can_cancel)) = busy {
            ui.spinner();
            // A long archive path is cut short, so the rest of the bar keeps its room.
            let room = (ui.available_width() * 0.25).max(80.0);
            ui.scope(|ui| {
                ui.set_max_width(room);
                ui.add(egui::Label::new(RichText::new(busy).color(t.accent)).truncate())
                    .on_hover_text(busy);
            });
            let cancel = ui
                .add_enabled(can_cancel, egui::Button::new("Cancel").small())
                .on_hover_text("Stop it and remove what it wrote: an archive leaves the zip already there as it was");
            clicks.cancel = cancel.clicked();
            sep(ui);
        }
        if open.is_none() {
            ui.label(RichText::new("No project open").color(t.muted));
            return;
        }
        let tool = match ed.tool {
            Tool::Select => "Select",
            Tool::Place => "Place symbol",
            Tool::Wire => "Draw wire",
            Tool::Text => "Text",
            Tool::Comment => "Comment",
            Tool::BlackBox => "Black box",
            Tool::Line => "Line",
            Tool::Rect => "Rectangle",
            Tool::Circle => "Circle",
            Tool::Arc => "Arc",
            Tool::Polyline => "Polyline",
            Tool::Dimension => "Dimension",
            Tool::Cloud => "Revision cloud",
            Tool::RevisionTable => "Revision table",
        };
        // The current tool as an accent pill.
        let g = ui
            .painter()
            .layout_no_wrap(tool.to_string(), crate::theme::strong(11.5), t.accent);
        let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + 16.0, 18.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 9.0, t.accent_soft);
        ui.painter().galley(r.center() - g.size() / 2.0, g, t.accent);
        sep(ui);
        let coords = match ed.cursor {
            Some(c) => format!("X {:>6.1}   Y {:>6.1}  mm", c.x, c.y),
            None => "X      –   Y      –  mm".to_string(),
        };
        ui.label(RichText::new(coords).monospace().color(t.muted));
        sep(ui);
        ui.label(RichText::new(format!("{:.0} %", ed.view.zoom / 3.78 * 100.0)).color(t.muted));
        sep(ui);
        // The right-hand texts are drawn first so the message gets only the space between,
        // cut short with "…" (the whole text on hover) rather than running under them.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(o) = open {
                if let Some((mut text, pending, failed)) = live {
                    let errors = ed.live.iter().any(|f| f.severity == wc_report::Severity::Error);
                    let warnings = ed.live.iter().any(|f| f.severity == wc_report::Severity::Warning);
                    let c = if errors || failed {
                        t.error
                    } else if warnings {
                        t.warning
                    } else {
                        t.muted
                    };
                    if pending {
                        text.push_str(" …");
                    }
                    let r = ui
                        .add(egui::Label::new(RichText::new(text).color(c)).sense(egui::Sense::click()))
                        .on_hover_text("Problems the check found after the last edit: click to list them");
                    clicks.check = r.clicked();
                    if !o.branch.is_empty() {
                        sep(ui);
                    }
                }
                if !o.branch.is_empty() {
                    // A long branch name is cut short, so the status message keeps room of its own.
                    ui.scope(|ui| {
                        ui.set_max_width(160.0);
                        ui.add(egui::Label::new(RichText::new(&o.branch).monospace().color(t.text)).truncate())
                            .on_hover_text(&o.branch);
                    });
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    crate::icons::paint(ui.painter(), r, crate::icons::Icon::Branch, t.muted, t.accent);
                }
                if o.dirty {
                    sep(ui);
                    ui.label(RichText::new("Unsaved changes").color(t.warning));
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, t.warning);
                } else {
                    sep(ui);
                    ui.label(RichText::new("Saved").color(t.muted));
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, t.success);
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&ed.message).color(t.muted)).truncate());
            });
        });
    });
    clicks
}

/// A file the panel layout attaches to a device's part, picked once the panel is drawn (the
/// file picker, or the path typed where none can open).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attach {
    /// The maker's DXF outline drawing.
    Footprint,
    /// The maker's STEP model, for its size.
    Model,
}

impl Attach {
    /// The picker's title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Footprint => "Footprint drawing",
            Self::Model => "3D model",
        }
    }

    /// The kind of file the picker shows.
    pub fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Footprint => ("DXF drawings", &["dxf"]),
            Self::Model => ("STEP models", &["step", "stp", "STEP", "STP"]),
        }
    }

    /// Store `file` with `part` in its library: what was done, or why not.
    pub fn apply(self, open: &mut Open, part: &str, file: &std::path::Path) -> String {
        match self {
            Self::Footprint => open.attach_footprint(part, file),
            Self::Model => open.attach_model(part, file),
        }
        .unwrap_or_else(|e| e)
    }
}

/// The smallest and largest mounting plate side, in mm, that the panel layout fields and the
/// assistant take.
pub(crate) const PLATE_SIDE: std::ops::RangeInclusive<f64> = 10.0..=10_000.0;

/// Refuses a plate `width` x `height` with a side outside [`PLATE_SIDE`].
pub(crate) fn check_plate_size(width: f64, height: f64) -> Result<(), String> {
    if PLATE_SIDE.contains(&width) && PLATE_SIDE.contains(&height) {
        Ok(())
    } else {
        Err(format!(
            "The plate width and height must be {} to {} mm, got {width} x {height} mm.",
            PLATE_SIDE.start(),
            PLATE_SIDE.end()
        ))
    }
}

/// The devices with a part that could go on the plate but are not on it, nor on another of the
/// project's layouts: door-mounted ones on a door, the others on a mounting plate, and of the plate's location when it has one. Each with
/// its label, the tag and the part's size.
fn not_on_plate(open: &Open, panel: &wc_core::panel::Panel) -> Vec<(wc_core::DeviceTag, String)> {
    let placed: std::collections::BTreeSet<wc_core::DeviceTag> = open
        .project
        .panels
        .iter()
        .chain(std::iter::once(panel))
        .flat_map(wc_core::panel::Panel::device_tags)
        .collect();
    open.project
        .devices
        .iter()
        .filter(|(tag, _)| !placed.contains(*tag) && panel.takes(tag))
        .filter_map(|(tag, d)| {
            let part = open.parts.get(d.part.as_ref()?)?;
            // A door takes the door-mounted parts, a mounting plate the others.
            (wc_core::panel::on_door(part) == panel.door).then(|| {
                let size =
                    wc_core::panel::part_size(part).map_or_else(|| "no size".to_owned(), |(w, h)| format!("{w} x {h}"));
                (tag.clone(), format!("{tag}  ({size})"))
            })
        })
        .collect()
}

/// The panel layout fields, in order: name, plate width, plate height, enclosure, location.
const PANEL_FIELDS: [&str; 5] = ["Name", "Plate width", "Plate height", "Enclosure", "Location"];

/// One panel layout field: what it shows, and whether it was typed in since it was last read
/// from the project or entered.
#[derive(Default, Clone, Debug, PartialEq)]
struct PanelField {
    text: String,
    edited: bool,
}

/// Enter `text` in field `field` (of [`PANEL_FIELDS`]) of the panel layout `id`, as one undo
/// step when it changes the panel; a value that is not taken is refused with the reason.
fn enter_panel_field(open: &mut Open, id: &str, field: usize, text: &str) -> Result<(), String> {
    let Some(mut changed) = open.project.panels.iter().find(|p| p.id == id).cloned() else {
        return Ok(());
    };
    let text = text.trim();
    if field == 0 {
        if text.is_empty() {
            return Err("A panel layout needs a name.".into());
        }
        changed.name = text.to_owned();
    } else if field == 3 {
        // The enclosure, `600x800x250`; empty takes it away.
        changed.enclosure = if text.is_empty() {
            None
        } else {
            Some(wc_core::panel::Enclosure::parse(text).map_err(|why| format!("Enclosure: {why}."))?)
        };
    } else if field == 4 {
        // The location the plate is mounted in, `+CAB1`; empty takes every location.
        changed.location = wc_core::panel::location_text(text);
    } else {
        let side = if field == 1 { "width" } else { "height" };
        let v = parse_number(text).filter(|v| PLATE_SIDE.contains(v)).ok_or_else(|| {
            format!(
                "The plate {side} must be a number from {} to {} mm.",
                PLATE_SIDE.start(),
                PLATE_SIDE.end()
            )
        })?;
        let (w, h) = if field == 1 {
            (v, changed.height)
        } else {
            (changed.width, v)
        };
        // As `panel edit` in the CLI: rails, ducts and devices stay where they are, and a size
        // that would leave any of them sticking out is refused.
        changed.resize(w, h).map_err(|e| format!("{}.", capitalised(&e)))?;
    }
    if open.project.panels.iter().any(|p| p.id == id && *p != changed) {
        open.checkpoint();
        if let Some(p) = open.project.panels.iter_mut().find(|p| p.id == id) {
            *p = changed;
        }
    }
    Ok(())
}

/// `s` with its first letter in upper case.
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Enter what was typed in the panel layout fields and not entered yet, in the panel it was
/// typed for: called when another panel layout, or no panel layout, is shown. Returns why a
/// value was refused, as a message naming the panel layout.
fn enter_panel_draft(open: &mut Open, ps: &mut PanelState) -> Option<String> {
    let id = ps.panel_for.take()?;
    ps.panel_error = None;
    let mut refused = None;
    for (i, field) in ps.panel_fields.iter_mut().enumerate() {
        if std::mem::take(&mut field.edited)
            && let Err(e) = enter_panel_field(open, &id, i, &field.text)
        {
            let name = open
                .project
                .panels
                .iter()
                .find(|p| p.id == id)
                .map_or(id.as_str(), |p| p.name.as_str());
            refused = Some(format!("{name} not changed: {e}"));
        }
    }
    refused
}

/// The panel layout's name and plate size fields. Each is entered on Enter or when it is left,
/// as one undo step; a field not typed in shows the project's value (after an Undo, say), also
/// while it has the focus.
fn panel_fields(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, ps: &mut PanelState, pi: usize) {
    let t = Theme::of(ui.ctx());
    let Some(id) = open.project.panels.get(pi).map(|p| p.id.clone()) else {
        return;
    };
    if ps.panel_for.as_deref() != Some(id.as_str()) {
        if let Some(refused) = enter_panel_draft(open, ps) {
            ed.message = refused;
        }
        ps.panel_for = Some(id.clone());
    }
    let Some(panel) = open.project.panels.get(pi) else {
        return;
    };
    let values = [
        panel.name.clone(),
        panel.width.to_string(),
        panel.height.to_string(),
        panel.enclosure.map(|e| e.text()).unwrap_or_default(),
        panel
            .location
            .as_deref()
            .and_then(wc_core::panel::location_text)
            .map(|l| format!("+{l}"))
            .unwrap_or_default(),
    ];
    for (field, value) in ps.panel_fields.iter_mut().zip(values) {
        if !field.edited {
            field.text = value;
        }
    }
    let mut entered = Vec::new();
    egui::Grid::new("panel-props")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            for (i, (field, label)) in ps.panel_fields.iter_mut().zip(PANEL_FIELDS).enumerate() {
                ui.label(RichText::new(label).color(t.muted));
                let r = ui
                    .horizontal(|ui| {
                        let width = match i {
                            0 => 160.0,
                            3 | 4 => 110.0,
                            _ => 70.0,
                        };
                        let mut edit = egui::TextEdit::singleline(&mut field.text).desired_width(width);
                        if i == 3 {
                            edit = edit.hint_text("600x800x250");
                        } else if i == 4 {
                            edit = edit.hint_text("every location");
                        }
                        let r = ui.add(edit);
                        if (1..4).contains(&i) {
                            ui.label("mm");
                        }
                        if i == 3 {
                            r.clone().on_hover_text(
                                "The enclosure's outside width x height x depth, for how warm it gets inside from the plate's power loss; empty for none",
                            );
                        } else if i == 4 {
                            r.clone().on_hover_text(
                                "The location (cabinet) the plate is mounted in, e.g. +CAB1: Arrange devices and the list below take only its devices; empty for every location",
                            );
                        }
                        r
                    })
                    .inner;
                field.edited |= r.changed();
                if committed(&r) && std::mem::take(&mut field.edited) {
                    entered.push((i, field.text.clone()));
                }
                ui.end_row();
            }
        });
    for (i, text) in entered {
        ps.panel_error = enter_panel_field(open, &id, i, &text).err();
    }
    if let Some(err) = &ps.panel_error {
        ui.label(RichText::new(err).color(t.error).small());
    }
}

/// The properties of the panel layout shown: plate size, the picked device, and the devices
/// with a part that are not on the plate yet.
fn panel_properties(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, ps: &mut PanelState, pi: usize) {
    use wc_core::panel::PanelItem;
    let t = Theme::of(ui.ctx());
    panel_fields(ui, open, ed, ps, pi);
    let Some(panel) = open.project.panels.get(pi) else {
        return;
    };
    ui.add_space(6.0);
    // Set when the Rotate button is pressed, applied once the panel is no longer borrowed.
    let mut turn: Option<usize> = None;
    if let Some(PanelItem::Device {
        tag,
        at,
        width,
        height,
        rotation,
    }) = ed.panel_pick.and_then(|i| panel.items.get(i))
    {
        let dev = open.project.devices.get(tag);
        egui::Grid::new("panel-dev")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Device").color(t.muted));
                ui.label(tag.to_string());
                ui.end_row();
                ui.label(RichText::new("Description").color(t.muted));
                ui.label(dev.map(|d| d.description.as_str()).unwrap_or(""));
                ui.end_row();
                ui.label(RichText::new("Part").color(t.muted));
                ui.label(dev.and_then(|d| d.part.as_deref()).unwrap_or("none"));
                ui.end_row();
                ui.label(RichText::new("Size").color(t.muted));
                ui.label(format!("{width} x {height} mm"));
                ui.end_row();
                // The maker's 3D model of the part, when one is attached (#501).
                if let Some(m) = dev
                    .and_then(|d| d.part.as_ref())
                    .and_then(|p| open.parts.get(p))
                    .and_then(|p| p.model)
                {
                    use wc_core::geom::format_length as mm;
                    ui.label(RichText::new("3D model").color(t.muted));
                    ui.label(format!("{} x {} x {} mm", mm(m.width), mm(m.height), mm(m.depth)));
                    ui.end_row();
                }
                ui.label(RichText::new("Rotation").color(t.muted));
                ui.horizontal(|ui| {
                    ui.label(match rotation {
                        wc_core::geom::Rotation::R0 => "0°",
                        wc_core::geom::Rotation::R90 => "90°",
                        wc_core::geom::Rotation::R180 => "180°",
                        wc_core::geom::Rotation::R270 => "270°",
                    });
                    if ui
                        .small_button("Rotate 90°")
                        .on_hover_text("Turn the device a quarter clockwise on the plate (R)")
                        .clicked()
                    {
                        turn = ed.panel_pick;
                    }
                });
                ui.end_row();
                ui.label(RichText::new("Position").color(t.muted));
                ui.label(format!("x {:.0}, y {:.0} mm", at.x, at.y));
                ui.end_row();
            });
        // A maker's outline drawing for the device's part (#484).
        let part = dev.and_then(|d| d.part.clone());
        if let Some(part) = part {
            let has = open.parts.get(&part).is_some_and(|p| p.footprint.is_some());
            let label = if has {
                "Replace footprint drawing..."
            } else {
                "Attach footprint drawing..."
            };
            if ui
                .button(label)
                .on_hover_text(
                    "Pick the maker's DXF outline (front view, mm at 1:1); it is stored with the part in its library",
                )
                .clicked()
            {
                ed.ask_attach = Some((Attach::Footprint, part.clone()));
            }
            // The size of the maker's 3D model, for a part without a width and height (#501).
            let has = open.parts.get(&part).is_some_and(|p| p.model.is_some());
            let label = if has {
                "Replace 3D model..."
            } else {
                "Attach 3D model..."
            };
            if ui
                .button(label)
                .on_hover_text(
                    "Pick the maker's STEP model; its size is stored with the part in its library and sizes the device on the plate when the part has no width and height or footprint",
                )
                .clicked()
            {
                ed.ask_attach = Some((Attach::Model, part));
            }
        }
        ui.add_space(6.0);
    } else {
        ui.label(RichText::new("Click a device on the plate to see it; drag it to move it.").color(t.muted));
        ui.add_space(6.0);
    }
    let missing = not_on_plate(open, panel);
    // Set when a Place button is pressed, applied once the panel is no longer borrowed (#928).
    let mut place: Option<wc_core::DeviceTag> = None;
    if missing.is_empty() {
        ui.label(RichText::new("Every device with a part is on the plate.").color(t.muted));
    } else {
        ui.label(RichText::new(format!("Not on the plate yet ({})", missing.len())).color(t.muted));
        for (tag, m) in missing {
            ui.horizontal(|ui| {
                if ui
                    .small_button("Place")
                    .on_hover_text("Put this device on the first DIN rail with room, else in a free spot")
                    .clicked()
                {
                    place = Some(tag);
                }
                ui.label(RichText::new(m).monospace());
            });
        }
        ui.label(RichText::new("Page menu → Arrange devices puts them on the rails.").color(t.muted));
    }
    if let Some(tag) = place {
        match open.place_panel_device(pi, &tag) {
            Ok(item) => {
                ed.panel_pick = Some(item);
                ed.message = format!("Placed {tag} on the plate; drag it to move it.");
            }
            Err(e) => ed.message = e,
        }
    }
    if let Some(item) = turn
        && !open.rotate_panel_device(pi, item)
    {
        ed.message = "Turned, the device would not fit on the plate.".into();
    }
}

/// The Properties rows of a drawing without fields of its own: a dimension shows its length
/// and the two points it measures, other drawings the corners of their bounds.
fn drawing_rows(g: &Shape) -> Vec<(&'static str, String)> {
    let at = |p: wc_core::Point| format!("{:.1}, {:.1} mm", p.x, p.y);
    match g {
        Shape::Dimension { a, b, .. } => vec![
            ("Length", format!("{} mm", wc_core::geom::format_length(a.distance(*b)))),
            ("From", at(*a)),
            ("To", at(*b)),
        ],
        _ => {
            let (a, b) = g.bounds();
            vec![("From", at(a)), ("To", at(b))]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Picking a core in the Core list puts the wire on it as one undo step, and the list
    /// shows each core's colour and whether another wire uses it (#2162).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_core_picked_from_the_cable_type_puts_the_wire_on_it_as_one_undo_step() {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o.project.pages.iter().position(|p| p.id == "p0002").unwrap();
        let free = |x| wc_core::Endpoint::Point {
            at: wc_core::geom::Point::new(x, 10.0),
        };
        o.add_wire(page, free(10.0), free(20.0), vec![]);
        o.add_wire(page, free(30.0), free(40.0), vec![]);
        let a = o.project.pages[page].wires[0].id.clone();
        let b = o.project.pages[page].wires[1].id.clone();
        let mut part = wc_core::Part {
            id: "acme.cable3".into(),
            ..wc_core::Part::default()
        };
        part.properties.insert("Kind".into(), "Cable".into());
        part.properties
            .insert("Core colours".into(), "1 BN, 2 BU, PE GNYE".into());
        o.parts.insert(part.id.clone(), part);
        let mut ps = PanelState {
            cable: "-W1".into(),
            core: "1".into(),
            ..PanelState::default()
        };
        commit_wire_cable(&mut o, page, &a, &mut ps);
        let w1 = DeviceTag::parse("-W1").unwrap();
        o.project.devices.get_mut(&w1).unwrap().part = Some("acme.cable3".into());

        let choices = o.cable_core_choices(&w1, page, &b);
        let shown: Vec<String> = choices.iter().map(core_choice_text).collect();
        assert_eq!(shown, ["1  BN  (used)", "2  BU", "PE  GNYE"]);
        let mut ps = PanelState {
            cable: "-W1".into(),
            ..PanelState::default()
        };
        let mark = o.undo_mark();
        assert!(pick_core(&mut ps, &choices[2]));
        commit_wire_cable(&mut o, page, &b, &mut ps);
        let core = |o: &Open| o.project.pages[page].wires[1].cable.as_ref().map(|c| c.core.clone());
        assert_eq!(core(&o).as_deref(), Some("PE"));
        assert_eq!(o.undo_mark(), mark + 1);
        assert!(o.undo());
        assert_eq!(core(&o), None);
        // A cable tag that cannot be read is shown and changes nothing.
        ps.cable = "-".into();
        commit_wire_cable(&mut o, page, &b, &mut ps);
        assert!(ps.cable_error.is_some());
        assert_eq!(core(&o), None);
    }

    /// The same through the Properties panel itself: a click on the Core list's button opens
    /// it, a click on a core there puts the selected wire on that core as one undo step (#2162).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_core_clicked_in_the_properties_core_list_puts_the_wire_on_it() {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o.project.pages.iter().position(|p| p.id == "p0002").unwrap();
        let free = |x| wc_core::Endpoint::Point {
            at: wc_core::geom::Point::new(x, 10.0),
        };
        o.add_wire(page, free(10.0), free(20.0), vec![]);
        let id = o.project.pages[page].wires[0].id.clone();
        let mut part = wc_core::Part {
            id: "acme.cable3".into(),
            ..wc_core::Part::default()
        };
        part.properties.insert("Kind".into(), "Cable".into());
        part.properties
            .insert("Core colours".into(), "1 BN, 2 BU, PE GNYE".into());
        o.parts.insert(part.id.clone(), part);
        let mut ps = PanelState {
            cable: "-W1".into(),
            core: "2".into(),
            ..PanelState::default()
        };
        commit_wire_cable(&mut o, page, &id, &mut ps);
        let w1 = DeviceTag::parse("-W1").unwrap();
        o.project.devices.get_mut(&w1).unwrap().part = Some("acme.cable3".into());
        let mut ps = PanelState::default();
        let mut ed = Editor::default();
        ed.page = page;
        ed.selection = vec![Selection::Wire(id.clone())];
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut frame = |o: &mut Open, ps: &mut PanelState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, &mut ed, ps));
            });
        };
        let click = |at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            [vec![egui::Event::PointerMoved(at), button(true)], vec![button(false)]]
        };
        let core = |o: &Open| o.project.pages[page].wires[0].cable.as_ref().map(|c| c.core.clone());

        frame(&mut o, &mut ps, Vec::new());
        assert_eq!(ps.core_list_rects.len(), 1, "only the button while the list is shut");
        let mark = o.undo_mark();
        for events in click(ps.core_list_rects[0].center()) {
            frame(&mut o, &mut ps, events);
        }
        frame(&mut o, &mut ps, Vec::new());
        assert_eq!(
            ps.core_list_rects.len(),
            4,
            "the button and the cable type's three cores"
        );
        for events in click(ps.core_list_rects[3].center()) {
            frame(&mut o, &mut ps, events);
        }
        frame(&mut o, &mut ps, Vec::new());
        assert_eq!(core(&o).as_deref(), Some("PE"));
        assert_eq!(ps.core, "PE");
        assert_eq!(o.undo_mark(), mark + 1);
        assert!(o.undo());
        assert_eq!(core(&o).as_deref(), Some("2"));
    }

    /// A long status message is cut short to the room left by the right-hand texts, so the
    /// status bar stays inside a narrow window instead of running under them (#1478).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_long_status_message_stays_inside_the_status_bar() {
        let (_tmp, o) = crate::state::tests::project();
        let mut ed = Editor::default();
        ed.message = format!("Opened {}", "/a/very/long/folder/name".repeat(20));
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
            ..Default::default()
        };
        let mut used = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let room = ui.max_rect();
                let r = ui.scope(|ui| status_bar(ui, Some(&o), &ed, None, None)).response.rect;
                used = Some((r, room));
            });
        });
        let (r, max) = used.unwrap();
        assert!(r.right() <= max.right() + 0.5, "{r:?} runs past {max:?}");
        assert!(r.height() < 24.0, "the bar stays one line high: {r:?}");
    }

    /// A long branch name is cut short too: the bar stays inside the window and the message
    /// keeps room to the left of it.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_long_branch_name_leaves_room_for_the_status_message() {
        let (_tmp, mut o) = crate::state::tests::project();
        o.branch = "customer-changes-".repeat(40);
        let mut ed = Editor::default();
        ed.message = "Saved".into();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
            ..Default::default()
        };
        let mut used = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let room = ui.max_rect();
                let r = ui.scope(|ui| status_bar(ui, Some(&o), &ed, None, None)).response.rect;
                used = Some((r, room));
            });
        });
        let (r, max) = used.unwrap();
        assert!(
            r.left() >= max.left() - 0.5 && r.right() <= max.right() + 0.5,
            "{r:?} runs past {max:?}"
        );
        assert!(r.height() < 24.0, "the bar stays one line high: {r:?}");
    }

    /// Work running on a worker thread (Archive project, Unarchive: #2093) is shown in the
    /// status bar with no project open and with one, a long archive path cut short so the bar
    /// stays one line inside a narrow window.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn running_work_is_shown_in_the_status_bar() {
        let (_tmp, o) = crate::state::tests::project();
        let mut ed = Editor::default();
        ed.message = "Saved".into();
        let busy = format!(
            "Archiving the project to {}Plant.zip",
            "/a/very/long/folder/name".repeat(20)
        );
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        for open in [None, Some(&o)] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
                ..Default::default()
            };
            let mut used = None;
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let room = ui.max_rect();
                    let r = ui
                        .scope(|ui| status_bar(ui, open, &ed, None, Some((&busy, true))))
                        .response
                        .rect;
                    used = Some((r, room));
                });
            });
            let (r, max) = used.unwrap();
            assert!(
                r.left() >= max.left() - 0.5 && r.right() <= max.right() + 0.5,
                "{r:?} runs past {max:?}"
            );
            assert!(r.height() < 24.0, "the bar stays one line high: {r:?}");
            let shown: String = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("|");
            assert!(shown.contains("Archiving the project"), "{shown}");
            assert!(shown.contains("Cancel"), "Cancel is offered: {shown}");
            let other = if open.is_none() { "No project open" } else { "Saved" };
            assert!(shown.contains(other), "{shown}");
        }
    }

    /// A device picked in the Devices list while a panel layout is shown is shown on its page:
    /// the panel view closes (#1203).
    #[test]
    fn a_device_picked_in_the_list_over_a_panel_shows_its_page() {
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.panel_pick = Some(2);
        show_device(&mut ed, 1, "s1");
        assert_eq!(ed.page, 1);
        assert_eq!(ed.panel, None, "the panel view closes");
        assert_eq!(ed.panel_pick, None);
        assert_eq!(ed.selection, vec![Selection::Symbol("s1".into())]);
        // On the page shown already, only the selection changes.
        show_device(&mut ed, 1, "s2");
        assert_eq!((ed.page, ed.panel), (1, None));
        assert_eq!(ed.selection, vec![Selection::Symbol("s2".into())]);
    }

    /// The colour of the text a `row` paints for `text`: the section colour of its galley.
    fn row_text_color(text: RichText) -> Option<egui::Color32> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                row(ui, false, Lead::Dot(egui::Color32::GRAY), text.clone(), false);
            });
        });
        out.shapes.into_iter().find_map(|clipped| match clipped.shape {
            egui::Shape::Text(t) if t.galley.text() == "entry" => t.galley.job.sections.first().map(|s| s.format.color),
            _ => None,
        })
    }

    /// Text given a colour keeps it in a row, so a recent project that is gone stays muted
    /// (#1329); text without one does not take that colour.
    #[test]
    fn a_row_keeps_the_colour_its_text_was_given() {
        let red = egui::Color32::from_rgb(200, 10, 10);
        assert_eq!(row_text_color(RichText::new("entry").color(red)), Some(red));
        let plain = row_text_color(RichText::new("entry"));
        assert!(plain.is_some(), "the row draws its text");
        assert_ne!(plain, Some(red));
    }

    /// A placed symbol's Pins list shows each pin's description after its designation, once a
    /// pin has one (#1875).
    #[test]
    fn the_pins_list_shows_pin_descriptions() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o
            .project
            .pages
            .iter()
            .position(|p| p.id == "p0002")
            .ok_or("no page p0002")?;
        let id = o.place(page, "wc.coil", wc_core::geom::Point::new(50.0, 50.0))?;
        let mut ed = Editor::default();
        ed.page = page;
        ed.selection = vec![Selection::Symbol(id)];
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut texts = |o: &mut Open| {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, &mut ed, &mut ps));
            });
            let mut texts = Vec::new();
            for clipped in out.shapes {
                if let egui::Shape::Text(t) = clipped.shape {
                    texts.push(t.galley.text().to_owned());
                }
            }
            texts
        };
        let names: Vec<String> = o.symbols["wc.coil"].pins.iter().map(|p| p.name.clone()).collect();
        let [first, second] = names.as_slice() else {
            unreachable!("a coil has two pins: {names:?}");
        };
        let shown = texts(&mut o);
        assert!(shown.iter().any(|t| *t == format!("{first}  {second}")), "{shown:?}");

        if let Some(pin) = o.symbols.get_mut("wc.coil").and_then(|s| s.pins.first_mut()) {
            pin.description = "Coil +".into();
        }
        let shown = texts(&mut o);
        assert!(shown.iter().any(|t| *t == format!("{first}  Coil +")), "{shown:?}");
        assert!(
            shown.iter().any(|t| t == second),
            "a pin without one shows its name: {shown:?}"
        );
        Ok(())
    }

    /// A selected wire's Properties show its length when both its devices sit on one panel
    /// layout, and a dash otherwise (#1917).
    #[test]
    fn a_wire_shows_its_length_from_the_panel_layout() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o
            .project
            .pages
            .iter()
            .position(|p| p.id == "p0002")
            .ok_or("no page p0002")?;
        let a = o.place(page, "wc.coil", wc_core::geom::Point::new(50.0, 50.0))?;
        let b = o.place(page, "wc.coil", wc_core::geom::Point::new(90.0, 50.0))?;
        let pin = |item: &str| wc_core::Endpoint::Pin {
            item: item.into(),
            pin: "A1".into(),
        };
        o.add_wire(page, pin(&a), pin(&b), Vec::new());
        let wire = o.project.pages[page].wires.last().ok_or("no wire")?.id.clone();
        let tag_of = |o: &Open, id: &str| o.project.pages[page].symbol(id).and_then(|s| s.tag.clone());
        let (ta, tb) = (tag_of(&o, &a).ok_or("untagged")?, tag_of(&o, &b).ok_or("untagged")?);
        let mut ed = Editor::default();
        ed.page = page;
        ed.selection = vec![Selection::Wire(wire)];
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut texts = |o: &mut Open| {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, &mut ed, &mut ps));
            });
            let mut texts = Vec::new();
            for clipped in out.shapes {
                if let egui::Shape::Text(t) = clipped.shape {
                    texts.push(t.galley.text().to_owned());
                }
            }
            texts
        };
        // No panel layout yet: a dash.
        let shown = texts(&mut o);
        assert!(shown.iter().any(|t| t == "Length"), "{shown:?}");
        assert!(shown.iter().any(|t| t == "—"), "{shown:?}");
        // Both devices 100 mm apart (middles) on a plate without ducts: 100 mm.
        let mut panel = wc_core::panel::Panel::new("main", "Main", 600.0, 800.0);
        for (tag, x) in [(ta, 100.0), (tb, 200.0)] {
            panel.items.push(wc_core::panel::PanelItem::Device {
                tag,
                at: wc_core::geom::Point::new(x, 100.0),
                width: 20.0,
                height: 40.0,
                rotation: Default::default(),
            });
        }
        o.project.panels.push(panel);
        let shown = texts(&mut o);
        assert!(shown.iter().any(|t| t == "100 mm"), "{shown:?}");
        Ok(())
    }

    /// The texts drawn by one frame of `jumper_controls` for `ids` on page `page`.
    fn jumper_texts(o: &mut Open, page: usize, ids: &[String]) -> Vec<String> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| jumper_controls(ui, o, page, ids));
        });
        let mut texts = Vec::new();
        for clipped in out.shapes {
            if let egui::Shape::Text(t) = clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    }

    #[test]
    fn a_terminal_numbered_automatically_has_its_jumper_and_part_controls() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o
            .project
            .pages
            .iter()
            .position(|p| p.id == "p0002")
            .ok_or("no page p0002")?;
        let x1 = DeviceTag::parse("-X1")?;
        let mut ids = Vec::new();
        for at in [10.0, 20.0] {
            let id = o.place(page, "wc.terminal", wc_core::geom::Point::new(at, 20.0))?;
            let s = o.project.pages[page]
                .symbols
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or("not placed")?;
            s.tag = Some(x1.clone());
            ids.push(id);
        }
        // Both tagged with only the strip: numbered 1 and 2 by the terminal plan.
        let texts = jumper_texts(&mut o, page, &ids);
        assert!(
            texts.iter().any(|t| t.contains("Jumper these 2 terminals")),
            "{texts:?}"
        );
        o.add_jumper(&x1, &["1".into(), "2".into()])?;
        o.set_jumper_part(&x1, "2", Some("example.ex-tb-2-5"))?;
        let texts = jumper_texts(&mut o, page, &ids[..1]);
        assert!(texts.iter().any(|t| t == "Jumpered with 2"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Jumper part"), "{texts:?}");
        assert!(
            texts.iter().all(|t| t != "none"),
            "the jumper's part is shown: {texts:?}"
        );
        Ok(())
    }

    /// A terminal's Terminal type is picked from the project's terminal types on a menu, as one
    /// undo step, and shows in its device properties; a device that is no terminal gets no menu
    /// (#2035).
    #[test]
    fn a_terminal_takes_a_terminal_type_picked_from_the_list() -> Result<(), Box<dyn std::error::Error>> {
        use wc_core::terminal_type::PROPERTY;
        let (_tmp, mut o) = crate::state::tests::project();
        let x1 = DeviceTag::parse("-X1.1")?;
        let id = o.place(0, "wc.terminal", wc_core::geom::Point::new(40.0, 40.0))?;
        let s = o.project.pages[0]
            .symbols
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or("not placed")?;
        s.tag = Some(x1.clone());
        o.project.meta.terminal_types = vec!["feed-through".into(), "PE".into()];
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ps: &mut PanelState, tag: &DeviceTag, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let t = Theme::of(ui.ctx());
                    terminal_type_row(ui, o, ps, tag, &t);
                });
            })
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
        let _ = frame(&mut o, &mut ps, &x1, Vec::new());
        let texts = frame(&mut o, &mut ps, &x1, Vec::new());
        assert!(texts.iter().any(|(t, _)| t == "none"), "{texts:?}");
        let arrow = texts
            .iter()
            .find(|(t, _)| t == "▾")
            .map(|(_, p)| *p)
            .ok_or_else(|| format!("a menu for the terminal: {texts:?}"))?;
        let _ = frame(&mut o, &mut ps, &x1, click(arrow));
        let mut texts = frame(&mut o, &mut ps, &x1, Vec::new());
        if !texts.iter().any(|(t, _)| t == "PE") {
            texts = frame(&mut o, &mut ps, &x1, Vec::new());
        }
        let item = texts
            .iter()
            .find(|(t, _)| t == "PE")
            .map(|(_, p)| *p)
            .ok_or_else(|| format!("the menu lists the types: {texts:?}"))?;
        let steps = o.undo_steps();
        let _ = frame(&mut o, &mut ps, &x1, click(item));
        let ty = o
            .project
            .devices
            .get(&x1)
            .and_then(|d| d.properties.get(PROPERTY))
            .cloned();
        assert_eq!(ty.as_deref(), Some("PE"));
        assert_eq!(o.undo_steps(), steps + 1);
        assert_eq!(ps.props, [(PROPERTY.to_owned(), "PE".to_owned())]);

        // Renamed in the Library manager, the property row reads the new name, so leaving its
        // field cannot write the old one back.
        crate::library_manager::rename_terminal_type(&mut o, "PE", "PE 4 mm²")?;
        sync_props(&o, &mut ps, &x1);
        assert_eq!(ps.props, [(PROPERTY.to_owned(), "PE 4 mm²".to_owned())]);

        // A device that is no terminal, and a project without types, show no row.
        let k1 = DeviceTag::parse("-K1")?;
        let texts = frame(&mut o, &mut ps, &k1, Vec::new());
        assert!(texts.iter().all(|(t, _)| t != "▾"), "{texts:?}");
        o.project.meta.terminal_types.clear();
        let texts = frame(&mut o, &mut ps, &x1, Vec::new());
        assert!(texts.iter().all(|(t, _)| t != "▾"), "{texts:?}");
        Ok(())
    }

    /// A project with two panel layouts, the first shown, and a function drawing one frame of
    /// the properties with the given input events.
    struct PanelHarness {
        _tmp: tempfile::TempDir,
        o: Open,
        ed: Editor,
        ps: PanelState,
        ctx: egui::Context,
    }

    impl PanelHarness {
        fn new() -> Self {
            let (tmp, mut o) = crate::state::tests::project();
            for n in [1, 2] {
                o.project.panels.push(wc_core::panel::Panel::with_rails(
                    format!("panel{n}"),
                    format!("Panel {n}"),
                    600.0,
                    800.0,
                ));
            }
            let mut ed = Editor::default();
            ed.panel = Some(0);
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            Self {
                _tmp: tmp,
                o,
                ed,
                ps: PanelState::default(),
                ctx,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let Self { o, ed, ps, ctx, .. } = self;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }

        fn type_text(&mut self, text: &str) {
            self.frame(vec![egui::Event::Text(text.into())]);
        }

        fn texts(&self) -> Vec<String> {
            self.ps.panel_fields.iter().map(|f| f.text.clone()).collect()
        }

        /// Tab to the name field and type `text` at its end; false when it never took it.
        fn type_in_name(&mut self, text: &str) -> bool {
            for _ in 0..6 {
                self.key(egui::Key::Tab);
                self.type_text(text);
                if self.ps.panel_fields[0].text.ends_with(text) {
                    return true;
                }
                // Typed into another field on the way: forget it, so leaving that field does
                // not enter it (the Location field takes any text).
                for field in &mut self.ps.panel_fields[1..] {
                    field.edited = false;
                }
            }
            false
        }
    }

    #[test]
    fn a_panel_layouts_name_and_plate_size_are_typed_in_its_properties() {
        let mut h = PanelHarness::new();
        h.frame(Vec::new());
        assert_eq!(h.texts(), ["Panel 1", "600", "800", "", ""]);
        let mark = h.o.undo_mark();

        // Type in the name field, then Tab on to the width field and type there.
        assert!(h.type_in_name("A"), "the name field never took the typing");
        assert_eq!(h.o.project.panels[0].name, "Panel 1", "nothing is changed while typing");
        h.key(egui::Key::Tab);
        h.type_text("5");
        h.key(egui::Key::Tab);
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].name, "Panel 1A");
        assert_eq!(h.o.project.panels[0].width, 6005.0);
        assert_eq!(h.o.project.panels[0].height, 800.0);
        assert_eq!(h.o.undo_mark(), mark + 2, "one undo step each");

        // A height of zero typed in the focused height field is refused with a reason.
        h.ps.panel_fields[2] = PanelField {
            text: "0".into(),
            edited: true,
        };
        h.key(egui::Key::Enter);
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].height, 800.0);
        assert_eq!(h.o.undo_mark(), mark + 2);
        assert!(
            h.ps.panel_error.as_deref().is_some_and(|e| e.contains("height")),
            "{:?}",
            h.ps.panel_error
        );
        assert_eq!(h.ps.panel_fields[2].text, "800");

        // One Undo puts the width back, the next the name; the fields follow.
        assert!(h.o.undo());
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].width, 600.0);
        assert_eq!(h.o.project.panels[0].name, "Panel 1A");
        assert!(h.o.undo());
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].name, "Panel 1");
        assert_eq!(h.texts(), ["Panel 1", "600", "800", "", ""]);
    }

    #[test]
    fn a_focused_panel_field_not_typed_in_follows_the_project_and_enters_nothing() {
        let mut h = PanelHarness::new();
        h.frame(Vec::new());
        // The name field takes the focus, then the name changes underneath (an Undo, say).
        h.key(egui::Key::Tab);
        h.o.project.panels[0].name = "Other".into();
        let mark = h.o.undo_mark();
        h.frame(Vec::new());
        assert_eq!(h.ps.panel_fields[0].text, "Other");
        // Leaving the field enters nothing: the width field, next, takes the typing.
        h.key(egui::Key::Tab);
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].name, "Other");
        assert_eq!(h.o.undo_mark(), mark, "no undo step");
        h.type_text("5");
        assert_eq!(h.ps.panel_fields[1].text, "6005");
    }

    #[test]
    fn a_panel_field_typed_in_is_entered_in_its_panel_when_another_is_shown() {
        let mut h = PanelHarness::new();
        h.frame(Vec::new());
        let mark = h.o.undo_mark();
        assert!(h.type_in_name("A"), "the name field never took the typing");
        // Panel 2 is picked in the navigator with the name half typed.
        h.ed.panel = Some(1);
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].name, "Panel 1A");
        assert_eq!(h.o.project.panels[1].name, "Panel 2");
        assert_eq!(h.o.undo_mark(), mark + 1);
        assert_eq!(h.texts(), ["Panel 2", "600", "800", "", ""]);
        // The same when a page is shown instead.
        assert!(h.type_in_name("B"), "the name field never took the typing");
        h.ed.panel = None;
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[1].name, "Panel 2B");
        assert_eq!(h.o.undo_mark(), mark + 2);
        // A draft that is refused changes nothing and says why.
        h.ed.panel = Some(0);
        h.frame(Vec::new());
        h.ps.panel_fields[1] = PanelField {
            text: "0".into(),
            edited: true,
        };
        h.ed.panel = Some(1);
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].width, 600.0);
        assert_eq!(h.o.undo_mark(), mark + 2);
        assert!(h.ed.message.contains("Panel 1A not changed"), "{}", h.ed.message);
    }

    #[test]
    fn panel_layout_values_outside_the_limits_are_refused() {
        let mut h = PanelHarness::new();
        let refused = [
            (0, "  "),
            (1, "abc"),
            (1, "12x"),
            (1, "9.99"),
            (2, "10000.01"),
            (2, "-600"),
            (2, "0"),
        ];
        for (field, text) in refused {
            let (before, mark) = (h.o.project.clone(), h.o.undo_mark());
            let r = enter_panel_field(&mut h.o, "panel1", field, text);
            assert!(r.as_ref().is_err_and(|e| !e.is_empty()), "{text:?}: {r:?}");
            assert_eq!(h.o.project, before, "{text:?}");
            assert_eq!(h.o.undo_mark(), mark, "{text:?}");
        }
        // A plate too small for the ducts and rails on it is refused, naming them, as the CLI's
        // `panel edit` does.
        for (field, text) in [(1, "100"), (2, "300")] {
            let (before, mark) = (h.o.project.clone(), h.o.undo_mark());
            let r = enter_panel_field(&mut h.o, "panel1", field, text);
            assert!(
                r.as_ref()
                    .is_err_and(|e| e.contains("sticking out") && e.contains("duct")),
                "{text:?}: {r:?}"
            );
            assert_eq!(h.o.project, before, "{text:?}");
            assert_eq!(h.o.undo_mark(), mark, "{text:?}");
        }
        // With nothing on it, the plate takes any size in the limits.
        h.o.project.panels[0].items.clear();
        for (field, text, width, height) in [(1, "10", 10.0, 800.0), (2, " 10000 ", 10.0, 10000.0)] {
            let mark = h.o.undo_mark();
            assert_eq!(enter_panel_field(&mut h.o, "panel1", field, text), Ok(()));
            assert_eq!(
                (h.o.project.panels[0].width, h.o.project.panels[0].height),
                (width, height)
            );
            assert_eq!(h.o.undo_mark(), mark + 1);
        }
        // The same value again is no undo step.
        let mark = h.o.undo_mark();
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 2, "10000"), Ok(()));
        assert_eq!(h.o.undo_mark(), mark);
    }

    /// The Enclosure field takes `WxHxD` in mm as one undo step, empty takes it away, and a size
    /// that cannot be read is refused with its reason and changes nothing.
    #[test]
    fn the_enclosure_field_sets_and_clears_the_layout_s_enclosure() {
        let mut h = PanelHarness::new();
        let mark = h.o.undo_mark();
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 3, " 600 x 800 x 250 "), Ok(()));
        assert_eq!(
            h.o.project.panels[0].enclosure,
            wc_core::panel::Enclosure::new(600.0, 800.0, 250.0).ok()
        );
        assert_eq!(h.o.undo_mark(), mark + 1);
        for text in ["600x800", "600x0x250", "big"] {
            let (before, mark) = (h.o.project.clone(), h.o.undo_mark());
            let r = enter_panel_field(&mut h.o, "panel1", 3, text);
            assert!(
                r.as_ref().is_err_and(|e| e.starts_with("Enclosure: ")),
                "{text:?}: {r:?}"
            );
            assert_eq!(h.o.project, before, "{text:?}");
            assert_eq!(h.o.undo_mark(), mark, "{text:?}");
        }
        assert!(enter_panel_field(&mut h.o, "panel1", 3, "600x0x250").is_err_and(|e| e.contains("the height is 0")));
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 3, "  "), Ok(()));
        assert_eq!(h.o.project.panels[0].enclosure, None);
    }

    /// The Location field keeps the location without its `+`, as one undo step; empty takes
    /// every location again.
    #[test]
    fn the_location_field_sets_and_clears_the_layout_s_location() {
        let mut h = PanelHarness::new();
        let mark = h.o.undo_mark();
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 4, " +CAB1 "), Ok(()));
        assert_eq!(h.o.project.panels[0].location.as_deref(), Some("CAB1"));
        assert_eq!(h.o.undo_mark(), mark + 1);
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 4, "CAB1"), Ok(()));
        assert_eq!(h.o.undo_mark(), mark + 1, "the same location again is no undo step");
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 4, " + "), Ok(()));
        assert_eq!(h.o.project.panels[0].location, None);
    }

    /// The "Not on the plate yet" list of a layout with a location shows only that location's
    /// devices; without one, every location's.
    #[test]
    fn a_layout_s_location_picks_the_devices_not_on_its_plate_yet() {
        let mut h = PanelHarness::new();
        h.o.parts.insert(
            "c".into(),
            wc_core::part::Part {
                id: "c".into(),
                ..Default::default()
            },
        );
        for t in ["+CAB1-K1", "+CAB2-K2", "-K3"] {
            let Ok(tag) = wc_core::DeviceTag::parse(t) else {
                unreachable!("{t} is a tag")
            };
            h.o.project.devices.insert(
                tag,
                wc_core::project::Device {
                    part: Some("c".into()),
                    ..Default::default()
                },
            );
        }
        let shown = |h: &PanelHarness| -> Vec<String> {
            not_on_plate(&h.o, &h.o.project.panels[0])
                .into_iter()
                .map(|(tag, _)| tag.to_string())
                .collect()
        };
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 4, "+CAB1"), Ok(()));
        assert_eq!(shown(&h), ["+CAB1-K1"]);
        assert_eq!(enter_panel_field(&mut h.o, "panel1", 4, ""), Ok(()));
        assert_eq!(shown(&h).len(), 3);
        // A device on another layout is not listed: it is mounted there.
        let Ok(k2) = wc_core::DeviceTag::parse("+CAB2-K2") else {
            unreachable!()
        };
        let Some(other) = h.o.project.panels.get_mut(1) else {
            unreachable!("the harness has two layouts")
        };
        let Ok(()) = other.place_device(
            k2,
            wc_core::geom::Point::new(100.0, 100.0),
            (20.0, 80.0),
            Default::default(),
        ) else {
            unreachable!()
        };
        assert_eq!(shown(&h), ["-K3", "+CAB1-K1"]);
    }

    /// Typed in the properties, the Enclosure field is entered on Enter and when it is left,
    /// shows the layout's enclosure, is one undo step, and clears the enclosure when emptied.
    #[test]
    fn the_enclosure_field_is_typed_in_the_properties() {
        let mut h = PanelHarness::new();
        h.frame(Vec::new());
        assert!(h.type_in_name("B"), "the name field never took the typing");
        // Tab on past the width and height to the Enclosure field and enter a size there.
        for _ in 0..3 {
            h.key(egui::Key::Tab);
        }
        let mark = h.o.undo_mark();
        h.type_text("600x800x250");
        assert_eq!(h.texts()[3], "600x800x250", "the Enclosure field never took the typing");
        assert_eq!(h.o.project.panels[0].enclosure, None, "nothing is changed while typing");
        h.key(egui::Key::Enter);
        h.frame(Vec::new());
        assert_eq!(
            h.o.project.panels[0].enclosure,
            wc_core::panel::Enclosure::new(600.0, 800.0, 250.0).ok()
        );
        assert_eq!(h.o.undo_mark(), mark + 1);
        assert!(h.o.undo());
        h.frame(Vec::new());
        assert_eq!(h.o.project.panels[0].enclosure, None);
        assert_eq!(h.texts()[3], "", "the field shows the enclosure undone");

        // Set from elsewhere, the field shows it; emptied and left, the enclosure is gone.
        h.o.project.panels[0].enclosure = wc_core::panel::Enclosure::new(400.0, 500.0, 200.0).ok();
        h.frame(Vec::new());
        assert_eq!(h.texts()[3], "400x500x200");
        h.ps.panel_fields[3].text.clear();
        h.ps.panel_fields[3].edited = true;
        h.ps.panel_for = Some("panel1".into());
        assert_eq!(enter_panel_draft(&mut h.o, &mut h.ps), None);
        assert_eq!(h.o.project.panels[0].enclosure, None);
    }

    #[test]
    fn a_black_box_size_outside_the_field_range_is_kept_until_it_is_edited() -> Result<(), Box<dyn std::error::Error>> {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut o) = crate::state::tests::project();
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let id = o.add_black_box(
            1,
            wc_core::geom::Point::new(40.0, 40.0),
            wc_core::geom::Point::new(60.0, 50.0),
            &pins,
            None,
        )?;
        let symbol_id = format!("box.{}.{id}", o.project.pages[1].id);
        // A box narrower than the field's 1 mm minimum, as an older file could hold.
        let narrow = wc_core::black_box(&symbol_id, "Black box", 0.5, 10.0, &pins)?;
        o.symbols.insert(symbol_id.clone(), narrow.clone());
        let mut ed = Editor::default();
        let mut ps = PanelState::default();
        let t = Theme::of(&egui::Context::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut frame_with = |o: &mut Open, ps: &mut PanelState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| black_box_section(ui, o, &mut ed, ps, 1, &id, &t));
            });
        };
        let tab = || egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame_with(&mut o, &mut ps, Vec::new());
        let form = |ps: &PanelState| ps.black_box.as_ref().map(|(_, f)| (f.width, f.changed()));
        assert_eq!(form(&ps), Some((0.5, false)), "showing the form changes nothing");
        // Tabbing into the Width field and on out of it without typing changes nothing either.
        for _ in 0..3 {
            frame_with(&mut o, &mut ps, vec![tab()]);
            frame_with(&mut o, &mut ps, Vec::new());
        }
        assert_eq!(form(&ps), Some((0.5, false)), "focus passing through changes nothing");
        // Nor for a size that the field's usual rounding would show differently.
        let mut odd = PanelState::default();
        let odd_box = wc_core::black_box(&symbol_id, "Black box", 0.500001, 10.0, &pins)?;
        o.symbols.insert(symbol_id.clone(), odd_box);
        frame_with(&mut o, &mut odd, Vec::new());
        for _ in 0..3 {
            frame_with(&mut o, &mut odd, vec![tab()]);
            frame_with(&mut o, &mut odd, Vec::new());
        }
        assert_eq!(form(&odd), Some((0.500001, false)));
        o.symbols.insert(symbol_id.clone(), narrow.clone());
        let mut frame = |o: &mut Open, ps: &mut PanelState| frame_with(o, ps, Vec::new());
        // Renaming a point leaves the width alone.
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.rows[0].name = "A".into();
        }
        frame(&mut o, &mut ps);
        assert_eq!(form(&ps), Some((0.5, true)));
        Ok(())
    }

    /// A black box form changed and not applied is applied before a save, as one undo step;
    /// a refused change keeps the form and gives the reason (#932).
    #[test]
    fn a_black_box_draft_is_applied_before_saving() -> Result<(), Box<dyn std::error::Error>> {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut o) = crate::state::tests::project();
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let id = o.add_black_box(
            1,
            wc_core::geom::Point::new(40.0, 40.0),
            wc_core::geom::Point::new(60.0, 50.0),
            &pins,
            None,
        )?;
        let mut ed = Editor::default();
        ed.page = 1;
        ed.selection = vec![Selection::Symbol(id.clone())];
        let mut ps = PanelState::default();
        assert_eq!(
            apply_black_box_draft(&mut o, &mut ed, &mut ps),
            Ok(None),
            "no form shown"
        );
        let t = Theme::of(&egui::Context::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| black_box_section(ui, &mut o, &mut ed, &mut ps, 1, &id, &t));
        });
        let steps = o.undo_steps();
        assert!(!black_box_draft_applies(&o, &ps, &ed));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert_eq!(o.undo_steps(), steps, "an unchanged form applies nothing");
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.rows[0].name = "A".into();
        }
        // A wire being drawn from the point renamed can no longer be drawn: it is dropped.
        ed.page = 1;
        ed.wire = Some((
            wc_core::Endpoint::Pin {
                item: id.clone(),
                pin: "1".into(),
            },
            Vec::new(),
        ));
        assert!(black_box_draft_applies(&o, &ps, &ed));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert!(ed.wire.is_none(), "the wire from the renamed point is dropped");
        assert_eq!(o.undo_steps(), steps + 1, "one undo step");
        assert!(ps.black_box.is_none(), "the form is read again");
        let symbol = o.project.pages[1]
            .symbol(&id)
            .map(|s| s.symbol.clone())
            .unwrap_or_default();
        let pin_names: Vec<String> = o.symbols[&symbol].pins.iter().map(|p| p.name.clone()).collect();
        assert_eq!(pin_names, ["A"]);
        // A refused change (two points with one name) stays in the form, with its reason.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| black_box_section(ui, &mut o, &mut ed, &mut ps, 1, &id, &t));
        });
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.add_row();
            let last = f.rows.len() - 1;
            f.rows[last].name = "A".into();
        }
        let refused = apply_black_box_draft(&mut o, &mut ed, &mut ps);
        assert!(refused.is_err(), "a duplicate point name is refused");
        assert_eq!(o.undo_steps(), steps + 1);
        assert!(ps.black_box.as_ref().is_some_and(|(_, f)| f.error.is_some()));
        assert!(black_box_draft_refused(&ps, &ed));
        // Another item picked: the form is not shown, so a save neither applies it nor counts
        // it as refused; it is kept for when the box is picked again (#1019).
        ed.selection = vec![Selection::Symbol("other".into())];
        assert!(!black_box_draft_refused(&ps, &ed));
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.rows.truncate(1);
            f.rows[0].name = "B".into();
            f.error = None;
        }
        assert!(!black_box_draft_applies(&o, &ps, &ed));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert_eq!(o.undo_steps(), steps + 1, "a hidden form is not applied");
        assert!(ps.black_box.is_some(), "and is kept");
        ed.selection = vec![Selection::Symbol(id.clone())];
        assert!(black_box_draft_applies(&o, &ps, &ed));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert_eq!(o.undo_steps(), steps + 2, "applied once shown again");
        Ok(())
    }

    /// Two points of the box swap names: a wire being drawn from one of them still finds a
    /// point with its start's name, but another one, so it is dropped too.
    #[test]
    fn a_wire_from_a_point_whose_name_another_point_takes_is_dropped() -> Result<(), Box<dyn std::error::Error>> {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut o) = crate::state::tests::project();
        let pin = |name: &str, offset| BoxPin {
            name: name.into(),
            side: BoxSide::Left,
            offset,
        };
        let id = o.add_black_box(
            1,
            wc_core::geom::Point::new(40.0, 40.0),
            wc_core::geom::Point::new(60.0, 60.0),
            &[pin("1", 5.0), pin("2", 10.0)],
            None,
        )?;
        let mut ed = Editor::default();
        ed.page = 1;
        ed.selection = vec![Selection::Symbol(id.clone())];
        let mut ps = PanelState::default();
        let t = Theme::of(&egui::Context::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| black_box_section(ui, &mut o, &mut ed, &mut ps, 1, &id, &t));
        });
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.rows[0].name = "2".into();
            f.rows[1].name = "1".into();
        }
        ed.page = 1;
        ed.wire = Some((
            wc_core::Endpoint::Pin {
                item: id.clone(),
                pin: "1".into(),
            },
            Vec::new(),
        ));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert!(ps.black_box.is_none(), "applied");
        assert!(ed.wire.is_none(), "the wire from the point now named 2 is dropped");
        Ok(())
    }

    #[test]
    fn a_wire_from_a_point_taken_off_and_added_again_is_dropped() -> Result<(), Box<dyn std::error::Error>> {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut o) = crate::state::tests::project();
        let pin = |name: &str, offset| BoxPin {
            name: name.into(),
            side: BoxSide::Left,
            offset,
        };
        let id = o.add_black_box(
            1,
            wc_core::geom::Point::new(40.0, 40.0),
            wc_core::geom::Point::new(60.0, 60.0),
            &[pin("1", 5.0), pin("2", 10.0)],
            None,
        )?;
        let mut ed = Editor::default();
        ed.page = 1;
        ed.selection = vec![Selection::Symbol(id.clone())];
        let mut ps = PanelState::default();
        let t = Theme::of(&egui::Context::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| black_box_section(ui, &mut o, &mut ed, &mut ps, 1, &id, &t));
        });
        // Point 1 taken off, then a new point added: it gets the same name, edge and place.
        if let Some((_, f)) = ps.black_box.as_mut() {
            f.rows.remove(0);
            f.add_row();
            assert_eq!(f.pins(), [pin("2", 10.0), pin("1", 5.0)]);
        }
        ed.page = 1;
        ed.wire = Some((
            wc_core::Endpoint::Pin {
                item: id.clone(),
                pin: "1".into(),
            },
            Vec::new(),
        ));
        assert_eq!(apply_black_box_draft(&mut o, &mut ed, &mut ps), Ok(None));
        assert!(ps.black_box.is_none(), "applied");
        assert!(ed.wire.is_none(), "the wire from the point taken off is dropped");
        Ok(())
    }

    #[test]
    fn a_half_typed_value_is_dropped_when_the_page_becomes_held() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        let tag = DeviceTag::parse("-K1")?;
        o.project.pages[0].symbols.push(wc_core::PlacedSymbol {
            id: "s1".into(),
            symbol: "iec.coil".into(),
            at: wc_core::geom::Point::new(50.0, 50.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(tag),
        });
        let mut ed = Editor::default();
        ed.selection = vec![Selection::Symbol("s1".into())];
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ed: &mut Editor, ps: &mut PanelState| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        };
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.tag, "-K1");
        // A new tag half typed, then Ola opens the page.
        ps.tag = "-K9".into();
        let before = o.project.clone();
        let page = o.project.pages[0].id.clone();
        ed.held_by.insert(page, "Ola".into());
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.tag, "-K1", "the field shows the project's value again");
        assert_eq!(o.project, before, "nothing was changed");
        Ok(())
    }

    #[test]
    fn a_field_being_typed_in_changes_nothing_when_the_page_becomes_held() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        o.project.pages[0].symbols.push(wc_core::PlacedSymbol {
            id: "s1".into(),
            symbol: "iec.coil".into(),
            at: wc_core::geom::Point::new(50.0, 50.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(DeviceTag::parse("-K1")?),
        });
        let mut ed = Editor::default();
        ed.selection = vec![Selection::Symbol("s1".into())];
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ed: &mut Editor, ps: &mut PanelState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(&mut o, &mut ed, &mut ps, Vec::new());
        // Tab to the tag field and type in it.
        let mut typing = false;
        for _ in 0..12 {
            frame(&mut o, &mut ed, &mut ps, vec![key(egui::Key::Tab)]);
            frame(&mut o, &mut ed, &mut ps, vec![egui::Event::Text("9".into())]);
            if ps.tag.ends_with('9') {
                typing = true;
                break;
            }
        }
        assert!(typing, "the tag field never took the typing");
        let (before, mark, dirty) = (o.project.clone(), o.undo_mark(), o.dirty);

        // Ola opens the page: the field is disabled and loses focus.
        let page = o.project.pages[0].id.clone();
        ed.held_by.insert(page, "Ola".into());
        frame(&mut o, &mut ed, &mut ps, Vec::new());
        frame(&mut o, &mut ed, &mut ps, vec![key(egui::Key::Enter)]);
        assert_eq!(o.project, before, "nothing was changed");
        assert_eq!(o.undo_mark(), mark, "no undo step");
        assert_eq!(o.dirty, dirty);
        assert_eq!(ps.tag, "-K1");
        Ok(())
    }

    #[test]
    fn a_comment_on_a_held_page_can_still_be_replied_to() -> Result<(), Box<dyn std::error::Error>> {
        // Comments are not part of the page: their controls stay enabled while someone else
        // has the page open. A disabled reply field would not take the typing.
        let (_tmp, mut o) = crate::state::tests::project();
        let page = o.project.pages[0].id.clone();
        let id = o.project.add_comment(&page, None, "Kari", 1, "Check this")?;
        let mut ed = Editor::default();
        ed.comment = Some(id);
        ed.held_by.insert(page, "Ola".into());
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ed: &mut Editor, ps: &mut PanelState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        };
        let tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(&mut o, &mut ed, &mut ps, Vec::new());
        for _ in 0..8 {
            frame(&mut o, &mut ed, &mut ps, vec![tab.clone()]);
            frame(&mut o, &mut ed, &mut ps, vec![egui::Event::Text("x".into())]);
            if ps.reply.ends_with('x') {
                break;
            }
        }
        assert!(ps.reply.ends_with('x'), "the reply field took no typing");
        Ok(())
    }

    #[test]
    fn a_wire_shows_its_end_treatments_after_its_type() {
        use wc_core::geom::Point;
        let (_tmp, mut o) = crate::state::tests::project();
        let at = |x: f64| wc_core::Endpoint::Point {
            at: Point::new(x, 10.0),
        };
        o.add_wire(0, at(10.0), at(20.0), Vec::new());
        let ids: Vec<String> = o.project.pages[0].wires.iter().map(|w| w.id.clone()).collect();
        assert_eq!(o.set_wire_spec(0, &ids, SpecPart::ToEnd, Some("ring lug M5".into())), 1);
        assert_eq!(o.project.pages[0].wires[0].spec.to_end.as_deref(), Some("ring lug M5"));
        let mut ed = Editor::default();
        ed.selection = ids.iter().map(|id| Selection::Wire(id.clone())).collect();
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| properties(ui, &mut o, &mut ed, &mut ps));
        });
        assert_eq!(ps.spec[4].buffer, "ring lug M5");
        assert_eq!(ps.spec[3].buffer, "");
        let texts: Vec<String> = out
            .shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        let row = |label: &str| texts.iter().position(|t| t == label);
        assert!(
            row("Wire type") < row("From end") && row("From end") < row("To end"),
            "{texts:?}"
        );
        assert!(row("Wire type").is_some(), "{texts:?}");
    }

    /// The From end and To end fields offer the project's termination types; one picked is set
    /// on the wire at once (#2035).
    #[test]
    fn a_wire_end_takes_a_termination_type_picked_from_the_list() {
        use wc_core::geom::Point;
        let (_tmp, mut o) = crate::state::tests::project();
        let at = |x: f64| wc_core::Endpoint::Point {
            at: Point::new(x, 10.0),
        };
        o.add_wire(0, at(10.0), at(20.0), Vec::new());
        o.project.meta.terminations = vec!["ring lug M5".into(), "ferrule 1.5 mm²".into()];
        let ids: Vec<String> = o.project.pages[0].wires.iter().map(|w| w.id.clone()).collect();
        let mut ed = Editor::default();
        ed.selection = ids.iter().map(|id| Selection::Wire(id.clone())).collect();
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut frame = |o: &mut Open, ps: &mut PanelState, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, &mut ed, ps));
            })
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
        let _ = frame(&mut o, &mut ps, Vec::new());
        let texts = frame(&mut o, &mut ps, Vec::new());
        let arrows: Vec<egui::Pos2> = texts.iter().filter(|(t, _)| t == "▾").map(|(_, p)| *p).collect();
        assert_eq!(arrows.len(), 2, "one on From end and one on To end: {texts:?}");
        let _ = frame(&mut o, &mut ps, click(arrows[0]));
        let mut texts = frame(&mut o, &mut ps, Vec::new());
        if !texts.iter().any(|(t, _)| t == "ferrule 1.5 mm²") {
            texts = frame(&mut o, &mut ps, Vec::new());
        }
        let item = texts
            .iter()
            .find(|(t, _)| t == "ferrule 1.5 mm²")
            .map(|(_, p)| *p)
            .unwrap_or_else(|| unreachable!("the menu lists the types: {texts:?}"));
        let _ = frame(&mut o, &mut ps, click(item));
        let w = &o.project.pages[0].wires[0];
        assert_eq!(w.spec.from_end.as_deref(), Some("ferrule 1.5 mm²"));
        assert_eq!(w.spec.to_end, None);
        assert_eq!(ps.spec[3].buffer, "ferrule 1.5 mm²");
    }

    #[test]
    fn a_wire_colour_draft_is_dropped_when_the_page_becomes_held() {
        use wc_core::geom::Point;
        let (_tmp, mut o) = crate::state::tests::project();
        let at = |x: f64| wc_core::Endpoint::Point {
            at: Point::new(x, 10.0),
        };
        o.add_wire(0, at(10.0), at(20.0), Vec::new());
        o.add_wire(0, at(30.0), at(40.0), Vec::new());
        let ids: Vec<String> = o.project.pages[0].wires.iter().map(|w| w.id.clone()).collect();
        o.set_wire_spec(0, &ids, SpecPart::Colour, Some("BU".into()));
        let mut ed = Editor::default();
        ed.selection = ids.iter().map(|id| Selection::Wire(id.clone())).collect();
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ed: &mut Editor, ps: &mut PanelState| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        };
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.spec[1].buffer, "BU");
        // RD half typed for both wires: kept while the page is yours.
        ps.spec[1].buffer = "RD".into();
        ps.spec[1].dirty = true;
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.spec[1].buffer, "RD", "a draft stays on your own page");
        // Then Ola opens the page: the field shows the project's colour again.
        let before = o.project.clone();
        let page = o.project.pages[0].id.clone();
        ed.held_by.insert(page, "Ola".into());
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.spec[1].buffer, "BU");
        assert!(!ps.spec[1].dirty);
        assert_eq!(o.project, before);
    }

    #[test]
    fn the_same_item_id_on_another_page_loads_that_pages_values() -> Result<(), Box<dyn std::error::Error>> {
        let (_tmp, mut o) = crate::state::tests::project();
        for (page, tag) in [(0, "-K1"), (1, "-K2")] {
            o.project.pages[page].symbols.push(wc_core::PlacedSymbol {
                id: "s1".into(),
                symbol: "iec.coil".into(),
                at: wc_core::geom::Point::new(50.0, 50.0),
                rotation: Default::default(),
                mirror: false,
                tag: Some(DeviceTag::parse(tag)?),
            });
        }
        let mut ed = Editor::default();
        let mut ps = PanelState::default();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let frame = |o: &mut Open, ed: &mut Editor, ps: &mut PanelState| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        };
        ed.selection = vec![Selection::Symbol("s1".into())];
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.tag, "-K1");
        // Nothing selected for a frame, then s1 on the next page.
        ed.selection.clear();
        frame(&mut o, &mut ed, &mut ps);
        ed.page = 1;
        ed.selection = vec![Selection::Symbol("s1".into())];
        frame(&mut o, &mut ed, &mut ps);
        assert_eq!(ps.tag, "-K2");
        Ok(())
    }

    #[test]
    fn spec_drafts_are_forgotten_when_no_wire_rows_show() {
        let mut ps = PanelState::default();
        let mut wire = Editor::default();
        wire.selection = vec![Selection::Wire("w1".into())];
        ps.spec_for = (0, vec!["w1".into()]);
        forget_spec_unless_wires(&wire, &mut ps);
        assert_eq!(ps.spec_for, (0, vec!["w1".into()]), "the wire rows show: kept");
        let mut symbol = Editor::default();
        symbol.selection = vec![Selection::Symbol("s1".into())];
        forget_spec_unless_wires(&symbol, &mut ps);
        assert_eq!(ps.spec_for, (0, Vec::new()), "a symbol shows: forgotten");
    }

    /// A properties panel showing free drawings on the first page, driven a frame at a time.
    struct ShapePanel {
        _tmp: tempfile::TempDir,
        o: Open,
        ed: Editor,
        ps: PanelState,
        ctx: egui::Context,
        /// The drawings' indices on the page.
        at: Vec<usize>,
    }

    impl ShapePanel {
        fn new(shapes: &[Shape]) -> Self {
            let (_tmp, mut o) = crate::state::tests::project();
            let mut at = Vec::new();
            for g in shapes {
                at.push(o.project.pages[0].graphics.len());
                o.add_graphic(0, g.clone());
            }
            let mut ed = Editor::default();
            ed.selection = vec![Selection::Graphic(at[0])];
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            let mut me = Self {
                _tmp,
                o,
                ed,
                ps: PanelState::default(),
                ctx,
                at,
            };
            // Grids lay out over a frame before they show.
            me.frame(Vec::new());
            me.frame(Vec::new());
            me
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let (o, ed, ps) = (&mut self.o, &mut self.ed, &mut self.ps);
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }

        /// Tab `n` times from nothing focused.
        fn tab(&mut self, n: usize) {
            for _ in 0..n {
                self.key(egui::Key::Tab);
            }
        }

        /// Replace the focused field's text with `text`.
        fn typed(&mut self, text: &str) {
            self.frame(vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text(text.into()),
            ]);
        }

        /// Replace the focused field's text with `text` and press Enter, all in one frame.
        fn typed_and_entered(&mut self, text: &str) {
            self.frame(vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text(text.into()),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                },
            ]);
        }

        fn drawing(&self, k: usize) -> Shape {
            self.o.project.pages[0].graphics[self.at[k]].clone()
        }

        /// A frame in which `f` runs first, before the panel is drawn.
        fn frame_with(&mut self, f: impl FnOnce(&egui::Context)) {
            self.frame_events_with(Vec::new(), f);
        }

        /// A frame of `events` in which `f` runs first, before the panel is drawn.
        fn frame_events_with(&mut self, events: Vec<egui::Event>, f: impl FnOnce(&egui::Context)) {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let (o, ed, ps) = (&mut self.o, &mut self.ed, &mut self.ps);
            let mut f = Some(f);
            let _ = self.ctx.run(input, |ctx| {
                if let Some(f) = f.take() {
                    f(ctx);
                }
                egui::CentralPanel::default().show(ctx, |ui| properties(ui, o, ed, ps));
            });
        }
    }

    fn text(s: &str) -> Shape {
        Shape::Text {
            at: wc_core::geom::Point::new(20.0, 20.0),
            text: s.into(),
            height: 3.5,
            align: Default::default(),
            angle: 0.0,
        }
    }

    /// The tabs from nothing focused to a text drawing's text field.
    fn tabs_to_text() -> Result<usize, &'static str> {
        for n in 1..30 {
            let mut p = ShapePanel::new(&[text("a")]);
            p.tab(n);
            p.typed("b");
            p.key(egui::Key::Enter);
            if p.drawing(0) == text("b") {
                return Ok(n);
            }
        }
        Err("no text field reached by tabbing")
    }

    fn circle(x: f64, r: f64) -> Shape {
        Shape::Circle {
            center: wc_core::geom::Point::new(x, 50.0),
            radius: r,
            filled: false,
        }
    }

    /// The tabs from nothing focused to a circle's radius field: found by typing a new radius
    /// after each count until one lands there.
    fn tabs_to_radius() -> Result<usize, &'static str> {
        for n in 1..30 {
            let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
            p.tab(n);
            p.typed("7");
            p.key(egui::Key::Enter);
            if p.drawing(0) == circle(100.0, 7.0) {
                return Ok(n);
            }
        }
        Err("no radius field reached by tabbing")
    }

    fn picture(x: f64, y: f64, w: f64, h: f64) -> Shape {
        Shape::Picture {
            min: wc_core::geom::Point::new(x, y),
            max: wc_core::geom::Point::new(x + w, y + h),
            file: "logo.png".into(),
        }
    }

    /// The tabs from nothing focused to a picture's Width field (#2144).
    fn tabs_to_picture_width() -> Result<usize, &'static str> {
        for n in 1..30 {
            let mut p = ShapePanel::new(&[picture(40.0, 40.0, 30.0, 20.0)]);
            p.ps.picture_free = true;
            p.tab(n);
            p.typed("33");
            p.key(egui::Key::Enter);
            if p.drawing(0) == picture(40.0, 40.0, 33.0, 20.0) {
                return Ok(n);
            }
        }
        Err("no width field reached by tabbing")
    }

    /// A picture's Width, Height, X and Y are typed in the panel (#2144): proportions kept by
    /// default, set on their own with "Keep proportions" off, one undo step each, never a side
    /// under 1 mm, and nothing on a page someone else holds.
    #[test]
    fn a_pictures_size_and_position_are_typed_in_the_panel() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_picture_width()?;
        let mut p = ShapePanel::new(&[picture(40.0, 40.0, 30.0, 20.0)]);
        assert!(!p.ps.picture_free, "Keep proportions is on by default");
        let mark = p.o.undo_mark();
        // Width with proportions kept: the height follows.
        p.tab(n);
        p.typed("60");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), picture(40.0, 40.0, 60.0, 40.0));
        assert_eq!(p.o.undo_mark(), mark + 1, "one undo step");

        // Height on its own with Keep proportions off.
        p.ps.picture_free = true;
        p.key(egui::Key::Escape);
        p.frame(Vec::new());
        p.tab(n + 1);
        p.typed("50");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), picture(40.0, 40.0, 60.0, 50.0));
        assert_eq!(p.o.undo_mark(), mark + 2);

        // X moves it, keeping its size.
        p.key(egui::Key::Escape);
        p.frame(Vec::new());
        p.tab(n - 2);
        p.typed("10");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), picture(10.0, 40.0, 60.0, 50.0));

        // A side under 1 mm is refused with its reason.
        p.key(egui::Key::Escape);
        p.frame(Vec::new());
        p.tab(n);
        p.typed("0.5");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), picture(10.0, 40.0, 60.0, 50.0));
        assert_eq!(
            p.ps.shape_error.as_deref(),
            Some("A picture side must be 1 mm or more.")
        );

        // A negative Width or Height is refused, with proportions kept or not (#2148 review).
        for (free, field) in [(false, n), (true, n), (false, n + 1), (true, n + 1)] {
            p.ps.picture_free = free;
            let mark = p.o.undo_mark();
            p.key(egui::Key::Escape);
            p.frame(Vec::new());
            p.tab(field);
            p.typed("-15");
            p.key(egui::Key::Enter);
            assert_eq!(
                p.drawing(0),
                picture(10.0, 40.0, 60.0, 50.0),
                "free {free}, tab {field}"
            );
            assert_eq!(p.o.undo_mark(), mark, "no undo step: free {free}, tab {field}");
            assert_eq!(
                p.ps.shape_error.as_deref(),
                Some("A picture side must be 1 mm or more.")
            );
        }
        p.ps.picture_free = true;

        // Undo takes back one change at a time.
        assert!(p.o.undo());
        assert_eq!(p.drawing(0), picture(40.0, 40.0, 60.0, 50.0));
        assert!(p.o.undo());
        assert_eq!(p.drawing(0), picture(40.0, 40.0, 60.0, 40.0));
        assert!(p.o.undo());
        assert_eq!(p.drawing(0), picture(40.0, 40.0, 30.0, 20.0));

        // On a page someone else holds nothing is changed.
        let mut p = ShapePanel::new(&[picture(40.0, 40.0, 30.0, 20.0)]);
        let page = p.o.project.pages[0].id.clone();
        p.ed.held_by.insert(page, "Ola".into());
        let (before, mark) = (p.o.project.clone(), p.o.undo_mark());
        p.tab(n);
        // The fields are shown disabled there: tabbing reaches none of them.
        assert_eq!(p.ctx.memory(|m| m.focused()), None, "no field takes the focus");
        p.typed("60");
        p.key(egui::Key::Enter);
        assert_eq!(p.o.project, before, "nothing was changed");
        assert_eq!(p.o.undo_mark(), mark, "no undo step");
        Ok(())
    }

    /// A picture under 1 mm a side (imported so) moves by its X without its width read as
    /// changed by rounding (#2148 review).
    #[test]
    fn a_tiny_picture_moves_by_its_x() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_picture_width()?;
        let mut p = ShapePanel::new(&[picture(0.0, 0.0, 0.2, 0.2)]);
        p.tab(n - 2);
        p.typed("100");
        p.key(egui::Key::Enter);
        assert_eq!(p.ps.shape_error, None);
        let Shape::Picture { min, max, .. } = p.drawing(0) else {
            unreachable!("still a picture")
        };
        assert_eq!(min, wc_core::geom::Point::new(100.0, 0.0));
        assert!((max.x - 100.2).abs() < 1e-9 && (max.y - 0.2).abs() < 1e-9, "{max:?}");
        Ok(())
    }

    #[test]
    fn keep_proportions_scales_the_other_side() {
        let mut v = vec![0.0, 0.0, 30.0, 20.0];
        keep_proportions(&mut v, 2, 15.0);
        assert_eq!(v, vec![0.0, 0.0, 30.0, 10.0], "the height follows a width change");
        let mut v = vec![0.0, 0.0, 30.0, 20.0];
        keep_proportions(&mut v, 3, 40.0);
        assert_eq!(v, vec![0.0, 0.0, 60.0, 20.0], "the width follows a height change");
        let mut v = vec![0.0, 0.0, 0.0, 20.0];
        keep_proportions(&mut v, 2, 5.0);
        assert_eq!(v, vec![0.0, 0.0, 0.0, 20.0], "no proportions to keep");
    }

    #[test]
    fn a_radius_typed_in_the_panel_is_one_undo_step() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        let mark = p.o.undo_mark();
        p.tab(n);
        p.typed("7");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), circle(100.0, 7.0));
        assert_eq!(p.o.undo_mark(), mark + 1, "one undo step");
        assert!(p.o.undo());
        assert_eq!(p.drawing(0), circle(100.0, 5.0));
        Ok(())
    }

    #[test]
    fn a_radius_field_tabbed_through_or_spoiled_changes_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        // Shown to six decimals: read back as it was.
        for typed in [None, Some("7x")] {
            let mut p = ShapePanel::new(&[circle(100.0, 7.123_456_789)]);
            let (before, mark) = (p.o.project.clone(), p.o.undo_mark());
            p.tab(n);
            if let Some(t) = typed {
                // "7" first, a number of its own, then spoiled.
                p.typed(&t[..1]);
                p.frame(vec![egui::Event::Text(t[1..].into())]);
            }
            p.key(egui::Key::Enter);
            p.key(egui::Key::Tab);
            p.frame(Vec::new());
            assert_eq!(p.o.project, before, "{typed:?}: nothing changed");
            assert_eq!(p.o.undo_mark(), mark, "{typed:?}: no undo step");
        }
        Ok(())
    }

    #[test]
    fn a_radius_typed_for_one_circle_does_not_go_to_the_next_one_selected() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0), circle(150.0, 5.0)]);
        p.tab(n);
        p.typed("7");
        // Another circle selected while the field has the typing, then Enter.
        p.ed.selection = vec![Selection::Graphic(p.at[1])];
        p.frame(Vec::new());
        p.key(egui::Key::Enter);
        p.frame(Vec::new());
        assert_eq!(
            p.drawing(1),
            circle(150.0, 5.0),
            "the circle selected after keeps its radius"
        );
        assert_eq!(p.drawing(0), circle(100.0, 5.0), "the draft was dropped with its field");
        Ok(())
    }

    #[test]
    fn a_radius_set_while_the_circle_was_moved_leaves_it_where_it_went() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("7");
        // Moved meanwhile (the assistant, a guest's change).
        let i = p.at[0];
        p.o.project.pages[0].graphics[i] = circle(120.0, 5.0);
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), circle(120.0, 7.0));
        Ok(())
    }

    #[test]
    fn a_radius_of_zero_is_refused_with_its_reason() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), circle(100.0, 5.0));
        assert_eq!(p.ps.shape_error.as_deref(), Some("The radius must be above zero."));
        Ok(())
    }

    #[test]
    fn a_radius_being_typed_changes_nothing_when_the_page_becomes_held() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("7");
        let (before, mark) = (p.o.project.clone(), p.o.undo_mark());
        let page = p.o.project.pages[0].id.clone();
        p.ed.held_by.insert(page, "Ola".into());
        p.frame(Vec::new());
        p.key(egui::Key::Enter);
        assert_eq!(p.o.project, before, "nothing was changed");
        assert_eq!(p.o.undo_mark(), mark, "no undo step");
        Ok(())
    }

    #[test]
    fn escape_drops_a_radius_changed_with_an_arrow_key() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        let (before, mark) = (p.o.project.clone(), p.o.undo_mark());
        p.tab(n);
        p.key(egui::Key::ArrowUp);
        p.key(egui::Key::Escape);
        p.frame(Vec::new());
        assert_eq!(p.o.project, before);
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_refusal_shown_goes_when_a_good_value_is_entered() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        // The radius it has, entered again: no change, and no refusal shown any more.
        p.tab(n);
        p.typed("5");
        p.key(egui::Key::Enter);
        assert_eq!(p.ps.shape_error, None);
        assert_eq!(p.drawing(0), circle(100.0, 5.0));
        Ok(())
    }

    #[test]
    fn a_radius_typed_for_a_circle_deleted_meanwhile_does_not_go_to_the_next_one()
    -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0), circle(150.0, 5.0)]);
        p.tab(n);
        p.typed("7");
        // The circle is deleted (by the assistant); the next one takes its place in the list.
        let i = p.at[0];
        p.o.project.pages[0].graphics.remove(i);
        p.key(egui::Key::Enter);
        p.frame(Vec::new());
        assert_eq!(p.o.project.pages[0].graphics[i], circle(150.0, 5.0));
        Ok(())
    }

    #[test]
    fn a_field_tabbed_into_as_another_commits_keeps_a_change_made_meanwhile() -> Result<(), Box<dyn std::error::Error>>
    {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        // Centre Y, then Tab: Y is committed and the radius field takes the focus.
        p.tab(n - 1);
        p.typed("60");
        p.key(egui::Key::Tab);
        let i = p.at[0];
        assert_eq!(p.o.project.pages[0].graphics[i], circle(100.0, 5.0).moved_y(60.0));
        // The radius changes elsewhere while its field has the focus, then the field is left
        // untouched: the change stays.
        p.o.project.pages[0].graphics[i] = circle(100.0, 9.0).moved_y(60.0);
        p.frame(Vec::new());
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        assert_eq!(p.o.project.pages[0].graphics[i], circle(100.0, 9.0).moved_y(60.0));
        Ok(())
    }

    #[test]
    fn a_refusal_stays_while_another_field_is_only_tabbed_through() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        // Centre X, then on to Centre Y: the radius was not entered again.
        p.tab(n - 2);
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        assert!(p.ps.shape_error.is_some(), "the radius's refusal is still shown");
        Ok(())
    }

    #[test]
    fn a_field_focused_in_the_frame_another_commits_keeps_a_change_made_meanwhile()
    -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let radius = {
            let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
            p.tab(n);
            p.ctx.memory(|m| m.focused()).ok_or("the radius field has the focus")?
        };
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n - 1);
        p.typed("60");
        // In one frame Centre Y ends and the radius field takes the focus.
        p.frame_with(|ctx| ctx.memory_mut(|m| m.request_focus(radius)));
        let i = p.at[0];
        assert_eq!(p.o.project.pages[0].graphics[i], circle(100.0, 5.0).moved_y(60.0));
        assert_eq!(p.ctx.memory(|m| m.focused()), Some(radius));
        let mark = p.o.undo_mark();
        // The radius changes elsewhere while its field has the focus, then the field is left
        // untouched: the change stays, with no step of its own.
        p.o.project.pages[0].graphics[i] = circle(100.0, 9.0).moved_y(60.0);
        p.frame(Vec::new());
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        assert_eq!(p.o.project.pages[0].graphics[i], circle(100.0, 9.0).moved_y(60.0));
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_radius_dragged_as_another_field_commits_is_one_step_of_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let radius = {
            let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
            p.tab(n);
            p.ctx.memory(|m| m.focused()).ok_or("the radius field has the focus")?
        };
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        let rect = p.ctx.read_response(radius).ok_or("the radius field is shown")?.rect;
        p.tab(n - 1);
        let y = p.ctx.memory(|m| m.focused()).ok_or("Centre Y has the focus")?;
        p.typed("60");
        let mark = p.o.undo_mark();
        let at = rect.center();
        let pointer = |x: f32, pressed: Option<bool>| {
            let mut ev = vec![egui::Event::PointerMoved(egui::pos2(at.x + x, at.y))];
            if let Some(pressed) = pressed {
                ev.push(egui::Event::PointerButton {
                    pos: egui::pos2(at.x + x, at.y),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ev
        };
        // Pressing on the radius ends Centre Y ("60"); as the radius is dragged, Centre Y
        // takes the focus (from the keyboard) and ends again.
        p.frame(pointer(0.0, Some(true)));
        p.frame(pointer(20.0, None));
        p.frame_with(|ctx| ctx.memory_mut(|m| m.request_focus(y)));
        p.frame(pointer(30.0, None));
        p.frame_with(|ctx| ctx.memory_mut(|m| m.surrender_focus(y)));
        p.frame(pointer(40.0, None));
        p.frame(pointer(40.0, Some(false)));
        p.frame(Vec::new());
        let i = p.at[0];
        let Shape::Circle { center, radius: r, .. } = p.o.project.pages[0].graphics[i] else {
            return Err("still a circle".into());
        };
        assert_eq!(center.y, 60.0);
        assert!(r > 5.0, "dragged: {r}");
        // One step for Centre Y, one for the whole drag.
        p.o.undo();
        let Shape::Circle { center, radius: r, .. } = p.o.project.pages[0].graphics[i] else {
            return Err("still a circle".into());
        };
        assert_eq!((center.y, r), (60.0, 5.0), "the drag is undone in one step");
        p.o.undo();
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_good_value_ended_with_a_refused_one_is_kept() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let radius = {
            let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
            p.tab(n);
            p.ctx.memory(|m| m.focused()).ok_or("the radius field has the focus")?
        };
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        let rect = p.ctx.read_response(radius).ok_or("the radius field is shown")?.rect;
        let y = {
            p.tab(n - 1);
            let y = p.ctx.memory(|m| m.focused()).ok_or("Centre Y has the focus")?;
            p.key(egui::Key::Escape);
            p.frame(Vec::new());
            y
        };
        let at = rect.center();
        let pointer = |x: f32, pressed: Option<bool>| {
            let mut ev = vec![egui::Event::PointerMoved(egui::pos2(at.x + x, at.y))];
            if let Some(pressed) = pressed {
                ev.push(egui::Event::PointerButton {
                    pos: egui::pos2(at.x + x, at.y),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ev
        };
        // The radius is dragged below nothing while Centre Y is typed in; both end in one frame.
        p.frame(pointer(0.0, Some(true)));
        p.frame(pointer(-20.0, None));
        p.frame_with(|ctx| ctx.memory_mut(|m| m.request_focus(y)));
        p.typed("60");
        p.frame(pointer(-90.0, None));
        p.frame_events_with(pointer(-90.0, Some(false)), |ctx| {
            ctx.memory_mut(|m| m.surrender_focus(y))
        });
        p.frame(Vec::new());
        let i = p.at[0];
        assert_eq!(
            p.o.project.pages[0].graphics[i],
            circle(100.0, 5.0).moved_y(60.0),
            "Centre Y is kept"
        );
        assert!(p.ps.shape_error.is_some(), "the radius's refusal is shown");
        assert_eq!(p.ps.shape_refused.keys().copied().collect::<Vec<_>>(), [2]);
        Ok(())
    }

    fn arc(radius: f64, start: f64, end: f64) -> Shape {
        Shape::Arc {
            center: wc_core::geom::Point::new(100.0, 50.0),
            radius,
            start,
            end,
        }
    }

    #[test]
    fn each_refused_field_keeps_its_reason_until_it_is_entered_again() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[arc(5.0, 0.0, 90.0)]);
        // Radius 0, then an end angle at the start angle: both refused.
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        p.tab(n + 2);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), arc(5.0, 0.0, 90.0));
        assert_eq!(p.ps.shape_refused.keys().copied().collect::<Vec<_>>(), [2, 4]);
        // The end angle entered again: its reason goes, the radius's stays.
        p.tab(n + 2);
        p.typed("90");
        p.key(egui::Key::Enter);
        assert_eq!(p.ps.shape_refused.keys().copied().collect::<Vec<_>>(), [2]);
        assert!(p.ps.shape_error.is_some(), "the radius's refusal is still shown");
        Ok(())
    }

    #[test]
    fn a_value_typed_and_entered_in_one_frame_takes_the_refusal_back() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        p.tab(n);
        p.typed_and_entered("4");
        assert_eq!(p.drawing(0), circle(100.0, 4.0));
        assert!(p.ps.shape_error.is_none(), "{:?}", p.ps.shape_error);
        Ok(())
    }

    #[test]
    fn a_refused_value_entered_again_too_near_the_stored_one_to_change_it_is_still_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 0.00005)]);
        p.tab(n);
        p.typed("-1");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        let mark = p.o.undo_mark();
        // 0 is within reach of the stored 0.00005, so nothing is set, but it is no radius.
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some(), "0 is no radius: the refusal stays");
        assert_eq!(p.drawing(0), circle(100.0, 0.00005));
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_refusal_stays_when_its_field_is_spoiled_or_tabbed_through() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        let mark = p.o.undo_mark();
        // Text that is no number.
        p.tab(n);
        p.typed("7");
        p.frame(vec![egui::Event::Text("x".into())]);
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some(), "spoiled: still shown");
        // Tabbed through.
        p.tab(n);
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        assert!(p.ps.shape_error.is_some(), "tabbed through: still shown");
        assert_eq!(p.drawing(0), circle(100.0, 5.0));
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_value_stepped_and_entered_in_one_frame_takes_the_refusal_back() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        p.tab(n);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        p.frame(vec![key(egui::Key::ArrowUp), key(egui::Key::Enter)]);
        assert_ne!(p.drawing(0), circle(100.0, 5.0), "the arrow key stepped the radius");
        assert!(p.ps.shape_error.is_none(), "{:?}", p.ps.shape_error);
        Ok(())
    }

    #[test]
    fn a_modified_arrow_key_as_a_field_is_left_is_no_entry() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 7.123456789)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        p.tab(n);
        // Ctrl+ArrowUp steps nothing; egui reads the shown 7.123457 back as Enter ends the field.
        p.frame(vec![
            egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        ]);
        assert!(p.ps.shape_error.is_some(), "no value was entered: still shown");
        assert_eq!(p.drawing(0), circle(100.0, 7.123456789));
        Ok(())
    }

    #[test]
    fn a_refusal_stays_when_a_field_with_more_decimals_than_shown_is_tabbed_through()
    -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 7.123456789)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        let mark = p.o.undo_mark();
        // egui reads the shown 7.123457 back as the field loses focus: no text was entered.
        p.tab(n);
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        assert!(p.ps.shape_error.is_some(), "tabbed through: still shown");
        assert_eq!(p.drawing(0), circle(100.0, 7.123456789));
        assert_eq!(p.o.undo_mark(), mark);
        Ok(())
    }

    #[test]
    fn a_text_being_typed_keeps_its_field_when_a_drawing_is_added_after_it() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_text()?;
        let mut p = ShapePanel::new(&[text("a")]);
        p.tab(n);
        p.typed("b");
        p.o.project.pages[0].graphics.push(circle(100.0, 5.0));
        p.frame(Vec::new());
        p.key(egui::Key::Enter);
        assert_eq!(p.drawing(0), text("b"));
        Ok(())
    }

    #[test]
    fn a_text_being_typed_does_not_go_to_a_drawing_moved_into_its_place() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_text()?;
        // Two texts alike: the second takes the first's place when it is deleted.
        let mut p = ShapePanel::new(&[text("a"), text("a")]);
        p.tab(n);
        p.typed("b");
        let i = p.at[0];
        p.o.project.pages[0].graphics.remove(i);
        p.frame(Vec::new());
        p.key(egui::Key::Enter);
        p.frame(Vec::new());
        assert_eq!(p.o.project.pages[0].graphics[i], text("a"), "Enter");
        // Nor through the height field: it writes the text the drawing has.
        p.tab(n + 1);
        p.key(egui::Key::ArrowUp);
        p.key(egui::Key::Tab);
        p.frame(Vec::new());
        let Shape::Text { text: now, height, .. } = &p.o.project.pages[0].graphics[i] else {
            return Err("still a text".into());
        };
        assert_eq!(now, "a", "Height");
        assert!(*height > 3.5, "the height was set: {height}");
        Ok(())
    }

    #[test]
    fn a_refusal_goes_when_a_drawing_of_another_kind_takes_its_place() -> Result<(), Box<dyn std::error::Error>> {
        let n = tabs_to_radius()?;
        let mut p = ShapePanel::new(&[circle(100.0, 5.0)]);
        p.tab(n);
        p.typed("0");
        p.key(egui::Key::Enter);
        assert!(p.ps.shape_error.is_some());
        // A polyline in the circle's place has no radius: the refusal is not its own.
        let i = p.at[0];
        p.o.project.pages[0].graphics[i] = Shape::Polyline {
            points: vec![
                wc_core::Point::new(10.0, 10.0),
                wc_core::Point::new(20.0, 10.0),
                wc_core::Point::new(20.0, 20.0),
            ],
            closed: false,
            filled: false,
        };
        p.frame(Vec::new());
        assert_eq!(p.ps.shape_error, None);
        assert!(p.ps.shape_refused.is_empty());
        Ok(())
    }

    trait MovedY {
        fn moved_y(self, y: f64) -> Shape;
    }

    impl MovedY for Shape {
        fn moved_y(mut self, y: f64) -> Shape {
            if let Shape::Circle { center, .. } = &mut self {
                center.y = y;
            }
            self
        }
    }

    #[test]
    fn a_dimension_shows_the_points_it_measures_not_its_bounds() {
        let d = Shape::Dimension {
            a: wc_core::Point::new(10.0, 20.0),
            b: wc_core::Point::new(40.0, 60.0),
            offset: 100.0,
            height: 2.5,
        };
        assert_eq!(
            drawing_rows(&d),
            vec![
                ("Length", "50 mm".to_string()),
                ("From", "10.0, 20.0 mm".to_string()),
                ("To", "40.0, 60.0 mm".to_string()),
            ]
        );
        let line = Shape::Line {
            a: wc_core::Point::new(5.0, 1.0),
            b: wc_core::Point::new(2.0, 3.0),
        };
        assert_eq!(
            drawing_rows(&line),
            vec![("From", "2.0, 1.0 mm".to_string()), ("To", "5.0, 3.0 mm".to_string())]
        );
    }
}
