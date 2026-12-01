//! Dockable panels (#2034): which side panels show, on which side of the window, and how wide.
//!
//! The panels that list the project (Pages, Panels, Devices, Symbols, Properties, Comments) stack
//! in one column on each side, in that order. The assistant is a column of its own and the
//! layer list a window of its own. The layout is kept in the preferences; a layout the user
//! saved can be brought back, and Reset goes back to the built-in one.

use serde::{Deserialize, Serialize};

/// One dockable panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

/// One panel: shown or hidden, its side and its width in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    pub shown: bool,
    pub side: Side,
    pub width: f32,
}

impl Default for PaneState {
    fn default() -> Self {
        Self::at(Side::Left, LEFT_WIDTH)
    }
}

impl PaneState {
    const fn at(side: Side, width: f32) -> Self {
        Self {
            shown: true,
            side,
            width,
        }
    }
}

/// The widths the columns open at by default, and the narrowest and widest a column may be.
pub const LEFT_WIDTH: f32 = 230.0;
pub const RIGHT_WIDTH: f32 = 280.0;
pub const ASSISTANT_WIDTH: f32 = 340.0;
pub const MIN_WIDTH: f32 = 160.0;
pub const MAX_WIDTH: f32 = 620.0;

/// The side panels' places. The default is the layout the app always had: Pages, Panels and
/// Devices on the left, Symbols, Properties and Comments on the right, the assistant on the
/// right edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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

    /// The panels shown on `side`, top to bottom.
    pub fn column(&self, side: Side) -> Vec<Pane> {
        Pane::ALL
            .into_iter()
            .filter(|p| {
                let s = self.pane(*p);
                s.shown && s.side == side
            })
            .collect()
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

    /// Show panel `p` on `side`. It takes the width of the column it joins, so the column
    /// does not jump to another width.
    pub fn move_to(&mut self, p: Pane, side: Side) {
        let width = self.column_width(side);
        let s = self.pane_mut(p);
        s.side = side;
        s.shown = true;
        if let Some(w) = width {
            s.width = w;
        }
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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    pub dock: Dock,
    pub layers: bool,
    pub assistant: bool,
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
    MoveTo(Pane, Side),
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

/// Tell the panel headers drawn this frame where each panel is docked.
pub fn publish(ctx: &eframe::egui::Context, dock: &Dock) {
    let sides: Vec<(Pane, Side)> = Pane::ALL.into_iter().map(|p| (p, dock.pane(p).side)).collect();
    ctx.data_mut(|d| d.insert_temp(sides_id(), sides));
}

/// The side panel `p` is docked on, as published this frame; `None` outside the app's columns.
fn side_of(ctx: &eframe::egui::Context, p: Pane) -> Option<Side> {
    ctx.data(|d| d.get_temp::<Vec<(Pane, Side)>>(sides_id()))
        .and_then(|v| v.into_iter().find(|(q, _)| *q == p).map(|(_, s)| s))
}

/// The small menu on a panel's header: move it to the other side or hide it.
pub fn header_menu(ui: &mut eframe::egui::Ui, title: &str) {
    let Some(p) = Pane::of_title(title) else {
        return;
    };
    let Some(side) = side_of(ui.ctx(), p) else {
        return;
    };
    let other = side.other();
    ui.menu_button("⋯", |ui| {
        if ui
            .button(format!("Move to the {} side", other.name()))
            .on_hover_text(format!("Dock the {title} panel on the {} of the window", other.name()))
            .clicked()
        {
            pick(ui, DockCmd::MoveTo(p, other));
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

    #[test]
    fn headings_find_their_panel() {
        for p in Pane::ALL {
            assert_eq!(Pane::of_title(p.title()), Some(p));
        }
        assert_eq!(Pane::of_title("Recent projects"), None);
    }
}
