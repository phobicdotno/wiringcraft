//! Dockable panels (#2034): which side panels show, on which side of the window, and how wide.
//!
//! The panels that list the project (Pages, Panels, Devices, Symbols, Properties, Comments) stack
//! in one column on each side, in that order. The assistant is a column of its own and the
//! layer list a window of its own. The layout is kept in the preferences; a layout the user
//! saved can be brought back, and Reset goes back to the built-in one.
//!
//! A panel can also float in a native window of its own (#2135), for a second monitor; it keeps
//! its side, so docking it again puts it back where it was unless the user picks the other.

use serde::{Deserialize, Serialize};

/// One dockable panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pane {
    Pages,
    Panels,
    Devices,
    Symbols,
    Properties,
    Comments,
}

impl Pane {
    /// The panels in the order they stack in a column.
    pub const ALL: [Pane; 6] = [
        Pane::Pages,
        Pane::Panels,
        Pane::Devices,
        Pane::Symbols,
        Pane::Properties,
        Pane::Comments,
    ];

    /// The heading the panel shows.
    pub fn title(self) -> &'static str {
        match self {
            Pane::Pages => "Pages",
            Pane::Panels => "Panels",
            Pane::Devices => "Devices",
            Pane::Symbols => "Symbols",
            Pane::Properties => "Properties",
            Pane::Comments => "Comments",
        }
    }

    /// The panel's table under `[dock]` in the preferences.
    fn key(self) -> &'static str {
        match self {
            Pane::Pages => "pages",
            Pane::Panels => "panels",
            Pane::Devices => "devices",
            Pane::Symbols => "symbols",
            Pane::Properties => "properties",
            Pane::Comments => "comments",
        }
    }

    /// The panel whose heading is `title`, as [`crate::panels::section`] shows it.
    pub fn of_title(title: &str) -> Option<Pane> {
        Pane::ALL.into_iter().find(|p| p.title() == title)
    }
}

/// A side of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

/// One panel: shown or hidden, its side and its width in points, and whether it floats in a
/// window of its own, with that window's place and size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PaneState {
    pub shown: bool,
    pub side: Side,
    pub width: f32,
    /// Shown in a window of its own instead of its column (#2135).
    pub floating: bool,
    /// Where the floating window's top left corner was on the screen; `None` until the
    /// system tells (some never do), and the system places it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub float_at: Option<[f32; 2]>,
    /// The floating window's inner size in points.
    pub float_size: [f32; 2],
}

impl PaneState {
    const fn at(side: Side, width: f32) -> Self {
        Self {
            shown: true,
            side,
            width,
            floating: false,
            float_at: None,
            float_size: FLOAT_SIZE,
        }
    }

    /// Note the floating window as the system has it now: `at` its top left corner and `size`
    /// its inner size, either unknown. True when that changed what is kept.
    pub fn keep_float_window(&mut self, at: Option<[f32; 2]>, size: Option<[f32; 2]>) -> bool {
        let moved = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() > 0.5 || (a[1] - b[1]).abs() > 0.5;
        let mut changed = false;
        if let Some(at) = at.filter(|a| a.iter().all(|v| v.is_finite()))
            && self.float_at.is_none_or(|was| moved(was, at))
        {
            self.float_at = Some(at);
            changed = true;
        }
        if let Some(size) = size.and_then(float_size)
            && moved(self.float_size, size)
        {
            self.float_size = size;
            changed = true;
        }
        changed
    }
}

/// The size a floating panel's window opens at the first time, and the smallest and largest
/// kept.
pub const FLOAT_SIZE: [f32; 2] = [320.0, 520.0];
pub const FLOAT_MIN: [f32; 2] = [MIN_WIDTH, 120.0];
const FLOAT_MAX: f32 = 8000.0;

/// A floating window's size as it may be kept: `None` when it is not a size at all.
fn float_size(s: [f32; 2]) -> Option<[f32; 2]> {
    s.iter()
        .all(|v| v.is_finite())
        .then(|| [s[0].clamp(FLOAT_MIN[0], FLOAT_MAX), s[1].clamp(FLOAT_MIN[1], FLOAT_MAX)])
}

/// A pair of numbers as kept in the preferences (whole or decimal), `None` for anything else.
fn pair_value(v: &toml::Value) -> Option<[f32; 2]> {
    let a = v.as_array()?;
    let num = |v: &toml::Value| match v {
        toml::Value::Float(f) => Some(*f as f32),
        toml::Value::Integer(i) => Some(*i as f32),
        _ => None,
    };
    match a.as_slice() {
        [x, y] => {
            let p = [num(x)?, num(y)?];
            p.iter().all(|v| v.is_finite()).then_some(p)
        }
        _ => None,
    }
}

/// The widths the columns open at by default, and the narrowest and widest a column may be.
pub const LEFT_WIDTH: f32 = 230.0;
pub const RIGHT_WIDTH: f32 = 280.0;
pub const ASSISTANT_WIDTH: f32 = 340.0;
pub const MIN_WIDTH: f32 = 160.0;
/// The narrowest the assistant may be: its header's buttons need it.
pub const ASSISTANT_MIN_WIDTH: f32 = 260.0;
pub const MAX_WIDTH: f32 = 620.0;

/// The side panels' places. The default is the layout the app always had: Pages, Panels and
/// Devices on the left, Symbols, Properties and Comments on the right, the assistant on the
/// right edge.
///
/// Read leniently (see [`Dock::from_value`]): a value the app cannot use, in a file edited by
/// hand, falls back to the built-in one, and never costs the other preferences.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Dock {
    pub pages: PaneState,
    pub panels: PaneState,
    pub devices: PaneState,
    pub symbols: PaneState,
    pub properties: PaneState,
    pub comments: PaneState,
    pub assistant_side: Side,
    pub assistant_width: f32,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            pages: PaneState::at(Side::Left, LEFT_WIDTH),
            panels: PaneState::at(Side::Left, LEFT_WIDTH),
            devices: PaneState::at(Side::Left, LEFT_WIDTH),
            symbols: PaneState::at(Side::Right, RIGHT_WIDTH),
            properties: PaneState::at(Side::Right, RIGHT_WIDTH),
            comments: PaneState::at(Side::Right, RIGHT_WIDTH),
            assistant_side: Side::Right,
            assistant_width: ASSISTANT_WIDTH,
        }
    }
}

impl Dock {
    pub fn pane(&self, p: Pane) -> &PaneState {
        match p {
            Pane::Pages => &self.pages,
            Pane::Panels => &self.panels,
            Pane::Devices => &self.devices,
            Pane::Symbols => &self.symbols,
            Pane::Properties => &self.properties,
            Pane::Comments => &self.comments,
        }
    }

    pub fn pane_mut(&mut self, p: Pane) -> &mut PaneState {
        match p {
            Pane::Pages => &mut self.pages,
            Pane::Panels => &mut self.panels,
            Pane::Devices => &mut self.devices,
            Pane::Symbols => &mut self.symbols,
            Pane::Properties => &mut self.properties,
            Pane::Comments => &mut self.comments,
        }
    }

    /// The panels shown on `side`, top to bottom; a floating one is not in its column.
    pub fn column(&self, side: Side) -> Vec<Pane> {
        Pane::ALL
            .into_iter()
            .filter(|p| {
                let s = self.pane(*p);
                s.shown && !s.floating && s.side == side
            })
            .collect()
    }

    /// The panels shown in windows of their own (#2135).
    pub fn floating(&self) -> Vec<Pane> {
        Pane::ALL
            .into_iter()
            .filter(|p| {
                let s = self.pane(*p);
                s.shown && s.floating
            })
            .collect()
    }

    /// Show panel `p` in a window of its own, at the place and size it had there last.
    pub fn float(&mut self, p: Pane) {
        let s = self.pane_mut(p);
        s.shown = true;
        s.floating = true;
    }

    /// The width the column on `side` opens at: its top panel's, kept in range.
    pub fn column_width(&self, side: Side) -> Option<f32> {
        let first = *self.column(side).first()?;
        Some(clamp_width(self.pane(first).width))
    }

    /// The column on `side` was made `width` wide: every panel in it keeps that width. True
    /// when that changed a kept width.
    pub fn set_column_width(&mut self, side: Side, width: f32) -> bool {
        if !width.is_finite() {
            return false;
        }
        let width = clamp_width(width);
        let mut changed = false;
        for p in self.column(side) {
            let s = self.pane_mut(p);
            if (s.width - width).abs() > 0.5 {
                s.width = width;
                changed = true;
            }
        }
        changed
    }

    /// The assistant was made `width` wide. True when that changed the kept width.
    pub fn set_assistant_width(&mut self, width: f32) -> bool {
        if !width.is_finite() || (self.assistant_width - width).abs() <= 0.5 {
            return false;
        }
        self.assistant_width = clamp_width(width);
        true
    }

    /// Show panel `p` on `side`, docked there if it floated. It takes the width of the column
    /// it joins, so the column does not jump to another width.
    pub fn move_to(&mut self, p: Pane, side: Side) {
        let width = self.column_width(side);
        let s = self.pane_mut(p);
        s.side = side;
        s.shown = true;
        s.floating = false;
        if let Some(w) = width {
            s.width = w;
        }
    }

    /// The layout kept as `v` under `[dock]`: each value that is there and usable, the built-in
    /// layout's for the rest (a panel written without its side keeps its own default side).
    pub fn from_value(v: &toml::Value) -> Dock {
        let mut d = Dock::default();
        let Some(t) = v.as_table() else {
            return d;
        };
        for p in Pane::ALL {
            let Some(pt) = t.get(p.key()).and_then(toml::Value::as_table) else {
                continue;
            };
            let s = d.pane_mut(p);
            if let Some(shown) = pt.get("shown").and_then(toml::Value::as_bool) {
                s.shown = shown;
            }
            if let Some(side) = pt.get("side").and_then(side_value) {
                s.side = side;
            }
            if let Some(w) = pt.get("width").and_then(width_value) {
                s.width = w;
            }
            if let Some(f) = pt.get("floating").and_then(toml::Value::as_bool) {
                s.floating = f;
            }
            if let Some(at) = pt.get("float_at").and_then(pair_value) {
                s.float_at = Some(at);
            }
            if let Some(size) = pt.get("float_size").and_then(pair_value).and_then(float_size) {
                s.float_size = size;
            }
        }
        if let Some(side) = t.get("assistant_side").and_then(side_value) {
            d.assistant_side = side;
        }
        if let Some(w) = t.get("assistant_width").and_then(width_value) {
            d.assistant_width = w;
        }
        d
    }

    /// The width kept for a column (`None`: the assistant) after it was drawn `drawn` wide.
    /// Only a width the user dragged to counts, once the drag is over: not one the window
    /// squeezed it to this frame, and not every frame of a drag. True when that changed a
    /// kept width, so the preferences are saved.
    pub fn keep_drawn(&mut self, column: Option<Side>, drawn: f32, squeezed: bool, dragging: bool) -> bool {
        if squeezed || dragging {
            return false;
        }
        match column {
            Some(side) => self.set_column_width(side, drawn),
            None => self.set_assistant_width(drawn),
        }
    }
}

/// A side as kept in the preferences, `None` for anything else.
fn side_value(v: &toml::Value) -> Option<Side> {
    match v.as_str()? {
        "left" => Some(Side::Left),
        "right" => Some(Side::Right),
        _ => None,
    }
}

/// A width as kept in the preferences (a whole or a decimal number), kept in range.
fn width_value(v: &toml::Value) -> Option<f32> {
    let w = match v {
        toml::Value::Float(f) => *f as f32,
        toml::Value::Integer(i) => *i as f32,
        _ => return None,
    };
    w.is_finite().then(|| clamp_width(w))
}

impl<'de> Deserialize<'de> for Dock {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Dock::from_value(&toml::Value::deserialize(d)?))
    }
}

/// The narrowest the canvas is squeezed to by the docked columns and the assistant.
pub const MIN_CANVAS: f32 = 300.0;

/// The widths to draw the columns at this frame, in a window that has `avail` points across
/// for them and the canvas: `wants` are their widths (`None`: not shown) and the narrowest
/// each may be drawn, the first kept longest. When they leave the canvas less than
/// [`MIN_CANVAS`], every column is narrowed alike (none below its narrowest); when that is not
/// enough, the last ones are left out. Only this frame: the kept widths do not change.
pub fn fit(avail: f32, wants: &[(Option<f32>, f32)]) -> Vec<Option<f32>> {
    let mut out: Vec<Option<f32>> = wants.iter().map(|(w, _)| *w).collect();
    let min = |i: usize| wants.get(i).map_or(MIN_WIDTH, |(_, m)| *m);
    let room = (avail - MIN_CANVAS).max(0.0);
    loop {
        let shown: Vec<usize> = (0..out.len()).filter(|i| out[*i].is_some()).collect();
        let total: f32 = out.iter().flatten().sum();
        if total <= room {
            return out;
        }
        if shown.iter().map(|i| min(*i)).sum::<f32>() <= room {
            let slack: f32 = shown
                .iter()
                .filter_map(|i| out[*i].map(|w| (w - min(*i)).max(0.0)))
                .sum();
            let cut = ((total - room) / slack.max(f32::EPSILON)).min(1.0);
            for i in &shown {
                if let Some(w) = out[*i].as_mut() {
                    *w -= (*w - min(*i)).max(0.0) * cut;
                }
            }
            return out;
        }
        let Some(&last) = shown.last() else {
            return out;
        };
        out[last] = None;
    }
}

/// A width from the preferences (perhaps edited by hand) as a column may be.
pub fn clamp_width(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(MIN_WIDTH, MAX_WIDTH)
    } else {
        LEFT_WIDTH
    }
}

/// The whole panel layout, as Save panel layout keeps it: the docked panels, the layer list
/// and the assistant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PanelLayout {
    pub dock: Dock,
    pub layers: bool,
    pub assistant: bool,
}

impl PanelLayout {
    /// The layout kept as `v` under `[saved_layout]`, as leniently as [`Dock::from_value`].
    pub fn from_value(v: &toml::Value) -> PanelLayout {
        let mut l = PanelLayout::default();
        let Some(t) = v.as_table() else {
            return l;
        };
        if let Some(d) = t.get("dock") {
            l.dock = Dock::from_value(d);
        }
        if let Some(b) = t.get("layers").and_then(toml::Value::as_bool) {
            l.layers = b;
        }
        if let Some(b) = t.get("assistant").and_then(toml::Value::as_bool) {
            l.assistant = b;
        }
        l
    }
}

impl<'de> Deserialize<'de> for PanelLayout {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(PanelLayout::from_value(&toml::Value::deserialize(d)?))
    }
}

/// `[saved_layout]` from the preferences: a damaged one is the built-in layout, and one that
/// is not a table at all counts as none saved.
pub fn saved_layout<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<PanelLayout>, D::Error> {
    let v = Option::<toml::Value>::deserialize(d)?;
    Ok(v.filter(toml::Value::is_table).map(|v| PanelLayout::from_value(&v)))
}

impl Default for PanelLayout {
    /// The built-in layout Reset panel layout goes back to.
    fn default() -> Self {
        Self {
            dock: Dock::default(),
            layers: false,
            assistant: false,
        }
    }
}

/// A change asked for from a panel's header menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DockCmd {
    /// Dock the panel on that side (from its column's or its floating window's menu).
    MoveTo(Pane, Side),
    /// Float the panel in a window of its own (#2135).
    Float(Pane),
    Hide(Pane),
    MoveAssistant(Side),
}

/// Leave `cmd` for the app to apply after the panels are drawn.
fn pick(ui: &mut eframe::egui::Ui, cmd: DockCmd) {
    ui.ctx().data_mut(|d| d.insert_temp(cmd_id(), cmd));
    ui.close_menu();
}

/// The assistant header's entry to move it to the other side, for its own menu.
pub fn assistant_move(ui: &mut eframe::egui::Ui, side: Side) {
    let other = side.other();
    if ui
        .button(format!("Move to the {} side", other.name()))
        .on_hover_text(format!("Dock the assistant on the {} of the window", other.name()))
        .clicked()
    {
        pick(ui, DockCmd::MoveAssistant(other));
    }
}

/// Where the header menus leave the change picked this frame, for the app to apply.
fn cmd_id() -> eframe::egui::Id {
    eframe::egui::Id::new("dock-cmd")
}

/// Where the app tells the headers which panels are docked, and on which side.
fn sides_id() -> eframe::egui::Id {
    eframe::egui::Id::new("dock-sides")
}

/// Tell the panel headers drawn this frame where each panel is docked, and which float.
pub fn publish(ctx: &eframe::egui::Context, dock: &Dock) {
    let sides: Vec<(Pane, Side, bool)> = Pane::ALL
        .into_iter()
        .map(|p| (p, dock.pane(p).side, dock.pane(p).floating))
        .collect();
    ctx.data_mut(|d| d.insert_temp(sides_id(), sides));
}

/// The side panel `p` is docked on and whether it floats, as published this frame; `None`
/// outside the app's panels.
fn side_of(ctx: &eframe::egui::Context, p: Pane) -> Option<(Side, bool)> {
    ctx.data(|d| d.get_temp::<Vec<(Pane, Side, bool)>>(sides_id()))
        .and_then(|v| v.into_iter().find(|(q, ..)| *q == p).map(|(_, s, f)| (s, f)))
}

/// The small menu on a panel's header: move it to the other side, float it in a window of its
/// own, or hide it. A floating panel's menu docks it on either side instead.
pub fn header_menu(ui: &mut eframe::egui::Ui, title: &str) {
    let Some(p) = Pane::of_title(title) else {
        return;
    };
    let Some((side, floating)) = side_of(ui.ctx(), p) else {
        return;
    };
    let other = side.other();
    ui.menu_button("⋯", |ui| {
        if floating {
            for side in [Side::Left, Side::Right] {
                if ui
                    .button(format!("Dock {}", side.name()))
                    .on_hover_text(format!(
                        "Put the {title} panel back in the main window, on the {}",
                        side.name()
                    ))
                    .clicked()
                {
                    pick(ui, DockCmd::MoveTo(p, side));
                }
            }
        } else {
            if ui
                .button(format!("Move to the {} side", other.name()))
                .on_hover_text(format!("Dock the {title} panel on the {} of the window", other.name()))
                .clicked()
            {
                pick(ui, DockCmd::MoveTo(p, other));
            }
            if ui
                .button("Float in own window")
                .on_hover_text(format!(
                    "Show the {title} panel in a window of its own, for example on a second monitor"
                ))
                .clicked()
            {
                pick(ui, DockCmd::Float(p));
            }
        }
        if ui
            .button("Hide")
            .on_hover_text(format!(
                "Hide the {title} panel (show it again from View > Dockable panels)"
            ))
            .clicked()
        {
            pick(ui, DockCmd::Hide(p));
        }
    });
}

/// The change picked in a header menu this frame, taken so it applies once.
pub fn take_cmd(ctx: &eframe::egui::Context) -> Option<DockCmd> {
    ctx.data_mut(|d| {
        let cmd = d.get_temp::<DockCmd>(cmd_id());
        d.remove::<DockCmd>(cmd_id());
        cmd
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_layout_the_app_always_had() {
        let d = Dock::default();
        assert_eq!(d.column(Side::Left), [Pane::Pages, Pane::Panels, Pane::Devices]);
        assert_eq!(d.column(Side::Right), [Pane::Symbols, Pane::Properties, Pane::Comments]);
        assert_eq!(d.column_width(Side::Left), Some(LEFT_WIDTH));
        assert_eq!(d.column_width(Side::Right), Some(RIGHT_WIDTH));
        assert_eq!(d.assistant_side, Side::Right);
    }

    #[test]
    fn a_hidden_panel_leaves_its_column_and_keeps_its_width() {
        let mut d = Dock::default();
        d.devices.shown = false;
        assert_eq!(d.column(Side::Left), [Pane::Pages, Pane::Panels]);
        assert!(d.set_column_width(Side::Left, 300.0));
        assert_eq!(d.pages.width, 300.0);
        // The hidden one keeps the width it had.
        assert_eq!(d.devices.width, LEFT_WIDTH);
        assert!(!d.set_column_width(Side::Left, 300.2), "no change under half a point");
        // A width out of range (a hand-edited file) is kept in range.
        d.pages.width = 5000.0;
        assert_eq!(d.column_width(Side::Left), Some(MAX_WIDTH));
    }

    #[test]
    fn a_moved_panel_joins_the_other_column_at_its_width() {
        let mut d = Dock::default();
        d.move_to(Pane::Symbols, Side::Left);
        assert_eq!(
            d.column(Side::Left),
            [Pane::Pages, Pane::Panels, Pane::Devices, Pane::Symbols]
        );
        assert_eq!(d.symbols.width, LEFT_WIDTH);
        assert_eq!(d.column(Side::Right), [Pane::Properties, Pane::Comments]);
        // Every panel on one side leaves an empty column there.
        for p in [Pane::Properties, Pane::Comments] {
            d.move_to(p, Side::Left);
        }
        assert_eq!(d.column(Side::Right), []);
        assert_eq!(d.column_width(Side::Right), None);
    }

    /// Click the text `label` where the last frame painted it, then one more frame.
    fn click(ctx: &eframe::egui::Context, label: &str, dock: &Dock) -> Result<(), String> {
        use eframe::egui;
        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                publish(ctx, dock);
                egui::SidePanel::right("column").show(ctx, |ui| {
                    crate::panels::section(ui, "Symbols", Some(3));
                });
            })
        };
        let painted = frame(Vec::new());
        let at = painted
            .shapes
            .iter()
            .rev()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
            .ok_or(format!("no {label} painted"))?;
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
        ] {
            let _ = frame(events);
        }
        Ok(())
    }

    /// The menu on a panel's heading moves the panel to the other side, or hides it (#2034).
    #[test]
    fn the_header_menu_moves_or_hides_its_panel() -> Result<(), String> {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let dock = Dock::default();
        click(&ctx, "⋯", &dock)?;
        assert_eq!(take_cmd(&ctx), None, "opening the menu picks nothing");
        click(&ctx, "Move to the left side", &dock)?;
        assert_eq!(take_cmd(&ctx), Some(DockCmd::MoveTo(Pane::Symbols, Side::Left)));
        assert_eq!(take_cmd(&ctx), None, "taken once");
        click(&ctx, "⋯", &dock)?;
        click(&ctx, "Hide", &dock)?;
        assert_eq!(take_cmd(&ctx), Some(DockCmd::Hide(Pane::Symbols)));
        Ok(())
    }

    /// A narrow window narrows the columns, then leaves the last ones out, so the canvas keeps
    /// at least [`MIN_CANVAS`]; a wide one draws them as kept (#2034).
    #[test]
    fn the_columns_leave_the_canvas_room() {
        let wants = [
            (Some(340.0), ASSISTANT_MIN_WIDTH),
            (Some(230.0), MIN_WIDTH),
            (Some(280.0), MIN_WIDTH),
        ];
        // Room for all: as kept.
        assert_eq!(fit(1400.0, &wants), [Some(340.0), Some(230.0), Some(280.0)]);
        // Squeezed: every column narrower, none below its narrowest, the canvas keeps its room.
        let got = fit(1100.0, &wants);
        let total: f32 = got.iter().flatten().sum();
        assert!(total <= 800.0 + 0.01, "{got:?}");
        assert!(
            got[0].is_some_and(|w| (ASSISTANT_MIN_WIDTH..340.0).contains(&w)),
            "{got:?}"
        );
        assert!(got[1..].iter().all(|w| w.is_some_and(|w| w >= MIN_WIDTH)), "{got:?}");
        // Too narrow for three: the last is left out this frame, then the next.
        assert_eq!(fit(800.0, &wants)[2], None);
        assert!(fit(800.0, &wants)[1].is_some());
        assert_eq!(fit(600.0, &wants), [Some(300.0), None, None]);
        assert_eq!(fit(500.0, &wants), [None, None, None]);
        // A column not shown takes no room.
        assert_eq!(
            fit(
                700.0,
                &[(None, ASSISTANT_MIN_WIDTH), (Some(230.0), MIN_WIDTH), (None, MIN_WIDTH)]
            ),
            [None, Some(230.0), None]
        );
    }

    /// A panel table written without `side` keeps that panel's own default side, not the left.
    #[test]
    fn a_panel_without_its_side_keeps_its_own_side() -> Result<(), String> {
        let v: toml::Value =
            toml::from_str("[comments]\nshown = false\n[pages]\nwidth = 250\n").map_err(|e| e.to_string())?;
        let d = Dock::from_value(&v);
        assert!(!d.comments.shown);
        assert_eq!(d.comments.side, Side::Right);
        assert_eq!(d.comments.width, RIGHT_WIDTH);
        assert_eq!(d.pages.side, Side::Left);
        assert_eq!(d.pages.width, 250.0);
        Ok(())
    }

    /// A drawn width is kept only once a drag of the column's edge is over, never one the
    /// window squeezed it to (#2034).
    #[test]
    fn only_a_dragged_width_is_kept() {
        let mut d = Dock::default();
        assert!(
            !d.keep_drawn(Some(Side::Left), 170.0, true, false),
            "squeezed by the window"
        );
        assert!(!d.keep_drawn(Some(Side::Left), 300.0, false, true), "still dragging");
        assert!(!d.keep_drawn(None, 400.0, true, false));
        assert_eq!(d, Dock::default());
        assert!(d.keep_drawn(Some(Side::Left), 300.0, false, false));
        assert_eq!(d.column_width(Side::Left), Some(300.0));
        assert!(d.keep_drawn(None, 400.0, false, false));
        assert_eq!(d.assistant_width, 400.0);
    }

    /// Floating takes a panel out of its column and into a window of its own; docking it again
    /// puts it in a column, and the window keeps its place and size for next time (#2135).
    #[test]
    fn a_floating_panel_leaves_its_column_and_docks_again() {
        let mut d = Dock::default();
        d.symbols.shown = false;
        d.float(Pane::Symbols);
        assert!(d.symbols.shown, "floating shows a hidden panel");
        assert_eq!(d.floating(), [Pane::Symbols]);
        assert_eq!(d.column(Side::Right), [Pane::Properties, Pane::Comments]);
        assert_eq!(d.symbols.float_size, FLOAT_SIZE);
        assert!(d.symbols.keep_float_window(Some([100.0, 80.0]), Some([400.0, 600.0])));
        assert!(
            !d.symbols.keep_float_window(Some([100.2, 80.0]), Some([400.0, 600.3])),
            "under half a point"
        );
        assert!(!d.symbols.keep_float_window(None, None), "nothing known keeps what was");
        assert!(
            !d.symbols
                .keep_float_window(Some([f32::NAN, 0.0]), Some([f32::INFINITY, 1.0]))
        );
        assert!(d.symbols.keep_float_window(None, Some([10.0, 10.0])));
        assert_eq!(d.symbols.float_size, FLOAT_MIN, "kept no smaller than the smallest");
        // Hidden while floating: in no column and no window; shown again, it floats again.
        d.symbols.shown = false;
        assert_eq!(d.floating(), []);
        assert!(!d.column(Side::Right).contains(&Pane::Symbols));
        d.symbols.shown = true;
        assert_eq!(d.floating(), [Pane::Symbols]);
        // Docked on the left: in that column at its width, the window's place kept.
        d.move_to(Pane::Symbols, Side::Left);
        assert!(!d.symbols.floating);
        assert_eq!(d.floating(), []);
        assert_eq!(d.column(Side::Left).last(), Some(&Pane::Symbols));
        assert_eq!(d.symbols.float_at, Some([100.0, 80.0]));
    }

    /// The floating state, place and size come back from the preferences; a value that is not
    /// usable is left at the built-in one, and a file without them opens docked (#2135).
    #[test]
    fn the_floating_window_is_kept_in_the_preferences() -> Result<(), String> {
        let mut d = Dock::default();
        d.float(Pane::Properties);
        d.properties
            .keep_float_window(Some([-1200.0, 40.0]), Some([360.0, 700.0]));
        let text = toml::to_string_pretty(&d).map_err(|e| e.to_string())?;
        let back: Dock = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back, d);
        // Never on the system's word: no place is written, and the system places it.
        d.float(Pane::Pages);
        let text = toml::to_string_pretty(&d).map_err(|e| e.to_string())?;
        let back: Dock = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back.pages.float_at, None);
        assert_eq!(back, d);
        // Hand-edited junk falls back; a file from before floating opens docked.
        let v: toml::Value = toml::from_str(
            "[pages]\nfloating = \"yes\"\nfloat_at = [1]\nfloat_size = [\"a\", 2]\n[devices]\nfloat_size = [1, 1]\n",
        )
        .map_err(|e| e.to_string())?;
        let got = Dock::from_value(&v);
        assert_eq!(got.pages, Dock::default().pages);
        assert_eq!(got.devices.float_size, FLOAT_MIN);
        let old: toml::Value = toml::from_str("[pages]\nside = \"right\"\n").map_err(|e| e.to_string())?;
        assert_eq!(Dock::from_value(&old).floating(), []);
        Ok(())
    }

    /// A docked panel's menu floats it; a floating one's menu docks it on either side (#2135).
    #[test]
    fn the_header_menu_floats_and_docks_its_panel() -> Result<(), String> {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut dock = Dock::default();
        click(&ctx, "⋯", &dock)?;
        click(&ctx, "Float in own window", &dock)?;
        assert_eq!(take_cmd(&ctx), Some(DockCmd::Float(Pane::Symbols)));
        dock.float(Pane::Symbols);
        click(&ctx, "⋯", &dock)?;
        assert!(
            click(&ctx, "Float in own window", &dock).is_err(),
            "a floating panel floats already"
        );
        // The menu is still open.
        click(&ctx, "Dock left", &dock)?;
        assert_eq!(take_cmd(&ctx), Some(DockCmd::MoveTo(Pane::Symbols, Side::Left)));
        click(&ctx, "⋯", &dock)?;
        click(&ctx, "Dock right", &dock)?;
        assert_eq!(take_cmd(&ctx), Some(DockCmd::MoveTo(Pane::Symbols, Side::Right)));
        Ok(())
    }

    #[test]
    fn headings_find_their_panel() {
        for p in Pane::ALL {
            assert_eq!(Pane::of_title(p.title()), Some(p));
        }
        assert_eq!(Pane::of_title("Recent projects"), None);
    }
}
