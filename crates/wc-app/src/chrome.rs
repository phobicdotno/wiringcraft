//! Menus, the classic icon toolbar and the optional ribbon. All three show actions from the
//! same registry, so switching layouts never hides a command.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::actions::{Action, HOME_TAB, RIBBON, TOOLBAR};
use crate::icons;
use crate::prefs::Chrome;
use crate::theme::Theme;

/// What the chrome needs to know to draw a button: is it pressed (a current tool or a toggle
/// that is on), and can it be used right now.
pub trait Status {
    fn active(&self, a: Action) -> bool;
    fn enabled(&self, a: Action) -> bool;
    /// The recently opened project folders, newest first, for File > Recent projects.
    fn recent(&self) -> &[PathBuf] {
        &[]
    }
}

/// A shortcut hint (an action's `shortcut`) as the keys are on `os`: the Ctrl shortcuts are
/// matched with the Command key, which on a Mac is Cmd, not Ctrl (#1492).
pub fn shortcut_hint(os: egui::os::OperatingSystem, shortcut: &str) -> String {
    match shortcut.strip_prefix("Ctrl+") {
        Some(rest) if os == egui::os::OperatingSystem::Mac => format!("Cmd+{rest}"),
        _ => shortcut.to_owned(),
    }
}

/// An action's `tip` as the keys are on `os`: a Ctrl shortcut named in the text (Redo's
/// Ctrl+Shift+Z) is Cmd on a Mac, as in [`shortcut_hint`].
pub fn tip_hint(os: egui::os::OperatingSystem, tip: &str) -> String {
    if os == egui::os::OperatingSystem::Mac {
        tip.replace("Ctrl+", "Cmd+")
    } else {
        tip.to_owned()
    }
}

#[derive(Default)]
pub struct ChromeState {
    pub ribbon_tab: usize,
    /// The recent project picked from File > Recent projects or the ribbon's list this frame,
    /// for the app to open.
    pub open_recent: Option<PathBuf>,
    /// The recent project taken off the list from File > Recent projects or the ribbon's list
    /// this frame, for the app to forget.
    pub forget_recent: Option<PathBuf>,
}

impl ChromeState {
    /// The chrome with ribbon tab `ribbon_tab` open (from the preferences); a tab the ribbon
    /// does not have (an edited or older file) opens the first one, not an empty ribbon.
    pub fn with_ribbon_tab(ribbon_tab: usize) -> Self {
        Self {
            ribbon_tab: if ribbon_tab < RIBBON.len() {
                ribbon_tab
            } else {
                HOME_TAB
            },
            open_recent: None,
            forget_recent: None,
        }
    }
}

/// One entry of a classic menu.
#[derive(Clone, Copy, Debug)]
enum Item {
    /// A command.
    Do(Action),
    /// A line between two groups of entries.
    Line,
    /// A muted heading over the group of entries under it.
    Heading(&'static str),
    /// A submenu.
    Sub(&'static str, &'static [Item]),
}

use Item::{Do, Heading, Line, Sub};

/// File > Import, grouped by what comes in (#2055).
const IMPORT_MENU: &[Item] = &[
    Heading("Projects and drawings"),
    Do(Action::ImportEplan),
    Do(Action::ImportSwe),
    Do(Action::ImportArchive),
    Do(Action::ImportPageDwg),
    Do(Action::ImportPageDxf),
    Do(Action::ImportPdf),
    Do(Action::ImportAml),
    Line,
    Heading("Libraries and parts"),
    Do(Action::ImportSweLibrary),
    Do(Action::ImportPartsEdz),
    Do(Action::ImportPartsBmecat),
    Do(Action::ImportPartsCsv),
    Line,
    Heading("Data"),
    Do(Action::ImportPlcCsv),
    Do(Action::ImportWagoConfigurator),
];

/// File > Export, grouped by what goes out (#2055).
const EXPORT_MENU: &[Item] = &[
    Heading("Documents"),
    Do(Action::ExportPdf),
    Do(Action::ExportDrawings),
    Line,
    Heading("Data"),
    Do(Action::ExportAml),
    Do(Action::ExportCutList),
    Do(Action::ExportWagoMarking),
    Do(Action::ExportWagoConfigurator),
];

/// View > Dockable panels: show or hide each side panel, and save, restore or reset their
/// layout (#2034).
const DOCK_MENU: &[Item] = &[
    Heading("Show"),
    Do(Action::PanePages),
    Do(Action::PanePanels),
    Do(Action::PaneDevices),
    Do(Action::PaneSymbols),
    Do(Action::PaneProperties),
    Do(Action::PaneComments),
    Do(Action::Layers),
    Do(Action::Assistant),
    Line,
    Heading("Panel layout"),
    Do(Action::SavePanelLayout),
    Do(Action::RestorePanelLayout),
    Do(Action::ResetPanelLayout),
];

const MENUS: &[(&str, &[Item])] = &[
    (
        "File",
        &[
            Do(Action::NewProject),
            Do(Action::Open),
            Do(Action::OpenArchive),
            Do(Action::OpenRecent),
            Do(Action::ProjectManager),
            Do(Action::Save),
            Do(Action::SaveAs),
            Do(Action::SaveAsTemplate),
            Do(Action::CloseProject),
            Line,
            Do(Action::ArchiveProject),
            Do(Action::Unarchive),
            Do(Action::UnarchiveOpen),
            Line,
            Sub("Import", IMPORT_MENU),
            Sub("Export", EXPORT_MENU),
            Line,
            Do(Action::Print),
            Do(Action::PageSetup),
            Do(Action::PrintSetup),
            Line,
            Do(Action::ProjectProps),
            Do(Action::Translations),
            Line,
            Do(Action::Exit),
        ],
    ),
    (
        "Edit",
        &[
            Do(Action::Undo),
            Do(Action::Redo),
            Line,
            Do(Action::Cut),
            Do(Action::Copy),
            Do(Action::Paste),
            Do(Action::Duplicate),
            Do(Action::SelectAll),
            Line,
            Do(Action::Rotate),
            Do(Action::Mirror),
            Do(Action::Delete),
        ],
    ),
    (
        "Insert",
        &[
            Do(Action::Select),
            Do(Action::PlaceSymbol),
            Do(Action::DrawWire),
            Do(Action::ToggleAutoWire),
            Line,
            Do(Action::InsertMacro),
            Do(Action::SaveMacro),
            Line,
            Do(Action::InsertPicture),
        ],
    ),
    (
        "Page",
        &[
            Do(Action::AddPage),
            Do(Action::CoverPage),
            Do(Action::PageTemplate),
            Do(Action::DuplicatePage),
            Do(Action::SavePageMacro),
            Do(Action::PageProps),
            Do(Action::RenumberPages),
            Line,
            Do(Action::PageUp),
            Do(Action::PageDown),
            Do(Action::NewPageFolder),
            Do(Action::MovePageToFolder),
            Do(Action::RenamePageFolder),
            Line,
            Do(Action::DeletePage),
            Line,
            Do(Action::NewPanel),
            Do(Action::NewDoorPanel),
            Do(Action::ArrangePanel),
            Do(Action::CopyPanel),
            Do(Action::DeletePanel),
        ],
    ),
    (
        "View",
        &[
            Heading("Navigation"),
            Do(Action::PrevPage),
            Do(Action::NextPage),
            Do(Action::GoToPage),
            Line,
            Heading("Zoom"),
            Do(Action::ZoomArea),
            Do(Action::ZoomFit),
            Do(Action::ZoomIn),
            Do(Action::ZoomOut),
            Do(Action::PanTool),
            Line,
            Heading("Drawing options"),
            Do(Action::ToggleGrid),
            Do(Action::ToggleSnap),
            Do(Action::ToggleOrtho),
            Do(Action::ToggleObjectSnap),
            Do(Action::ToggleLineWeights),
            Do(Action::Parameters),
            Line,
            Sub("Dockable panels", DOCK_MENU),
            Line,
            Do(Action::ToggleChrome),
            Do(Action::ToggleTheme),
        ],
    ),
    (
        "Library",
        &[
            Do(Action::LibraryManager),
            Line,
            Do(Action::LibraryStatus),
            Do(Action::LibraryUpdate),
            Line,
            Do(Action::NewSymbol),
            Do(Action::EditSymbol),
            Do(Action::ImportSymbols),
        ],
    ),
    (
        "Tools",
        &[
            Do(Action::Check),
            Do(Action::LiveCheck),
            Line,
            Do(Action::Reports),
            Do(Action::PlcRacks),
            Line,
            Do(Action::NumberWires),
            Do(Action::TerminalStrips),
            Do(Action::PotentialSpecs),
            Line,
            Do(Action::Find),
        ],
    ),
    (
        "Versions",
        &[
            Do(Action::Commit),
            Do(Action::NewBranch),
            Do(Action::History),
            Line,
            Do(Action::CommentTool),
            Do(Action::PageHistory),
            Line,
            Do(Action::ShareSession),
            Do(Action::JoinSession),
        ],
    ),
    (
        "Help",
        &[
            Do(Action::ReportProblem),
            Do(Action::RequestFunction),
            Do(Action::ReportMissing),
        ],
    ),
];

/// Every command in the menu entries `items`, submenus included, in menu order.
#[cfg(test)]
fn menu_actions(items: &[Item]) -> Vec<Action> {
    items
        .iter()
        .flat_map(|i| match i {
            Do(a) => vec![*a],
            Sub(_, sub) => menu_actions(sub),
            Line | Heading(_) => Vec::new(),
        })
        .collect()
}

/// WiringCraft's mark: a sheet corner with a wire running through two nodes.
pub fn logo(p: &egui::Painter, rect: Rect, t: &Theme) {
    p.rect_filled(rect, CornerRadius::same(5), t.accent);
    let s = rect.width() / 20.0;
    let at = |x: f32, y: f32| rect.min + Vec2::new(x * s, y * s);
    let white = Color32::WHITE;
    let st = Stroke::new(1.8 * s, white);
    p.add(egui::Shape::line(
        vec![at(4.0, 14.0), at(9.0, 14.0), at(9.0, 6.0), at(16.0, 6.0)],
        st,
    ));
    p.circle_filled(at(4.0, 14.0), 2.0 * s, white);
    p.circle_filled(at(16.0, 6.0), 2.0 * s, white);
}

/// A recent project folder as the start screen shows it: its name, why it cannot be opened
/// (`None` when it can), and the hover text, its whole path and that reason.
pub fn recent_entry(d: &Path) -> (String, Option<String>, String) {
    let name = d
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| d.display().to_string());
    let problem = crate::recent_problem(d);
    let hover = match &problem {
        None => d.display().to_string(),
        Some(why) => format!("{} ({why})", d.display()),
    };
    (name, problem, hover)
}

/// What was done in a list of recent projects.
#[derive(Clone, Debug, PartialEq)]
enum RecentPick {
    /// The project clicked, to open.
    Open(PathBuf),
    /// The project whose ✕ was clicked, to take off the list.
    Forget(PathBuf),
}

/// The recent projects as a list of buttons (File > Recent projects, the ribbon's drop-down),
/// as the start screen lists them: a folder that is gone shows muted and says why on hover,
/// and opening it says so as the start screen's does. Each entry has a ✕ that takes it off the
/// list, as the start screen's "Remove from recent projects" does (#2050).
fn recent_list(ui: &mut egui::Ui, recent: &[PathBuf]) -> Option<RecentPick> {
    let t = Theme::of(ui.ctx());
    if recent.is_empty() {
        ui.label(egui::RichText::new("No recent projects").color(t.muted));
        return None;
    }
    let mut picked = None;
    for d in recent {
        let (name, problem, hover) = recent_entry(d);
        let text = match problem {
            None => egui::RichText::new(name),
            Some(_) => egui::RichText::new(name).color(t.muted),
        };
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new("✕").frame(false))
                .on_hover_text(REMOVE_RECENT)
                .clicked()
            {
                picked = Some(RecentPick::Forget(d.clone()));
            }
            if ui.add(egui::Button::new(text)).on_hover_text(hover).clicked() {
                picked = Some(RecentPick::Open(d.clone()));
            }
        });
    }
    picked
}

/// The hover text of a recent list's ✕.
const REMOVE_RECENT: &str = "Remove from recent projects";

/// Hand a pick from a recent list to the app: a project to open or to forget.
fn take_recent_pick(pick: RecentPick, open: &mut Option<PathBuf>, forget: &mut Option<PathBuf>) {
    match pick {
        RecentPick::Open(d) => *open = Some(d),
        RecentPick::Forget(d) => *forget = Some(d),
    }
}

pub fn menu_bar(ui: &mut egui::Ui, state: &mut ChromeState, status: &dyn Status, out: &mut Vec<Action>) {
    let t = Theme::of(ui.ctx());
    egui::menu::bar(ui, |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        logo(ui.painter(), r, &t);
        ui.label(egui::RichText::new("WiringCraft").font(crate::theme::strong(13.0)));
        ui.add_space(6.0);
        for (name, items) in MENUS {
            ui.menu_button(*name, |ui| {
                ui.set_min_width(230.0);
                menu_items(ui, items, state, status, out);
            });
        }
    });
}

/// The entries of one open menu or submenu.
fn menu_items(ui: &mut egui::Ui, items: &[Item], state: &mut ChromeState, status: &dyn Status, out: &mut Vec<Action>) {
    for item in items {
        match item {
            Line => {
                ui.separator();
            }
            Heading(text) => {
                let t = Theme::of(ui.ctx());
                ui.add(egui::Label::new(egui::RichText::new(*text).size(10.5).color(t.muted)).selectable(false));
            }
            Sub(name, sub) => {
                ui.menu_button(*name, |ui| {
                    ui.set_min_width(230.0);
                    menu_items(ui, sub, state, status, out);
                });
            }
            Do(Action::OpenRecent) => {
                let info = Action::OpenRecent.info();
                ui.menu_button(info.label, |ui| {
                    ui.set_min_width(200.0);
                    match recent_list(ui, status.recent()) {
                        Some(RecentPick::Open(d)) => {
                            state.open_recent = Some(d);
                            ui.close_menu();
                        }
                        // The menu stays open, showing the shorter list.
                        Some(RecentPick::Forget(d)) => state.forget_recent = Some(d),
                        None => {}
                    }
                })
                .response
                .on_hover_text(tip_hint(ui.ctx().os(), info.tip));
            }
            Do(a) => {
                let info = a.info();
                let button = egui::Button::new(info.label)
                    .shortcut_text(shortcut_hint(ui.ctx().os(), info.shortcut))
                    .selected(status.active(*a));
                if ui
                    .add_enabled(status.enabled(*a), button)
                    .on_hover_text(tip_hint(ui.ctx().os(), info.tip))
                    .clicked()
                {
                    out.push(*a);
                    ui.close_menu();
                }
            }
        }
    }
}

/// A square icon button. Returns true when clicked.
fn icon_button(ui: &mut egui::Ui, a: Action, size: f32, status: &dyn Status, t: &Theme) -> bool {
    icon_button_rect(ui, a, None, size, status, t).0
}

/// [`icon_button`], also returning the button's response (where it is). With `id`, the button
/// keeps that id wherever it is laid out, so a press or keyboard focus stays with it when it
/// moves.
fn icon_button_rect(
    ui: &mut egui::Ui,
    a: Action,
    id: Option<egui::Id>,
    size: f32,
    status: &dyn Status,
    t: &Theme,
) -> (bool, egui::Response) {
    let info = a.info();
    let enabled = status.enabled(a);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = match id {
        Some(id) => {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            (rect, ui.interact(rect, id, sense))
        }
        None => ui.allocate_exact_size(Vec2::splat(size), sense),
    };
    let p = ui.painter();
    let radius = CornerRadius::same(6);
    let active = enabled && status.active(a);
    if active {
        p.rect_filled(rect, radius, t.accent_soft);
        p.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, t.accent.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
    } else if resp.is_pointer_button_down_on() && enabled {
        p.rect_filled(rect, radius, t.accent_soft);
    } else if resp.hovered() && enabled {
        p.rect_filled(rect, radius, t.hover);
    }
    let (c, accent) = if !enabled {
        (t.icon.gamma_multiply(0.3), t.icon.gamma_multiply(0.3))
    } else if active {
        (t.accent, t.accent)
    } else {
        (t.icon, t.accent)
    };
    icons::paint(p, rect.shrink(size * 0.2), info.icon, c, accent);
    let tip = if info.shortcut.is_empty() {
        format!("{}\n{}", info.label, tip_hint(ui.ctx().os(), info.tip))
    } else {
        let keys = shortcut_hint(ui.ctx().os(), info.shortcut);
        format!("{} ({keys})\n{}", info.label, tip_hint(ui.ctx().os(), info.tip))
    };
    // A pointer release counts only over the button where it is now: egui hit-tests against the
    // last frame, where a button with an id (a ribbon button) that has moved since still looks to
    // be under the pointer. A button without one is laid out in the same place every frame, and
    // keeps egui's own rule. Where the release that made the click happened counts (the frame's
    // first: egui clicks on it), not where the pointer went after it in the same frame. Enter or
    // Space on the focused button is no pointer click, and counts wherever the pointer is.
    let released_off = ui.input(|i| {
        let release = i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        });
        id.is_some() && release.is_some_and(|p| !rect.contains(p))
    });
    // A key counts only when it activated this button (egui's own keyboard click, which it
    // gives the button focused as the keys are handed out): focus that a Tab in the same frame
    // took elsewhere does not make a pointer release off the button count.
    let keyed = resp.clicked() && !resp.clicked_by(egui::PointerButton::Primary);
    let resp = resp.on_hover_text(tip);
    (resp.clicked() && (keyed || !released_off), resp)
}

fn divider(ui: &mut egui::Ui, t: &Theme, height: f32) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    ui.painter()
        .line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0_f32, t.border));
    ui.add_space(4.0);
}

pub fn classic_toolbar(ui: &mut egui::Ui, status: &dyn Status, out: &mut Vec<Action>) {
    classic_toolbar_rects(ui, status, out);
}

/// Lay out the classic toolbar; returns the rectangles of its button groups and switches.
fn classic_toolbar_rects(ui: &mut egui::Ui, status: &dyn Status, out: &mut Vec<Action>) -> Vec<Rect> {
    const BUTTON: f32 = 30.0;
    const GAP: f32 = 2.0;
    let t = Theme::of(ui.ctx());
    let mut rects = Vec::new();
    // The switches sit on the right; the toolbar groups fill the rest and wrap onto a second
    // row when the window is too narrow for them, so no button is cut off.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            for a in [Action::ToggleChrome, Action::ToggleTheme] {
                if icon_button(ui, a, BUTTON, status, &t) {
                    out.push(a);
                }
            }
            // The switches, first.
            rects.push(ui.min_rect());
            ui.with_layout(
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    for (i, group) in TOOLBAR.iter().enumerate() {
                        if i > 0 {
                            divider(ui, &t, 20.0);
                        }
                        // A group stays together on one row: it asks for its whole width, so it
                        // goes to the next row when the rest of this one is too short.
                        let n = group.len() as f32;
                        let size = Vec2::new(n * BUTTON + (n - 1.0) * GAP, BUTTON);
                        let r =
                            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = GAP;
                                for a in *group {
                                    if icon_button(ui, *a, BUTTON, status, &t) {
                                        out.push(*a);
                                    }
                                }
                            });
                        rects.push(r.response.rect);
                    }
                },
            );
        });
    });
    rects
}

pub fn ribbon(ui: &mut egui::Ui, state: &mut ChromeState, status: &dyn Status, out: &mut Vec<Action>) {
    ribbon_rects(ui, state, status, out);
}

/// Lay out the ribbon: its tabs and the open tab's groups; returns the rectangles of the open
/// tab's button icons.
fn ribbon_rects(ui: &mut egui::Ui, state: &mut ChromeState, status: &dyn Status, out: &mut Vec<Action>) -> Vec<Rect> {
    let t = Theme::of(ui.ctx());
    // Tabs: plain words with an accent underline under the open one.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        ui.add_space(4.0);
        for (i, (name, _)) in RIBBON.iter().enumerate() {
            let on = state.ribbon_tab == i;
            let text = egui::RichText::new(*name).color(if on { t.text } else { t.muted });
            let text = if on {
                text.font(crate::theme::strong(13.0))
            } else {
                text
            };
            // Not selectable: a tab is a button, so no text cursor on hover and a drag over
            // it does not select its word.
            let r = ui.add(egui::Label::new(text).selectable(false).sense(Sense::click()));
            if on {
                ui.painter().line_segment(
                    [
                        r.rect.left_bottom() + Vec2::new(0.0, 3.0),
                        r.rect.right_bottom() + Vec2::new(0.0, 3.0),
                    ],
                    Stroke::new(2.0_f32, t.accent),
                );
            } else if r.hovered() {
                ui.painter().line_segment(
                    [
                        r.rect.left_bottom() + Vec2::new(0.0, 3.0),
                        r.rect.right_bottom() + Vec2::new(0.0, 3.0),
                    ],
                    Stroke::new(2.0_f32, t.border),
                );
            }
            if r.clicked() {
                state.ribbon_tab = i;
            }
        }
    });
    ui.add_space(6.0);
    let Some((_, groups)) = RIBBON.get(state.ribbon_tab) else {
        return Vec::new();
    };
    ribbon_groups(
        ui,
        groups,
        status,
        out,
        &mut state.open_recent,
        &mut state.forget_recent,
    )
}

/// The interaction id of the ribbon button for `action` in group `group`: the same on every
/// row the group may wrap to.
fn ribbon_id(group: &str, action: Action) -> egui::Id {
    egui::Id::new(("ribbon", group, action))
}

/// A ribbon button's width, its icon and label.
const RIBBON_BUTTON: f32 = 66.0;
/// The room a divider takes between two ribbon groups.
const RIBBON_DIVIDER: f32 = 9.0;

/// The most lines a ribbon button's label wraps to.
const RIBBON_LABEL_ROWS: usize = 3;

/// A ribbon button's label, centred under its icon and wrapped onto up to
/// [`RIBBON_LABEL_ROWS`] lines rather than cut to one: cut to the button's width, labels that
/// start alike ("Move page up" and "Move page down", the three "Parts from ..." imports) all
/// read the same.
fn ribbon_label(text: &str, color: Color32) -> egui::text::LayoutJob {
    let mut job =
        egui::text::LayoutJob::simple(text.to_owned(), egui::FontId::proportional(11.0), color, RIBBON_BUTTON);
    job.wrap.max_rows = RIBBON_LABEL_ROWS;
    job.halign = egui::Align::Center;
    job
}

/// Lay out one ribbon tab's groups; returns the rectangles of its buttons. Groups go side by
/// side and start a new row when the next one would not fit, so every button stays on screen in
/// a narrow window; a group wider than the window wraps its own buttons. Each button's id comes
/// from its group and command, not its place, so a press stays with its button when the window
/// is resized and the groups move between rows.
fn ribbon_groups(
    ui: &mut egui::Ui,
    groups: &[crate::actions::RibbonGroup],
    status: &dyn Status,
    out: &mut Vec<Action>,
    open_recent: &mut Option<PathBuf>,
    forget_recent: &mut Option<PathBuf>,
) -> Vec<Rect> {
    let t = Theme::of(ui.ctx());
    let avail = ui.available_width().max(RIBBON_BUTTON);
    let per_row = ((avail / RIBBON_BUTTON).floor() as usize).max(1);
    let width_of = |n: usize| n.min(per_row) as f32 * RIBBON_BUTTON;
    // Which groups share a row.
    let mut rows: Vec<Vec<&crate::actions::RibbonGroup>> = Vec::new();
    let mut x = 0.0;
    for group in groups {
        let w = width_of(group.1.len());
        match rows.last_mut() {
            Some(row) if x + RIBBON_DIVIDER + w <= avail => {
                row.push(group);
                x += RIBBON_DIVIDER + w;
            }
            _ => {
                rows.push(vec![group]);
                x = w;
            }
        }
    }
    let mut rects = Vec::new();
    for row in rows {
        // Top-aligned, so the icons line up when one label wraps to more lines than the rest.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (k, &(gname, actions)) in row.into_iter().enumerate() {
                if k > 0 {
                    divider(ui, &t, 62.0);
                }
                let width = width_of(actions.len());
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 70.0),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for line in actions.chunks(per_row) {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for a in line {
                                    let r = ui.push_id((gname, *a), |ui| {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(RIBBON_BUTTON, 52.0),
                                            egui::Layout::top_down(egui::Align::Center),
                                            |ui| {
                                                ui.set_width(RIBBON_BUTTON);
                                                ui.spacing_mut().item_spacing.y = 1.0;
                                                let (clicked, icon) = icon_button_rect(
                                                    ui,
                                                    *a,
                                                    Some(ribbon_id(gname, *a)),
                                                    34.0,
                                                    status,
                                                    &t,
                                                );
                                                if *a == Action::OpenRecent {
                                                    // A drop-down of the recent projects.
                                                    let popup = ribbon_id(gname, *a).with("list");
                                                    if clicked {
                                                        ui.memory_mut(|m| m.toggle_popup(popup));
                                                    }
                                                    let picked = egui::popup::popup_below_widget(
                                                        ui,
                                                        popup,
                                                        &icon,
                                                        egui::PopupCloseBehavior::CloseOnClickOutside,
                                                        |ui| {
                                                            ui.set_min_width(220.0);
                                                            recent_list(ui, status.recent())
                                                        },
                                                    );
                                                    if let Some(Some(pick)) = picked {
                                                        // The list stays open after a ✕.
                                                        if matches!(pick, RecentPick::Open(_)) {
                                                            ui.memory_mut(|m| m.close_popup());
                                                        }
                                                        take_recent_pick(pick, open_recent, forget_recent);
                                                    }
                                                } else if clicked {
                                                    out.push(*a);
                                                }
                                                let c = if status.enabled(*a) {
                                                    t.text
                                                } else {
                                                    t.muted.gamma_multiply(0.6)
                                                };
                                                ui.add(egui::Label::new(ribbon_label(a.info().label, c)).wrap());
                                                icon.rect
                                            },
                                        )
                                        .inner
                                    });
                                    rects.push(r.inner);
                                }
                            });
                        }
                        ui.label(egui::RichText::new(gname.to_uppercase()).size(9.5).color(t.muted));
                    },
                );
            }
        });
    }
    rects
}

/// The whole command area under the window title, in the chosen layout.
pub fn show(ctx: &egui::Context, chrome: Chrome, state: &mut ChromeState, status: &dyn Status) -> Vec<Action> {
    let mut out = Vec::new();
    let t = Theme::of(ctx);
    egui::TopBottomPanel::top("menus")
        .frame(
            egui::Frame::new()
                .fill(t.panel)
                .inner_margin(egui::Margin::symmetric(8, 4)),
        )
        .show_separator_line(false)
        .show(ctx, |ui| menu_bar(ui, state, status, &mut out));
    egui::TopBottomPanel::top("commands")
        .frame(
            egui::Frame::new()
                .fill(t.toolbar_bg)
                .stroke(Stroke::new(1.0_f32, t.border))
                .inner_margin(egui::Margin::symmetric(8, 4)),
        )
        .show_separator_line(false)
        .show(ctx, |ui| match chrome {
            Chrome::Classic => classic_toolbar(ui, status, &mut out),
            Chrome::Ribbon => ribbon(ui, state, status, &mut out),
        });
    out
}

/// A small coloured dot (used for library states in panels).
pub fn dot(ui: &mut egui::Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter()
        .circle_filled(Rect::from_center_size(r.center(), Vec2::splat(8.0)).center(), 4.0, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AllOn;
    impl Status for AllOn {
        fn active(&self, _: Action) -> bool {
            false
        }
        fn enabled(&self, _: Action) -> bool {
            true
        }
    }

    /// A button's tooltip is its label, its shortcut and its tip: a tip that only says the label
    /// again tells nothing (Redo, Zoom in and Zoom out did).
    #[test]
    fn no_tooltip_repeats_the_label() {
        for a in Action::ALL {
            let info = a.info();
            assert!(
                !info.tip.trim().eq_ignore_ascii_case(info.label.trim()),
                "{a:?}: the tip only repeats the label"
            );
        }
    }

    /// The rectangles of the classic toolbar's switches and button groups in a window `width`
    /// points wide.
    fn toolbar_rects(width: f32) -> Vec<Rect> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 600.0))),
            ..Default::default()
        };
        let mut rects = Vec::new();
        // The first frame loads the fonts; measure on the second.
        let _ = ctx.run(input.clone(), |_| {});
        let _ = ctx.run(input, |ctx| {
            egui::TopBottomPanel::top("tb").show(ctx, |ui| {
                rects = classic_toolbar_rects(ui, &AllOn, &mut Vec::new());
            });
        });
        rects
    }

    /// Run the ribbon with tab `tab` open for one frame per `(width, events)`, in a window
    /// `width` points wide; returns the icon rectangles of the last frame and every command
    /// clicked.
    fn ribbon_frames(tab: usize, frames: &[(f32, Vec<egui::Event>)]) -> (Vec<Rect>, Vec<Action>) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut state = ChromeState::with_ribbon_tab(tab);
        let (mut rects, mut out) = (Vec::new(), Vec::new());
        // The first frame loads the fonts.
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        for (width, events) in frames {
            rects = ribbon_frame(&ctx, &mut state, *width, events.clone(), &mut out);
        }
        (rects, out)
    }

    /// The Home tab's buttons, in the order the ribbon lays them out.
    fn start_order() -> Vec<Action> {
        RIBBON[HOME_TAB].1.iter().flat_map(|(_, a)| a.iter().copied()).collect()
    }

    /// Where Undo is among the Home tab's buttons.
    fn undo_index() -> usize {
        let at = start_order().iter().position(|a| *a == Action::Undo);
        assert!(at.is_some(), "the Home tab has no Undo");
        at.unwrap_or_default()
    }

    /// One frame of the ribbon in a window `width` points wide, as the app lays it out; returns
    /// the icon rectangles and adds the commands clicked to `out`.
    fn ribbon_frame(
        ctx: &egui::Context,
        state: &mut ChromeState,
        width: f32,
        events: Vec<egui::Event>,
        out: &mut Vec<Action>,
    ) -> Vec<Rect> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 600.0))),
            events,
            ..Default::default()
        };
        let mut rects = Vec::new();
        let _ = ctx.run(input, |ctx| {
            egui::TopBottomPanel::top("menus")
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)))
                .show(ctx, |ui| {
                    rects = ribbon_rects(ui, state, &AllOn, out);
                });
        });
        rects
    }

    /// The icon rectangles of ribbon tab `tab` in a window `width` points wide.
    fn ribbon_icons(tab: usize, width: f32) -> Vec<Rect> {
        ribbon_frames(tab, &[(width, Vec::new())]).0
    }

    /// The button at the other width where Undo is at `from`, if another one is there.
    fn other_where_undo_was(from: f32, to: f32) -> Option<Action> {
        let at = ribbon_icons(HOME_TAB, from).get(undo_index())?.center();
        let there = ribbon_icons(HOME_TAB, to).iter().position(|r| r.contains(at))?;
        start_order().get(there).copied().filter(|a| *a != Action::Undo)
    }

    /// The first window width in `widths` (stepped by 10 points) where widening by 10 points
    /// puts another button where Undo was. Found rather than fixed, so a new button on the
    /// Home tab does not break the tests that need such a pair.
    fn undo_moving_width(widths: std::ops::Range<u32>) -> Option<f32> {
        widths
            .step_by(10)
            .map(|w| w as f32)
            .find(|w| other_where_undo_was(*w, w + 10.0).is_some())
    }

    /// Two window widths 10 points apart, the window's usual size or wider, where Undo sits
    /// elsewhere in the wider one.
    fn undo_moving_widths() -> (f32, f32) {
        let w = undo_moving_width(1000..3200);
        assert!(w.is_some(), "no window width moves the Undo button");
        let w = w.unwrap_or(1210.0);
        (w, w + 10.0)
    }

    /// Every command enabled, with recent projects to list.
    struct WithRecent(Vec<PathBuf>);
    impl Status for WithRecent {
        fn active(&self, _: Action) -> bool {
            false
        }
        fn enabled(&self, _: Action) -> bool {
            true
        }
        fn recent(&self) -> &[PathBuf] {
            &self.0
        }
    }

    /// The ribbon's Recent projects button opens a list of the recent projects, and the one
    /// picked there is handed to the app to open (#2029). An entry's ✕ hands it to the app to
    /// take off the list, and the list stays open (#2050).
    #[test]
    fn the_ribbon_lists_the_recent_projects_to_open() {
        let tmp = std::env::temp_dir();
        let dir = tmp.join("wc-recent-ribbon-test-project");
        let status = WithRecent(vec![dir.clone()]);
        let (name, _, _) = recent_entry(&dir);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut state = ChromeState::with_ribbon_tab(0);
        let frame = |state: &mut ChromeState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1600.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut rects = Vec::new();
            let out = ctx.run(input, |ctx| {
                egui::TopBottomPanel::top("menus").show(ctx, |ui| {
                    rects = ribbon_rects(ui, state, &status, &mut Vec::new());
                });
            });
            (rects, out)
        };
        let click = |at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            [
                vec![egui::Event::PointerMoved(at)],
                vec![button(true)],
                vec![button(false)],
                Vec::new(),
            ]
        };
        let _ = frame(&mut state, Vec::new());
        let (rects, out) = frame(&mut state, Vec::new());
        let painted_name = |out: &egui::FullOutput| {
            out.shapes.iter().rev().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == name => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
        };
        assert!(painted_name(&out).is_none(), "the list is closed at first");
        let file: Vec<Action> = RIBBON[0].1.iter().flat_map(|(_, a)| a.iter().copied()).collect();
        let at = file.iter().position(|a| *a == Action::OpenRecent);
        let Some(button) = at.and_then(|i| rects.get(i)) else {
            unreachable!("the File tab has no Recent projects button")
        };
        // The ✕ painted on the entry's row, left of its name.
        let painted_cross = |out: &egui::FullOutput, row: egui::Pos2| {
            out.shapes.iter().rev().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "✕" => {
                    let at = t.visual_bounding_rect().center();
                    ((at.y - row.y).abs() < 6.0 && at.x < row.x).then_some(at)
                }
                _ => None,
            })
        };
        let mut shown = None;
        for events in click(button.center()) {
            let (_, out) = frame(&mut state, events);
            shown = painted_name(&out).map(|entry| (entry, painted_cross(&out, entry)));
        }
        let Some((entry, Some(cross))) = shown else {
            unreachable!("the list shows the recent project with a ✕")
        };
        assert_eq!(state.open_recent, None, "nothing picked yet");
        let mut still_shown = None;
        for events in click(cross) {
            let (_, out) = frame(&mut state, events);
            still_shown = painted_name(&out);
        }
        assert_eq!(
            state.forget_recent,
            Some(dir.clone()),
            "the ✕ hands the project to the app to forget"
        );
        assert_eq!(state.open_recent, None, "the ✕ does not open the project");
        assert!(still_shown.is_some(), "the list stays open after a ✕");
        state.forget_recent = None;
        for events in click(entry) {
            let _ = frame(&mut state, events);
        }
        assert_eq!(state.open_recent, Some(dir), "the project picked is handed to the app");
        assert_eq!(state.forget_recent, None, "opening does not forget it");
    }

    #[test]
    fn shortcut_hints_name_cmd_on_a_mac() {
        use egui::os::OperatingSystem::{Mac, Windows};
        assert_eq!(shortcut_hint(Mac, "Ctrl+S"), "Cmd+S");
        assert_eq!(shortcut_hint(Mac, "Ctrl+Shift+N"), "Cmd+Shift+N");
        assert_eq!(shortcut_hint(Mac, "Del"), "Del");
        assert_eq!(shortcut_hint(Mac, ""), "");
        assert_eq!(shortcut_hint(Windows, "Ctrl+S"), "Ctrl+S");
    }

    #[test]
    fn the_redo_tip_names_cmd_shift_z_on_a_mac() {
        use egui::os::OperatingSystem::{Mac, Nix, Windows};
        let tip = Action::Redo.info().tip;
        assert_eq!(
            tip_hint(Mac, tip),
            "Redo the last change you undid (Cmd+Shift+Z works too)"
        );
        assert_eq!(tip_hint(Windows, tip), tip);
        assert_eq!(tip_hint(Nix, tip), tip);
    }

    #[test]
    fn a_ribbon_press_stays_with_its_button_when_the_groups_move() {
        let undo = undo_index();
        let (narrow, wide) = undo_moving_widths();
        // Below the window's minimum of 900 points the groups wrap onto more rows (#351).
        let small = (400..890)
            .step_by(10)
            .map(|w| w as f32)
            .find(|w| other_where_undo_was(*w, w + 10.0).is_some() && other_where_undo_was(w + 10.0, *w).is_some());
        assert!(
            small.is_some(),
            "no width below the minimum moves the Undo button both ways"
        );
        let small = small.unwrap_or(740.0);
        // Widened and narrowed.
        for (from, to) in [(narrow, wide), (small, small + 10.0), (small + 10.0, small)] {
            let at = ribbon_icons(HOME_TAB, from)[undo].center();
            // At the other width another button sits where Undo was.
            let there = other_where_undo_was(from, to);
            assert!(
                there.is_some_and(|a| a != Action::Undo),
                "{from} to {to}: {there:?} at {at:?}"
            );
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let press_then_release_at = |width| {
                ribbon_frames(
                    HOME_TAB,
                    &[
                        (from, Vec::new()),
                        (from, vec![egui::Event::PointerMoved(at)]),
                        (from, vec![button(true)]),
                        (width, vec![button(false)]),
                    ],
                )
                .1
            };
            // Released over the button that took its place: a click on neither.
            let out = press_then_release_at(to);
            assert!(out.is_empty(), "{from} to {to}: {out:?}");
            // Released where it was pressed, the press is a click on Undo.
            assert_eq!(press_then_release_at(from), [Action::Undo], "{from}");
        }
    }

    #[test]
    fn a_ribbon_release_counts_where_it_happened_not_where_the_pointer_went_after() {
        let undo = undo_index();
        let (narrow, wide) = undo_moving_widths();
        let at = ribbon_icons(HOME_TAB, narrow)[undo].center();
        let now = ribbon_icons(HOME_TAB, wide)[undo].center();
        assert!(!ribbon_icons(HOME_TAB, wide)[undo].contains(at), "Undo moved");
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Released where Undo was, then moved over where it is now, in the same frame.
        let (_, out) = ribbon_frames(
            HOME_TAB,
            &[
                (narrow, Vec::new()),
                (narrow, vec![egui::Event::PointerMoved(at)]),
                (narrow, vec![button(at, true)]),
                (wide, vec![button(at, false), egui::Event::PointerMoved(now)]),
            ],
        );
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn enter_on_a_focused_ribbon_button_counts_beside_a_cancelled_press() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut state = ChromeState::with_ribbon_tab(HOME_TAB);
        let mut out = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let rects = ribbon_frame(&ctx, &mut state, 1210.0, Vec::new(), &mut out);
        let undo = undo_index();
        let at = rects[undo].center();
        let off = egui::pos2(at.x, 590.0);
        ctx.memory_mut(|m| m.request_focus(ribbon_id("Edit", Action::Undo)));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut frame = |events: Vec<egui::Event>, out: &mut Vec<Action>| {
            ribbon_frame(&ctx, &mut state, 1210.0, events, out);
        };
        frame(vec![egui::Event::PointerMoved(at)], &mut out);
        frame(vec![button(at, true)], &mut out);
        // Dragged off and let go (no click), and Enter, in one frame: one Undo.
        frame(
            vec![egui::Event::PointerMoved(off), button(off, false), key(true)],
            &mut out,
        );
        frame(vec![key(false)], &mut out);
        assert_eq!(out, [Action::Undo]);
        // The same, with a press on blank space after Enter in that frame, which takes the
        // focus away: Enter counted before it did.
        out.clear();
        ctx.memory_mut(|m| m.request_focus(ribbon_id("Edit", Action::Undo)));
        frame(Vec::new(), &mut out);
        frame(vec![egui::Event::PointerMoved(at)], &mut out);
        frame(vec![button(at, true)], &mut out);
        frame(
            vec![
                egui::Event::PointerMoved(off),
                button(off, false),
                key(true),
                button(off, true),
            ],
            &mut out,
        );
        frame(vec![key(false), button(off, false)], &mut out);
        assert_eq!(out, [Action::Undo]);
    }

    #[test]
    fn a_tab_and_enter_beside_a_release_off_the_button_do_not_count_as_its_click() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut state = ChromeState::with_ribbon_tab(HOME_TAB);
        let mut out = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let (narrow, wide) = undo_moving_widths();
        let rects = ribbon_frame(&ctx, &mut state, narrow, Vec::new(), &mut out);
        let at = rects[undo_index()].center();
        ctx.memory_mut(|m| m.request_focus(ribbon_id("Edit", Action::Undo)));
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        ribbon_frame(&ctx, &mut state, narrow, vec![egui::Event::PointerMoved(at)], &mut out);
        ribbon_frame(&ctx, &mut state, narrow, vec![button(at, true)], &mut out);
        // The ribbon widens (Undo moves), and in that frame Tab takes the focus on, Enter is
        // pressed, and the pointer is let go where Undo was: not Undo's click.
        ribbon_frame(
            &ctx,
            &mut state,
            wide,
            vec![
                key(egui::Key::Tab, true),
                key(egui::Key::Enter, true),
                button(at, false),
            ],
            &mut out,
        );
        ribbon_frame(&ctx, &mut state, wide, vec![key(egui::Key::Enter, false)], &mut out);
        assert!(!out.contains(&Action::Undo), "{out:?}");
    }

    #[test]
    fn a_ribbon_click_is_judged_by_the_release_that_made_it() {
        let undo = undo_index();
        let (narrow, wide) = undo_moving_widths();
        let at = ribbon_icons(HOME_TAB, narrow)[undo].center();
        let now = ribbon_icons(HOME_TAB, wide)[undo].center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Released where Undo was (the click), then pressed again and released over where it
        // is now, all in one frame: the first release is off Undo.
        let (_, out) = ribbon_frames(
            HOME_TAB,
            &[
                (narrow, Vec::new()),
                (narrow, vec![egui::Event::PointerMoved(at)]),
                (narrow, vec![button(at, true)]),
                (
                    wide,
                    vec![
                        button(at, false),
                        egui::Event::PointerMoved(now),
                        button(now, true),
                        button(now, false),
                    ],
                ),
            ],
        );
        assert!(!out.contains(&Action::Undo), "{out:?}");
    }

    #[test]
    fn a_focused_ribbon_button_keeps_its_focus_when_the_groups_move() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut state = ChromeState::with_ribbon_tab(HOME_TAB);
        let mut out = Vec::new();
        let mut frame = |width: f32, events: Vec<egui::Event>, out: &mut Vec<Action>| {
            ribbon_frame(&ctx, &mut state, width, events, out);
        };
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(1210.0, Vec::new(), &mut out);
        ctx.memory_mut(|m| m.request_focus(ribbon_id("Edit", Action::Undo)));
        frame(1210.0, Vec::new(), &mut out);
        // Wider, the Edit group moves up a row; Enter still undoes.
        frame(1220.0, Vec::new(), &mut out);
        frame(1220.0, vec![key(true)], &mut out);
        frame(1220.0, vec![key(false)], &mut out);
        assert_eq!(out, [Action::Undo]);
    }

    #[test]
    fn a_ribbon_tab_shows_no_text_cursor_and_opens_on_click() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let mut state = ChromeState::with_ribbon_tab(1);
        let mut out = Vec::new();
        // Just inside the first tab's word: 8 points of panel margin and 4 of space before it.
        let at = egui::pos2(16.0, 12.0);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |state: &mut ChromeState, out: &mut Vec<Action>, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1210.0, 600.0))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::TopBottomPanel::top("menus")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)))
                    .show(ctx, |ui| {
                        ribbon_rects(ui, state, &AllOn, out);
                    });
            })
            .platform_output
            .cursor_icon
        };
        frame(&mut state, &mut out, vec![egui::Event::PointerMoved(at)]);
        let cursor = frame(&mut state, &mut out, vec![egui::Event::PointerMoved(at)]);
        assert_ne!(cursor, egui::CursorIcon::Text, "a ribbon tab reads as text to select");
        frame(&mut state, &mut out, vec![press(true)]);
        frame(&mut state, &mut out, vec![press(false)]);
        assert_eq!(state.ribbon_tab, 0, "the point is not on the first tab");
    }

    #[test]
    fn every_ribbon_label_is_shown_whole() {
        // A label cut short can read the same as its neighbour's ("Move page..." for both Move
        // page up and Move page down), so each wraps under its button and shows every word.
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            for (tab, groups) in RIBBON {
                for a in groups.iter().flat_map(|(_, a)| a.iter()) {
                    let label = a.info().label;
                    let galley = ctx.fonts(|f| f.layout_job(ribbon_label(label, Color32::WHITE)));
                    let shown: String = galley
                        .rows
                        .iter()
                        .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    let whole: String = label.chars().filter(|c| !c.is_whitespace()).collect();
                    assert_eq!(shown, whole, "{tab}: {label:?} is cut short");
                    assert!(
                        galley.size().x <= RIBBON_BUTTON + 0.5,
                        "{tab}: {label:?} is wider than its button"
                    );
                }
            }
        });
    }

    #[test]
    fn a_remembered_ribbon_tab_opens_again_and_one_out_of_range_opens_the_first() {
        assert_eq!(ChromeState::with_ribbon_tab(1).ribbon_tab, 1);
        assert_eq!(
            ChromeState::with_ribbon_tab(RIBBON.len() - 1).ribbon_tab,
            RIBBON.len() - 1
        );
        assert_eq!(ChromeState::with_ribbon_tab(RIBBON.len()).ribbon_tab, HOME_TAB);
        assert_eq!(ChromeState::with_ribbon_tab(usize::MAX).ribbon_tab, HOME_TAB);
    }

    #[test]
    fn every_ribbon_button_fits_the_smallest_window() {
        // 900 points is the window's minimum width: every button of every tab stays on screen.
        for (tab, (name, groups)) in RIBBON.iter().enumerate() {
            let rects = ribbon_icons(tab, 900.0);
            let buttons: usize = groups.iter().map(|(_, a)| a.len()).sum();
            assert_eq!(rects.len(), buttons, "{name}");
            for (i, r) in rects.iter().enumerate() {
                assert!(r.left() >= 0.0 && r.right() <= 900.0, "{name}: button {i} at {r:?}");
                for (j, o) in rects.iter().enumerate().skip(i + 1) {
                    assert!(
                        !r.shrink(0.5).intersects(o.shrink(0.5)),
                        "{name}: buttons {i} and {j} overlap: {r:?} {o:?}"
                    );
                }
            }
        }
        // The Home tab takes more than one row at that width, and one row in a wide window.
        let start = ribbon_icons(HOME_TAB, 900.0);
        assert!(start.iter().any(|r| r.top() > start[0].bottom()), "wraps at 900");
        let wide = ribbon_icons(HOME_TAB, 3200.0);
        assert!(
            wide.iter().all(|r| (r.center().y - wide[0].center().y).abs() < 1.0),
            "one row"
        );
        // Even a window narrower than the widest group keeps that group's buttons on screen.
        let narrow = ribbon_icons(HOME_TAB, 400.0);
        assert_eq!(
            narrow.len(),
            RIBBON[HOME_TAB].1.iter().map(|(_, a)| a.len()).sum::<usize>()
        );
        for r in narrow {
            assert!(r.left() >= 0.0 && r.right() <= 400.0, "{r:?}");
        }
    }

    #[test]
    fn the_classic_toolbar_fits_the_smallest_window() {
        // 900 points is the window's minimum width: every button stays on screen.
        let rects = toolbar_rects(900.0);
        assert_eq!(rects.len(), TOOLBAR.len() + 1);
        for (i, r) in rects.iter().enumerate() {
            assert!(r.left() >= 0.0 && r.right() <= 900.0, "item {i} at {r:?}");
            for (j, o) in rects.iter().enumerate().skip(i + 1) {
                assert!(
                    !r.shrink(0.5).intersects(o.shrink(0.5)),
                    "items {i} and {j} overlap: {r:?} {o:?}"
                );
            }
        }
        // It takes more than one row at that width; a wide window shows one row.
        assert!(rects.iter().any(|r| r.top() > rects[1].bottom()), "wraps at 900");
        let wide = toolbar_rects(2400.0);
        assert!(
            wide.iter().all(|r| (r.center().y - wide[1].center().y).abs() < 1.0),
            "one row"
        );
    }

    /// The entries of classic menu `name`.
    fn menu(name: &str) -> &'static [Item] {
        let found = MENUS.iter().find(|(n, _)| *n == name);
        let Some((_, items)) = found else {
            unreachable!("no {name} menu")
        };
        items
    }

    /// The commands of submenu `name` in `items`.
    fn submenu(items: &[Item], name: &str) -> Vec<Action> {
        let found = items.iter().find_map(|i| match i {
            Sub(n, sub) if *n == name => Some(menu_actions(sub)),
            _ => None,
        });
        let Some(sub) = found else {
            unreachable!("no {name} submenu")
        };
        sub
    }

    /// File holds the project commands, Import and Export submenus and Exit; the imports and
    /// exports are no longer one long list in it (#2055).
    #[test]
    fn the_file_menu_groups_the_imports_and_exports_into_submenus() {
        use Action as A;
        let file = menu("File");
        let top: Vec<Action> = file
            .iter()
            .filter_map(|i| match i {
                Do(a) => Some(*a),
                _ => None,
            })
            .collect();
        assert_eq!(
            top,
            [
                A::NewProject,
                A::Open,
                A::OpenArchive,
                A::OpenRecent,
                A::ProjectManager,
                A::Save,
                A::SaveAs,
                A::SaveAsTemplate,
                A::CloseProject,
                A::ArchiveProject,
                A::Unarchive,
                A::UnarchiveOpen,
                A::Print,
                A::PageSetup,
                A::PrintSetup,
                A::ProjectProps,
                A::Translations,
                A::Exit
            ]
        );
        assert_eq!(
            submenu(file, "Import"),
            [
                A::ImportEplan,
                A::ImportSwe,
                A::ImportArchive,
                A::ImportPageDwg,
                A::ImportPageDxf,
                A::ImportPdf,
                A::ImportAml,
                A::ImportSweLibrary,
                A::ImportPartsEdz,
                A::ImportPartsBmecat,
                A::ImportPartsCsv,
                A::ImportPlcCsv,
                A::ImportWagoConfigurator
            ]
        );
        assert_eq!(
            submenu(file, "Export"),
            [
                A::ExportPdf,
                A::ExportDrawings,
                A::ExportAml,
                A::ExportCutList,
                A::ExportWagoMarking,
                A::ExportWagoConfigurator
            ]
        );
        // Tools sits between Library and Help, with the project-wide commands.
        let names: Vec<&str> = MENUS.iter().map(|(n, _)| *n).collect();
        let at = |n: &str| names.iter().position(|m| *m == n);
        assert!(at("Library") < at("Tools") && at("Tools") < at("Help"), "{names:?}");
        assert_eq!(
            menu_actions(menu("Tools")),
            [
                A::Check,
                A::LiveCheck,
                A::Reports,
                A::PlcRacks,
                A::NumberWires,
                A::TerminalStrips,
                A::PotentialSpecs,
                A::Find
            ]
        );
    }

    /// Each command has one place in the menus and one on the ribbon, and the ribbon's File and
    /// Tools tabs hold what the File menu (less the imports) and the Tools menu do (#2031).
    #[test]
    fn every_menu_command_has_one_place_in_each_layout() {
        let in_menus: Vec<Action> = MENUS.iter().flat_map(|(_, items)| menu_actions(items)).collect();
        let on_ribbon: Vec<Action> = RIBBON
            .iter()
            .flat_map(|(_, groups)| groups.iter().flat_map(|(_, a)| a.iter().copied()))
            .collect();
        for (list, what) in [(&in_menus, "the menus"), (&on_ribbon, "the ribbon")] {
            for (i, a) in list.iter().enumerate() {
                assert!(!list[i + 1..].contains(a), "{a:?} twice in {what}");
            }
        }
        for a in &in_menus {
            assert!(on_ribbon.contains(a), "{a:?} is in the menus but not on the ribbon");
        }
        let tab = |name: &str| -> Vec<Action> {
            let found = RIBBON.iter().find(|(n, _)| *n == name);
            let Some((_, groups)) = found else {
                unreachable!("no {name} tab")
            };
            groups.iter().flat_map(|(_, a)| a.iter().copied()).collect()
        };
        let names: Vec<&str> = RIBBON.iter().map(|(n, _)| *n).collect();
        assert_eq!(names[0], "File");
        assert_eq!(names[HOME_TAB], "Home");
        for t in ["View", "Library", "Tools", "Help"] {
            assert!(names.contains(&t), "no {t} tab: {names:?}");
        }
        let mut file_menu = menu_actions(menu("File"));
        file_menu.retain(|a| !submenu(menu("File"), "Import").contains(a));
        let mut file_tab = tab("File");
        file_menu.sort_by_key(|a| a.name());
        file_tab.sort_by_key(|a| a.name());
        assert_eq!(file_tab, file_menu);
        assert_eq!(tab("Tools"), menu_actions(menu("Tools")));
        assert_eq!(tab("Help"), menu_actions(menu("Help")));
        assert_eq!(tab("Import"), submenu(menu("File"), "Import"));
    }

    /// The View tab and the View menu carry the page navigation and the zoom commands, which
    /// are no longer under Pages (#2030).
    #[test]
    fn the_view_tab_and_menu_hold_navigation_and_zoom() {
        use Action as A;
        let group = |tab: &str, name: &str| -> Vec<Action> {
            RIBBON
                .iter()
                .filter(|(t, _)| *t == tab)
                .flat_map(|(_, g)| {
                    g.iter()
                        .filter(|(n, _)| *n == name)
                        .flat_map(|(_, a)| a.iter().copied())
                })
                .collect()
        };
        assert_eq!(group("View", "Navigation"), [A::PrevPage, A::NextPage, A::GoToPage]);
        let zoom = group("View", "Zoom");
        for a in [A::ZoomFit, A::ZoomIn, A::ZoomOut] {
            assert!(zoom.contains(&a), "{a:?} not in View/Zoom: {zoom:?}");
        }
        let view = menu_actions(menu("View"));
        for a in group("View", "Navigation").into_iter().chain(zoom) {
            assert!(view.contains(&a), "{a:?} not in the View menu");
        }
        let page = menu_actions(menu("Page"));
        assert!(!page.contains(&A::PrevPage) && !page.contains(&A::NextPage), "{page:?}");
    }

    /// The View tab's Dockable panels and Panel layout groups and View > Dockable panels hold
    /// the same commands: a toggle for each side panel, and Save, Restore and Reset (#2034).
    #[test]
    fn the_view_tab_and_menu_show_hide_and_lay_out_the_panels() {
        use Action as A;
        let group = |name: &str| -> Vec<Action> {
            RIBBON
                .iter()
                .filter(|(t, _)| *t == "View")
                .flat_map(|(_, g)| {
                    g.iter()
                        .filter(|(n, _)| *n == name)
                        .flat_map(|(_, a)| a.iter().copied())
                })
                .collect()
        };
        let toggles = [
            A::PanePages,
            A::PanePanels,
            A::PaneDevices,
            A::PaneSymbols,
            A::PaneProperties,
            A::PaneComments,
            A::Layers,
            A::Assistant,
        ];
        let layout = [A::SavePanelLayout, A::RestorePanelLayout, A::ResetPanelLayout];
        assert_eq!(group("Dockable panels"), toggles);
        assert_eq!(group("Panel layout"), layout);
        let sub = submenu(menu("View"), "Dockable panels");
        assert_eq!(sub, toggles.into_iter().chain(layout).collect::<Vec<_>>());
    }

    /// Click the menu entry labelled `label` where the frame painted it, then one more frame;
    /// returns the commands chosen.
    fn click_menu(ctx: &egui::Context, state: &mut ChromeState, label: &str) -> Vec<Action> {
        let frame = |state: &mut ChromeState, events: Vec<egui::Event>, out: &mut Vec<Action>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::TopBottomPanel::top("menus").show(ctx, |ui| menu_bar(ui, state, &AllOn, out));
            })
        };
        let mut out = Vec::new();
        let painted = frame(state, Vec::new(), &mut out);
        let at = painted.shapes.iter().rev().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        });
        let Some(at) = at else {
            unreachable!("no {label} painted")
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
            Vec::new(),
        ] {
            let _ = frame(state, events, &mut out);
        }
        out
    }

    /// The new menu paths work as a person clicks them: File > Import > EPLAN project,
    /// File > Export > PDF and Tools > Number wires.
    #[test]
    fn the_import_export_and_tools_entries_are_clicked_by_their_menu_path() {
        for (path, want) in [
            (&["File", "Import", "EPLAN project"][..], Action::ImportEplan),
            (&["File", "Export", "PDF"][..], Action::ExportPdf),
            (&["File", "Print"][..], Action::Print),
            (&["File", "Page setup"][..], Action::PageSetup),
            (&["Tools", "Number wires"][..], Action::NumberWires),
            (&["Library", "Library manager"][..], Action::LibraryManager),
        ] {
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            let _ = ctx.run(egui::RawInput::default(), |_| {});
            let mut state = ChromeState::default();
            let mut out = Vec::new();
            for label in path {
                out.extend(click_menu(&ctx, &mut state, label));
            }
            assert_eq!(out, [want], "{path:?}");
        }
    }

    /// The Library manager (#2035) is first in the Library menu and on the ribbon's Library tab.
    #[test]
    fn the_library_manager_is_in_the_library_menu_and_on_the_library_tab() {
        assert_eq!(menu_actions(menu("Library")).first(), Some(&Action::LibraryManager));
        let on_tab = RIBBON
            .iter()
            .filter(|(n, _)| *n == "Library")
            .flat_map(|(_, groups)| groups.iter().flat_map(|(_, a)| a.iter().copied()))
            .any(|a| a == Action::LibraryManager);
        assert!(on_tab);
    }

    #[test]
    fn no_two_classic_toolbar_buttons_share_an_icon() {
        // The classic toolbar shows icons without labels: each must say which command it is.
        let mut buttons: Vec<Action> = TOOLBAR.iter().flat_map(|g| g.iter().copied()).collect();
        buttons.extend([Action::ToggleChrome, Action::ToggleTheme]);
        for (i, a) in buttons.iter().enumerate() {
            for b in &buttons[i + 1..] {
                assert_ne!(a.info().icon, b.info().icon, "{a:?} and {b:?} look the same");
            }
        }
    }
}
