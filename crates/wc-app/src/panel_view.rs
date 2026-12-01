//! The panel layout view: the mounting plate with its ducts, DIN rails and device footprints,
//! drawn to scale. Devices, rails and ducts are picked and dragged with the primary button, and
//! Escape during a drag puts the item back; a rail's right end or a duct's bottom-right corner
//! is dragged to change its length or size; the arrow keys move the picked device by one step,
//! and Delete takes a picked item off; the wheel zooms and the middle or secondary button pans,
//! as on the schematic canvas. With View > Pan or Zoom to area on, the primary button pans or
//! zooms instead and picks or moves nothing.

use eframe::egui::{self, Align2, FontId, Rect, Sense, Stroke, Vec2};
use wc_core::Point;
use wc_core::panel::PanelItem;

use crate::canvas::{Editor, ViewTool, Xf};
use crate::state::Open;
use crate::theme;

/// Which device item lies under a plate position, topmost first.
fn device_at(items: &[PanelItem], at: Point) -> Option<usize> {
    items.iter().enumerate().rev().find_map(|(i, item)| {
        let (a, b) = item.device_bounds()?;
        (at.x >= a.x && at.x <= b.x && at.y >= a.y && at.y <= b.y).then_some(i)
    })
}

/// Where a dragged device lands when its corner is asked to go to `to`: kept, as turned, on a
/// `pw` x `ph` plate. `None` for an item that is not a device.
fn kept_on_plate(item: &PanelItem, to: Point, pw: f64, ph: f64) -> Option<Point> {
    let PanelItem::Device {
        width,
        height,
        rotation,
        ..
    } = item
    else {
        return None;
    };
    let (w, h) = wc_core::panel::turned_size(*width, *height, *rotation);
    Some(Point::new(
        to.x.clamp(0.0, (pw - w).max(0.0)),
        to.y.clamp(0.0, (ph - h).max(0.0)),
    ))
}

/// Where a device at `at`, `size` big as turned, goes when an arrow key moves it `step` mm in
/// the direction (`dx`, `dy`): kept on a plate `plate` big, as a drag keeps it.
fn nudged(at: Point, size: (f64, f64), plate: (f64, f64), step: f64, dx: f64, dy: f64) -> Point {
    let (w, h) = size;
    let (pw, ph) = plate;
    Point::new(
        (at.x + dx * step).clamp(0.0, (pw - w).max(0.0)),
        (at.y + dy * step).clamp(0.0, (ph - h).max(0.0)),
    )
}

/// A key press in the panel view that moves the picked device or steps through the undo
/// history, in the order the presses came.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelKey {
    /// An arrow key: move the picked device one step this way.
    Nudge(f64, f64),
    Undo,
    Redo,
}

/// Takes this frame's arrow presses (without modifiers) out of the input, in the order they
/// came. With `history`, the Undo and Redo shortcuts (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y) go with
/// them, so a press and an Undo in one frame apply in the order they came (#975); when no
/// arrow was pressed, nothing is taken and the shortcuts go their usual way.
pub fn take_keys(inp: &mut egui::InputState, history: bool) -> Vec<PanelKey> {
    let cmd = egui::Modifiers::COMMAND;
    let key_of = |e: &egui::Event| {
        let egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = e
        else {
            return None;
        };
        let nudge = |dx, dy| modifiers.is_none().then_some(PanelKey::Nudge(dx, dy));
        match key {
            egui::Key::ArrowLeft => nudge(-1.0, 0.0),
            egui::Key::ArrowRight => nudge(1.0, 0.0),
            egui::Key::ArrowUp => nudge(0.0, -1.0),
            egui::Key::ArrowDown => nudge(0.0, 1.0),
            // As the app's shortcuts read them: Ctrl+Shift+Z redoes, Ctrl+Z undoes.
            egui::Key::Z if history && modifiers.matches_logically(cmd | egui::Modifiers::SHIFT) => {
                Some(PanelKey::Redo)
            }
            egui::Key::Z if history && modifiers.matches_logically(cmd) => Some(PanelKey::Undo),
            egui::Key::Y if history && modifiers.matches_logically(cmd) => Some(PanelKey::Redo),
            _ => None,
        }
    };
    let keys: Vec<PanelKey> = inp.events.iter().filter_map(key_of).collect();
    if !keys.iter().any(|k| matches!(k, PanelKey::Nudge(..))) {
        return Vec::new();
    }
    inp.events.retain(|e| key_of(e).is_none());
    keys
}

/// Whether the arrow keys move the panel view's picked device now: a device is picked, no drag
/// runs, and nothing else has the keyboard (`keyboard_edits` is false while a dialog has it).
pub fn arrows_move(ctx: &egui::Context, open: &Open, ed: &Editor, keyboard_edits: bool) -> bool {
    keyboard_edits
        && ed.panel_drag.is_none()
        && !ctx.wants_keyboard_input()
        && ed
            .panel
            .zip(ed.panel_pick)
            .and_then(|(p, i)| open.project.panels.get(p)?.items.get(i))
            .is_some_and(|item| matches!(item, PanelItem::Device { .. }))
}

/// Moves device `i` of panel `panel` one step (the snap, at most 5 mm) the way (`dx`, `dy`)
/// points, as one undo step, kept on the plate as a drag keeps it. Nothing happens, and no undo
/// step is made, when it is not a device or cannot move that way.
pub fn nudge(open: &mut Open, panel: usize, i: usize, snap_step: f64, dx: f64, dy: f64) {
    let step = if snap_step > 0.0 { snap_step.min(5.0) } else { 1.0 };
    let Some(p) = open.project.panels.get(panel) else {
        return;
    };
    let plate = (p.width.max(1.0), p.height.max(1.0));
    let Some(PanelItem::Device {
        at,
        width,
        height,
        rotation,
        ..
    }) = p.items.get(i)
    else {
        return;
    };
    let size = wc_core::panel::turned_size(*width, *height, *rotation);
    let to = nudged(*at, size, plate, step, dx, dy);
    if to == *at {
        return;
    }
    open.checkpoint();
    if let Some(PanelItem::Device { at, .. }) = open.project.panels.get_mut(panel).and_then(|x| x.items.get_mut(i)) {
        *at = to;
    }
    open.edited();
}

/// Which item lies under a plate position: a device first, as they are drawn on top, then a
/// rail, then a duct, topmost first within each.
fn item_at(items: &[PanelItem], at: Point) -> Option<usize> {
    let under = |i: usize, item: &PanelItem| {
        let (a, b) = item.bounds();
        (at.x >= a.x && at.x <= b.x && at.y >= a.y && at.y <= b.y).then_some(i)
    };
    device_at(items, at)
        .or_else(|| {
            let rails = items.iter().enumerate().rev();
            rails
                .filter(|(_, it)| matches!(it, PanelItem::Rail { .. }))
                .find_map(|(i, it)| under(i, it))
        })
        .or_else(|| {
            let ducts = items.iter().enumerate().rev();
            ducts
                .filter(|(_, it)| matches!(it, PanelItem::Duct { .. }))
                .find_map(|(i, it)| under(i, it))
        })
}

/// A rail's or duct's resize handle: the middle of a rail's right end, a duct's bottom-right
/// corner. Devices have none.
fn handle(item: &PanelItem) -> Option<Point> {
    match item {
        // A rail drawn right to left (a negative length) has its right end at `at`.
        PanelItem::Rail { at, length } => Some(Point::new(at.x.max(at.x + length), at.y)),
        PanelItem::Duct { .. } => Some(item.bounds().1),
        PanelItem::Device { .. } => None,
    }
}

/// Side of the square drawn on a picked rail's or duct's resize handle, in screen points; a
/// press inside that square, and only there, resizes.
const HANDLE: f32 = 8.0;

/// The rail or duct whose resize handle's square, `reach` millimetres either way of the
/// handle, holds `at`, with the handle: the picked item's first, then the item under `at`.
fn handle_at(items: &[PanelItem], pick: Option<usize>, at: Point, reach: f64) -> Option<(usize, Point)> {
    let near = |i: usize| {
        let h = handle(items.get(i)?)?;
        ((at.x - h.x).abs() <= reach && (at.y - h.y).abs() <= reach).then_some((i, h))
    };
    pick.and_then(near).or_else(|| item_at(items, at).and_then(near))
}

/// The panel view's zoom limits, in screen points per millimetre: lower than the schematic's,
/// so a large plate fits.
pub const ZOOM_LIMITS: (f32, f32) = (0.05, 20.0);

/// `keyboard_edits` is false while something else has the keyboard, such as an app dialog: the
/// arrow keys then leave the picked device where it is.
pub fn show(ui: &mut egui::Ui, open: &mut Open, ed: &mut Editor, panel: usize, snap_step: f64, keyboard_edits: bool) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    ed.view.size = rect.size();
    let painter = ui.painter_at(rect);
    let t = theme::Theme::of(ui.ctx());
    painter.rect_filled(rect, 0.0, t.backdrop);
    let Some(p) = open.project.panels.get(panel).cloned() else {
        ed.panel = None;
        return;
    };
    let (pw, ph) = (p.width.max(1.0), p.height.max(1.0));
    if ed.view.fit {
        let z = ((rect.width() - 64.0) / pw as f32)
            .min((rect.height() - 72.0) / ph as f32)
            .max(0.05);
        ed.view.zoom = z;
        ed.view.offset = Vec2::new(
            (rect.width() - pw as f32 * z) / 2.0,
            (rect.height() - ph as f32 * z) / 2.0 + 6.0,
        );
        ed.view.fit = false;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0);
        if scroll.abs() > 0.0
            && let Some(hp) = resp.hover_pos()
        {
            ed.view.zoom_about(hp - rect.min, (scroll / 300.0).exp(), ZOOM_LIMITS);
        }
    }
    // While View > Pan or Zoom to area is on, the primary button only pans or zooms: nothing is
    // picked, moved or resized.
    let view_tool = ed.view_tool;
    let pan_tool = view_tool == Some(ViewTool::Pan) && resp.dragged_by(egui::PointerButton::Primary);
    if pan_tool || resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) {
        ed.view.offset += resp.drag_delta();
    }
    let xf = Xf {
        origin: rect.min + ed.view.offset,
        zoom: ed.view.zoom,
    };

    // Pick and drag devices, rails and ducts.
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos()).map(|q| xf.mm(q));
    ed.cursor = pointer;
    // A drag starts where the button went down, which can be some way from where the pointer
    // is by the time the movement counts as a drag.
    let pressed_at = ui.input(|i| i.pointer.press_origin()).map(|q| xf.mm(q));
    if view_tool.is_none()
        && resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(at) = pressed_at.or(pointer)
    {
        // A press inside the square drawn on a rail's right end or a duct's bottom-right
        // corner resizes it.
        let reach = f64::from(HANDLE / 2.0) / f64::from(ed.view.zoom.max(0.01));
        let resize = handle_at(&p.items, ed.panel_pick, at, reach);
        ed.panel_resize = resize.is_some();
        ed.panel_pick = resize.map(|(i, _)| i).or_else(|| item_at(&p.items, at));
        if let Some(item) = ed.panel_pick.and_then(|i| p.items.get(i)) {
            let a = resize.map_or_else(|| item.anchor(), |(_, h)| h);
            ed.panel_drag = Some((Point::new(at.x - a.x, at.y - a.y), None, item.clone()));
        }
    }
    // Something else made an undo step since the drag's own (the assistant, say): the drag
    // ends where the item is, so its later moves never land in that other step, and Escape no
    // longer puts the item back.
    if let Some((_, Some(step), _)) = &ed.panel_drag
        && open.history_count() != *step
    {
        ed.panel_drag = None;
    }
    // Escape puts the item back as it was when the drag started and drops the drag's undo
    // step; the release afterwards changes nothing.
    if let (Some((_, checkpoint, start)), Some(i)) = (ed.panel_drag.clone(), ed.panel_pick)
        && ui.input(|inp| inp.key_pressed(egui::Key::Escape))
    {
        ed.panel_drag = None;
        if let Some(step) = checkpoint
            && let Some(item) = open.project.panels.get_mut(panel).and_then(|x| x.items.get_mut(i))
        {
            // The item as it was, exactly: moving it back by the offset can leave a duct's
            // far corner off by a rounding error.
            *item = start;
            open.edited();
            // Only when the latest step is still this drag's (nothing has touched the history
            // since its checkpoint): then it changes nothing any more.
            if open.history_count() == step && open.before_last_change() == Some(&open.project) {
                open.forget_terminal_change();
                open.forget_last_change();
            }
        }
    }
    if view_tool.is_none() && resp.clicked_by(egui::PointerButton::Primary) {
        ed.panel_pick = pointer.and_then(|at| item_at(&p.items, at));
    }
    // A right-click picks the item under the pointer too, before the arrow keys below act on the
    // pick; a right-click drag still pans the view. Not during a drag: the dragged item stays
    // the picked one, so Escape and the release still apply to it.
    if resp.secondary_clicked() && ed.panel_drag.is_none() {
        ed.panel_pick = pointer.and_then(|at| item_at(&p.items, at));
    }
    if let (Some((grab, checkpoint, start)), Some(i), Some(at)) = (ed.panel_drag.clone(), ed.panel_pick, pointer)
        && resp.dragged_by(egui::PointerButton::Primary)
        && view_tool.is_none()
    {
        let step = if snap_step > 0.0 { snap_step.min(5.0) } else { 1.0 };
        let snap = |v: f64| (v / step).round() * step;
        let mut to = Point::new(snap(at.x - grab.x), snap(at.y - grab.y));
        // Near a DIN rail, the device clips onto it: its middle goes on the rail's centre line.
        if let Some((a, b)) = p.items.get(i).and_then(PanelItem::device_bounds) {
            // The outline as turned on the plate.
            let height = b.y - a.y;
            let middle = to.y + height / 2.0;
            let rail = p.items.iter().find_map(|r| match r {
                PanelItem::Rail { at: ra, length }
                    if (ra.y - middle).abs() < 20.0 && at.x >= ra.x && at.x <= ra.x + length =>
                {
                    Some(ra.y)
                }
                _ => None,
            });
            if let Some(y) = rail {
                to.y = y - height / 2.0;
            }
        }
        // A rail's length or a duct's size changes by its handle, kept on the plate, a rail
        // never shorter than the devices on it.
        if ed.panel_resize {
            let mut resized = p.clone();
            if resized.resize_item(i, to) {
                if checkpoint.is_none() {
                    open.checkpoint();
                    ed.panel_drag = Some((grab, Some(open.history_count()), start.clone()));
                }
                if let (Some(slot), Some(item)) = (
                    open.project.panels.get_mut(panel).and_then(|x| x.items.get_mut(i)),
                    resized.items.get(i),
                ) {
                    *slot = item.clone();
                    open.edited();
                }
            }
        }
        // A rail or a duct moves whole, kept on the plate.
        else if let Some(item) = p.items.get(i).filter(|it| !matches!(it, PanelItem::Device { .. })) {
            let mut moved = item.clone();
            moved.move_on_plate(to, pw, ph);
            if moved != *item {
                if checkpoint.is_none() {
                    open.checkpoint();
                    ed.panel_drag = Some((grab, Some(open.history_count()), start.clone()));
                }
                if let Some(slot) = open.project.panels.get_mut(panel).and_then(|x| x.items.get_mut(i)) {
                    *slot = moved;
                    open.edited();
                }
            }
        }
        // Keep the device on the plate before comparing, so a drag against an edge that leaves
        // the device where it is takes no undo step.
        let to = p.items.get(i).and_then(|d| kept_on_plate(d, to, pw, ph)).unwrap_or(to);
        let moved = matches!(p.items.get(i), Some(PanelItem::Device { at: a, .. }) if *a != to);
        if moved {
            if checkpoint.is_none() {
                open.checkpoint();
                ed.panel_drag = Some((grab, Some(open.history_count()), start));
            }
            if let Some(PanelItem::Device { at: a, .. }) =
                open.project.panels.get_mut(panel).and_then(|x| x.items.get_mut(i))
            {
                *a = to;
                open.edited();
            }
        }
    }
    if resp.drag_stopped() {
        ed.panel_drag = None;
    }
    // The arrow keys move the picked device by one step each press, one undo step a press, kept
    // on the plate as a drag keeps it. The keys are used up here, so nothing else (such as the
    // schematic page behind this view) acts on them too. Not while a dialog is open.
    if keyboard_edits
        && ed.panel_drag.is_none()
        && !ui.ctx().wants_keyboard_input()
        && let Some(i) = ed.panel_pick
        && matches!(p.items.get(i), Some(PanelItem::Device { .. }))
    {
        // The snap step, also while snap is off, as the schematic's arrow keys move.
        let step = if snap_step > 0.0 { snap_step } else { ed.nudge_step };
        let presses = ui.input_mut(|inp| take_keys(inp, false));
        for key in presses {
            if let PanelKey::Nudge(dx, dy) = key {
                nudge(open, panel, i, step, dx, dy);
            }
        }
    }
    let p = open.project.panels.get(panel).cloned().unwrap_or(p);
    // The right-click menu: the toolbar's edits for the picked item, as on a schematic page.
    let actions = ed.panel_pick.and_then(|i| p.items.get(i)).map_or(&[][..], menu_actions);
    if !actions.is_empty() {
        resp.context_menu(|ui| {
            for &a in actions {
                let info = a.info();
                if ui
                    .add(
                        egui::Button::new(info.label)
                            .shortcut_text(crate::chrome::shortcut_hint(ui.ctx().os(), info.shortcut)),
                    )
                    .clicked()
                {
                    ed.menu_action = Some(a);
                    ui.close_menu();
                }
            }
        });
    }

    // The plate.
    let plate = Rect::from_two_pos(xf.s(Point::new(0.0, 0.0)), xf.s(Point::new(pw, ph)));
    painter.add(
        egui::epaint::Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: t.shadow,
        }
        .as_shape(plate, 2.0),
    );
    painter.rect_filled(plate, 2.0, t.paper);
    if plate.top() - rect.top() > 22.0 {
        painter.text(
            plate.left_top() + Vec2::new(0.0, -8.0),
            Align2::LEFT_BOTTOM,
            format!("Panel  ·  {}  ·  {} x {} mm", p.name, p.width, p.height),
            theme::strong(12.0),
            t.muted,
        );
    }
    let hair = Stroke::new(1.0_f32, t.faint);
    let picked_stroke = Stroke::new(2.0_f32, t.selection);
    let fills = duct_fills(&open.project, &open.parts, open.revision(), ed, &p);
    let mut duct_number = 0;
    for (i, item) in p.items.iter().enumerate() {
        let picked = ed.panel_pick == Some(i);
        match item {
            PanelItem::Duct { min, max } => {
                let r = Rect::from_two_pos(xf.s(*min), xf.s(*max));
                duct_number += 1;
                let fill = fills.iter().find(|f| f.duct == duct_number && f.wires > 0);
                let over = fill.is_some_and(|f| f.fill() > wc_core::wire_length::DUCT_FULL);
                painter.rect_filled(r, 0.0, t.grid.gamma_multiply(0.6));
                if over {
                    painter.rect_filled(r, 0.0, t.error.gamma_multiply(0.25));
                }
                painter.rect_stroke(
                    r,
                    0.0,
                    if picked { picked_stroke } else { hair },
                    egui::StrokeKind::Inside,
                );
                // Slots across the duct.
                let vertical = (max.y - min.y) > (max.x - min.x);
                let (len, along) = if vertical {
                    (max.y - min.y, 0)
                } else {
                    (max.x - min.x, 1)
                };
                let mut d = 15.0;
                while d < len && xf.zoom * 15.0 > 4.0 {
                    let (a, b) = if along == 0 {
                        (Point::new(min.x + 8.0, min.y + d), Point::new(max.x - 8.0, min.y + d))
                    } else {
                        (Point::new(min.x + d, min.y + 8.0), Point::new(min.x + d, max.y - 8.0))
                    };
                    painter.line_segment([xf.s(a), xf.s(b)], hair);
                    d += 15.0;
                }
                // How full it is, where there is room to say so.
                if let Some(f) = fill
                    && r.width().min(r.height()) >= 12.0
                    && r.width().max(r.height()) >= 40.0
                {
                    painter.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        format!("{}%", (f.fill() * 100.0).round()),
                        FontId::proportional(11.0),
                        if over { t.error } else { t.muted },
                    );
                }
            }
            PanelItem::Rail { at, length } => {
                let st = Stroke::new(1.0_f32, t.muted);
                let (a, b) = item.bounds();
                let r = Rect::from_two_pos(xf.s(a), xf.s(b));
                if picked {
                    painter.rect_filled(r, 0.0, t.accent_soft);
                }
                painter.rect_stroke(
                    r,
                    0.0,
                    if picked { picked_stroke } else { st },
                    egui::StrokeKind::Inside,
                );
                for dy in [-12.5, 12.5] {
                    painter.line_segment(
                        [
                            xf.s(Point::new(at.x, at.y + dy)),
                            xf.s(Point::new(at.x + length, at.y + dy)),
                        ],
                        st,
                    );
                }
            }
            PanelItem::Device { .. } => {}
        }
    }
    for (i, item) in p.items.iter().enumerate() {
        if let PanelItem::Device {
            tag,
            at,
            width,
            height,
            rotation,
        } = item
        {
            let (w, h) = wc_core::panel::turned_size(*width, *height, *rotation);
            let r = Rect::from_two_pos(xf.s(*at), xf.s(Point::new(at.x + w, at.y + h)));
            let picked = ed.panel_pick == Some(i);
            painter.rect_filled(r, 1.0, if picked { t.accent_soft } else { t.paper });
            // A part with a maker's outline drawing is drawn with it, inside a faint box (#312).
            let footprint = open
                .project
                .devices
                .get(tag)
                .and_then(|d| d.part.as_ref())
                .and_then(|id| open.parts.get(id))
                .and_then(|part| part.footprint.as_ref());
            if let Some(f) = footprint {
                let st = Stroke::new(1.0_f32, t.ink);
                for s in f.placed_turned(*at, *width, *height, *rotation) {
                    crate::canvas::paint_shape(&painter, &xf, &s, st);
                }
            }
            painter.rect_stroke(
                r,
                1.0,
                Stroke::new(
                    if picked {
                        2.0_f32
                    } else if ed.line_weights {
                        1.2
                    } else {
                        crate::canvas::THIN_LINE_PX
                    },
                    if picked {
                        t.selection
                    } else if footprint.is_some() {
                        t.faint
                    } else {
                        t.ink
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let label = format!("-{}", tag.product.join("."));
            let size = (r.width() / (label.chars().count().max(1) as f32 * 0.62)).clamp(6.0, 14.0);
            if size * 0.62 * label.chars().count() as f32 <= r.width() + 1.0 {
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    FontId::proportional(size),
                    t.ink,
                );
            }
        }
    }
    // The picked device's wires, the way their lengths are measured: into the nearest duct,
    // along the ducts and out to the other device.
    // View > Line weights off draws these thin too, as on a schematic page.
    let route_width = if ed.line_weights {
        1.5
    } else {
        crate::canvas::THIN_LINE_PX
    };
    let route_stroke = Stroke::new(route_width, t.accent);
    for path in picked_routes(&open.project, &p, ed.panel_pick) {
        let points: Vec<egui::Pos2> = path.iter().map(|q| xf.s(*q)).collect();
        painter.add(egui::Shape::line(points, route_stroke));
    }
    // The picked rail's or duct's resize handle, over the devices: a press
    // inside it resizes even where a device covers the rail's end.
    if let Some(h) = ed.panel_pick.and_then(|i| p.items.get(i)).and_then(handle) {
        painter.rect_filled(Rect::from_center_size(xf.s(h), Vec2::splat(HANDLE)), 1.0, t.selection);
    }
    // The picked item's full tag or kind, size and place, at the bottom of the view.
    let pick = ed.panel_pick;
    let info = pick.and_then(|i| p.items.get(i)).map(|item| match item {
        PanelItem::Device {
            tag,
            at,
            width,
            height,
            rotation,
        } => format!(
            "{tag}  ·  {width} x {height} mm{} at x {:.0}, y {:.0}  ·  drag to move, R to rotate, Delete to take it off the plate",
            turned_note(*rotation),
            at.x,
            at.y
        ),
        PanelItem::Rail { at, length } => format!(
            "DIN rail  ·  {length:.0} mm long at x {:.0}, y {:.0}{}  ·  drag to move, drag its right end to change its length (not shorter than the devices on it), Delete to take it off the plate",
            at.x,
            at.y,
            pick.map(|i| rail_fill_note(&p, i)).unwrap_or_default()
        ),
        PanelItem::Duct { .. } => {
            let (a, b) = item.bounds();
            format!(
                "Wire duct  ·  {:.0} x {:.0} mm at x {:.0}, y {:.0}{}  ·  drag to move, drag its bottom-right corner to resize, Delete to take it off the plate",
                b.x - a.x,
                b.y - a.y,
                a.x,
                a.y,
                pick.map(|i| duct_fill_note(&open.project, &open.parts, &p, i)).unwrap_or_default()
            )
        }
    });
    let hint = match info {
        Some(info) => info,
        None => {
            // The plate's heat on a line of its own above the hint, so a narrow view does not
            // cut it off with the hint's instruction.
            let heat = cached_heat_note(open, ed, &p);
            if !heat.is_empty() {
                painter.text(
                    rect.center_bottom() + Vec2::new(0.0, -28.0),
                    Align2::CENTER_BOTTOM,
                    heat,
                    FontId::proportional(12.0),
                    t.muted,
                );
            }
            let n = p.device_tags().len();
            format!("{n} device(s) on the plate  ·  Page menu → Arrange devices puts the rest on the rails")
        }
    };
    painter.text(
        rect.center_bottom() + Vec2::new(0.0, -12.0),
        Align2::CENTER_BOTTOM,
        hint,
        FontId::proportional(12.0),
        t.muted,
    );
    // View > Zoom to area: the dragged rectangle over the plate, fitted on release.
    if view_tool == Some(ViewTool::ZoomArea) {
        crate::canvas::zoom_area_tool(&painter, &resp, ed, &xf, rect.size(), &t, ZOOM_LIMITS);
    }
}

/// [`heat_note`] for `panel`, worked out again only when the project edit revision or the panel
/// changed.
fn cached_heat_note(open: &Open, ed: &mut Editor, panel: &wc_core::panel::Panel) -> String {
    let revision = open.revision();
    if let Some((rev, cached, note)) = &ed.heat_note
        && *rev == revision
        && cached == panel
    {
        return note.clone();
    }
    let note = heat_note(&open.project, &open.symbols, &open.parts, panel);
    ed.heat_note = Some((revision, panel.clone(), note.clone()));
    note
}

/// The heat the devices on `panel` give off ([`wc_report::plate_heat_note`]), as the PDF's panel
/// sheet says it too.
fn heat_note(
    project: &wc_core::Project,
    symbols: &std::collections::BTreeMap<String, wc_core::Symbol>,
    parts: &std::collections::BTreeMap<String, wc_core::Part>,
    panel: &wc_core::panel::Panel,
) -> String {
    wc_report::plate_heat_note(
        &wc_report::Inputs {
            project,
            symbols,
            parts,
        },
        panel,
    )
}

/// How full the ducts of `panel` are ([`wc_core::wire_length::duct_fill`] with the project's
/// duct depth), worked out again only when the project edit `revision` or the panel changed.
fn duct_fills(
    project: &wc_core::Project,
    parts: &std::collections::BTreeMap<String, wc_core::Part>,
    revision: u64,
    ed: &mut Editor,
    panel: &wc_core::panel::Panel,
) -> Vec<wc_core::wire_length::DuctFill> {
    if let Some((rev, cached, fills)) = &ed.duct_fill
        && *rev == revision
        && cached == panel
    {
        return fills.clone();
    }
    let cables = wc_core::wire_length::cable_diameters(project, parts);
    let fills = wc_core::wire_length::duct_fill(project, Some(&panel.id), project.meta.duct_depth(), &cables);
    ed.duct_fill = Some((revision, panel.clone(), fills.clone()));
    fills
}

/// The ways the picked device's wires run on the plate (none when no device is picked).
fn picked_routes(project: &wc_core::Project, panel: &wc_core::panel::Panel, pick: Option<usize>) -> Vec<Vec<Point>> {
    match pick.and_then(|i| panel.items.get(i)) {
        Some(PanelItem::Device { tag, .. }) => wc_core::wire_length::device_routes(project, &panel.id, tag),
        _ => Vec::new(),
    }
}

/// How full the rail at item `index` of `panel` is, as `panel rails` gives it ([`Panel::rail_fill`]):
/// "  ·  2 device(s), 90 mm used, 420 mm free (18% full)", or nothing when no device is on it.
///
/// [`Panel::rail_fill`]: wc_core::panel::Panel::rail_fill
fn rail_fill_note(panel: &wc_core::panel::Panel, index: usize) -> String {
    let number = panel
        .items
        .iter()
        .take(index + 1)
        .filter(|it| matches!(it, PanelItem::Rail { .. }))
        .count();
    panel
        .rail_fill()
        .into_iter()
        .find(|r| r.rail == number && !r.devices.is_empty())
        .map(|r| {
            format!(
                "  ·  {} device(s), {} mm used, {} mm free ({}% full)",
                r.devices.len(),
                r.used.round(),
                r.free().round(),
                (r.fill() * 100.0).round()
            )
        })
        .unwrap_or_default()
}

/// How full the duct at item `index` of `panel` is, as `panel fill` gives it (ducts as deep as
/// the project says, else 60 mm; cables with an outer diameter in `parts` or their own properties
/// by it): "  ·  3 wire(s), 12% full", or nothing when no wire runs along it.
fn duct_fill_note(
    project: &wc_core::Project,
    parts: &std::collections::BTreeMap<String, wc_core::Part>,
    panel: &wc_core::panel::Panel,
    index: usize,
) -> String {
    let number = panel
        .items
        .iter()
        .take(index + 1)
        .filter(|it| matches!(it, PanelItem::Duct { .. }))
        .count();
    let depth = project.meta.duct_depth();
    let cables = wc_core::wire_length::cable_diameters(project, parts);
    wc_core::wire_length::duct_fill(project, Some(&panel.id), depth, &cables)
        .into_iter()
        .find(|f| f.duct == number && f.wires > 0)
        .map(|f| {
            let full = wc_core::wire_length::DUCT_FULL;
            let over = if f.fill() > full {
                format!(", more than {}% (taken as {depth} mm deep)", (full * 100.0).round())
            } else {
                String::new()
            };
            let cables = if f.cables > 0 {
                format!(", {} cable(s) by outer diameter", f.cables)
            } else {
                String::new()
            };
            format!(
                "  ·  {} wire(s){cables}, {}% full{over}",
                f.wires,
                (f.fill() * 100.0).round()
            )
        })
        .unwrap_or_default()
}

/// The right-click menu's commands for a picked panel item: a device turns and comes off the
/// plate, a rail or duct only comes off. The picked one is left in [`Editor::menu_action`] for
/// the app to run, as its toolbar button would be.
fn menu_actions(item: &PanelItem) -> &'static [crate::actions::Action] {
    use crate::actions::Action;
    match item {
        PanelItem::Device { .. } => &[Action::Rotate, Action::Delete],
        PanelItem::Rail { .. } | PanelItem::Duct { .. } => &[Action::Delete],
    }
}

/// ", turned 90°" for a turned device, nothing for an upright one.
pub fn turned_note(rotation: wc_core::geom::Rotation) -> String {
    use wc_core::geom::Rotation;
    match rotation {
        Rotation::R0 => String::new(),
        Rotation::R90 => ", turned 90°".into(),
        Rotation::R180 => ", turned 180°".into(),
        Rotation::R270 => ", turned 270°".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness::{Harness, device_pos, key, primary};

    /// What the tests that run the panel view in egui frames share (#977).
    mod harness {
        use std::cell::Cell;

        use super::*;

        /// Runs the panel view in egui frames, one context for all of them, and finds where a
        /// plate position is on screen.
        pub(super) struct Harness {
            pub(super) ctx: egui::Context,
            screen: Option<Vec2>,
            margin: bool,
            panel: usize,
            snap: f64,
            keyboard_edits: bool,
            /// The top-left corner of the view's area in the last frame.
            corner: Cell<egui::Pos2>,
        }

        /// What one frame gives back.
        pub(super) struct Ran {
            pub out: egui::FullOutput,
            /// How many input events are left after the panel view: the ones it did not use up.
            pub left: usize,
        }

        impl Harness {
            /// Panel 0 in an 800 x 600 point window, the view filling it, snapping to 5 mm, with
            /// keyboard edits allowed.
            pub fn new() -> Self {
                let ctx = egui::Context::default();
                crate::theme::install_fonts(&ctx);
                Self {
                    ctx,
                    screen: Some(Vec2::new(800.0, 600.0)),
                    margin: false,
                    panel: 0,
                    snap: 5.0,
                    keyboard_edits: true,
                    corner: Cell::new(egui::Pos2::ZERO),
                }
            }

            /// The window's size; `None` leaves it to egui.
            pub fn screen(mut self, size: Option<Vec2>) -> Self {
                self.screen = size;
                self
            }

            /// The view sits inside the central panel's usual margin.
            pub fn margin(mut self) -> Self {
                self.margin = true;
                self
            }

            pub fn panel(mut self, panel: usize) -> Self {
                self.panel = panel;
                self
            }

            pub fn snap(mut self, step: f64) -> Self {
                self.snap = step;
                self
            }

            /// Whether keyboard edits are allowed (they are not while a dialog is open).
            pub fn keyboard_edits(mut self, on: bool) -> Self {
                self.keyboard_edits = on;
                self
            }

            /// One frame with `events`.
            pub fn frame(&self, o: &mut Open, ed: &mut Editor, events: Vec<egui::Event>) -> Ran {
                self.frame_at(o, ed, None, events)
            }

            /// One frame with `events`, at `time` seconds when given.
            pub fn frame_at(&self, o: &mut Open, ed: &mut Editor, time: Option<f64>, events: Vec<egui::Event>) -> Ran {
                let input = egui::RawInput {
                    screen_rect: self.screen.map(|size| Rect::from_min_size(egui::Pos2::ZERO, size)),
                    time,
                    events,
                    ..Default::default()
                };
                let mut left = 0;
                let out = self.ctx.run(input, |ctx| {
                    let central = egui::CentralPanel::default();
                    let central = if self.margin {
                        central
                    } else {
                        central.frame(egui::Frame::NONE)
                    };
                    central.show(ctx, |ui| {
                        self.corner.set(ui.cursor().min);
                        show(ui, o, ed, self.panel, self.snap, self.keyboard_edits);
                    });
                    left = ctx.input(|i| i.events.len());
                });
                Ran { out, left }
            }

            /// Where plate position `q` (millimetres) is on screen, as of the last frame.
            pub fn to_screen(&self, ed: &Editor, q: Point) -> egui::Pos2 {
                self.corner.get() + ed.view.offset + Vec2::new(q.x as f32, q.y as f32) * ed.view.zoom
            }
        }

        /// The primary button pressed or let go at `pos`.
        pub fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }
        }

        /// `key` pressed, with no modifiers.
        pub fn key(key: egui::Key) -> egui::Event {
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }
        }

        /// Where device `i` of panel 0 is.
        pub fn device_pos(o: &Open, i: usize) -> Point {
            match o.project.panels[0].items.get(i) {
                Some(PanelItem::Device { at, .. }) => *at,
                _ => unreachable!("the device is there"),
            }
        }
    }

    /// In the panel view Zoom out uses the panel view's limits, below the schematic's, and
    /// keeps the centre of the view in place (#826).
    #[test]
    fn zoom_keys_use_the_panel_limits() {
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.view = crate::canvas::View {
            zoom: 0.1,
            offset: Vec2::new(100.0, 50.0),
            fit: false,
            size: Vec2::new(1000.0, 700.0),
        };
        let centre = |ed: &Editor| (ed.view.size / 2.0 - ed.view.offset) / ed.view.zoom;
        let before = centre(&ed);
        ed.zoom_keys(0.8);
        assert!((ed.view.zoom - 0.08).abs() < 1e-6, "{}", ed.view.zoom);
        assert!((centre(&ed) - before).length() < 1e-2, "{:?} {before:?}", centre(&ed));
        ed.view.zoom = 0.05;
        ed.zoom_keys(0.8);
        assert!((ed.view.zoom - 0.05).abs() < 1e-6, "{}", ed.view.zoom);
    }

    #[test]
    fn picks_the_topmost_device() {
        let dev = |x: f64| PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(x, 0.0),
            width: 10.0,
            height: 10.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let items = vec![
            PanelItem::Rail {
                at: Point::new(0.0, 5.0),
                length: 100.0,
            },
            dev(0.0),
            dev(5.0),
        ];
        assert_eq!(device_at(&items, Point::new(7.0, 5.0)), Some(2));
        assert_eq!(device_at(&items, Point::new(2.0, 5.0)), Some(1));
        assert_eq!(device_at(&items, Point::new(50.0, 5.0)), None);
    }

    #[test]
    fn a_device_against_the_plate_edge_stays_put() {
        let item = PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(0.0, 0.0),
            width: 10.0,
            height: 40.0,
            rotation: wc_core::geom::Rotation::R90,
        };
        // Dragged further out past the top-left corner, it stays where it is.
        assert_eq!(
            kept_on_plate(&item, Point::new(-15.0, -5.0), 100.0, 100.0),
            Some(Point::new(0.0, 0.0))
        );
        // Turned, it is 40 mm wide: the right edge stops it at x = 60.
        assert_eq!(
            kept_on_plate(&item, Point::new(90.0, 95.0), 100.0, 100.0),
            Some(Point::new(60.0, 90.0))
        );
        assert_eq!(
            kept_on_plate(&item, Point::new(20.0, 30.0), 100.0, 100.0),
            Some(Point::new(20.0, 30.0))
        );
        let rail = PanelItem::Rail {
            at: Point::new(0.0, 0.0),
            length: 10.0,
        };
        assert_eq!(kept_on_plate(&rail, Point::new(-5.0, 0.0), 100.0, 100.0), None);
    }

    #[test]
    fn dragging_an_edge_device_outward_takes_no_undo_step() {
        let (_tmp, mut o) = crate::state::tests::project();
        let mut plate = wc_core::panel::Panel::new("pl1", "Plate", 200.0, 100.0);
        plate.items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(0.0, 0.0),
            width: 20.0,
            height: 20.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        o.project.panels.push(plate);
        o.dirty = false;
        let panel = o.project.panels.len() - 1;
        assert!(!o.can_undo());
        let mut ed = Editor::default();
        let h = Harness::new().margin().panel(panel).snap(0.0);
        // Find where the device's middle (10, 10 mm) is on screen.
        h.frame(&mut o, &mut ed, Vec::new());
        let start = h.to_screen(&ed, Point::new(10.0, 10.0));
        h.frame(
            &mut o,
            &mut ed,
            vec![egui::Event::PointerMoved(start), primary(start, true)],
        );
        // Drag left, past the plate's left edge, in 10 px steps.
        let mut at = start;
        for _ in 0..4 {
            at.x -= 10.0;
            h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(at)]);
        }
        h.frame(&mut o, &mut ed, vec![primary(at, false)]);
        h.frame(&mut o, &mut ed, Vec::new());
        assert!(matches!(
            o.project.panels[panel].items[0],
            PanelItem::Device { at, .. } if at == Point::new(0.0, 0.0)
        ));
        assert!(!o.can_undo(), "no undo step for a drag that moves nothing");
        assert!(!o.dirty, "the project is not marked as changed");
    }

    #[test]
    fn arrow_keys_move_a_device_one_step_and_keep_it_on_the_plate() {
        let at = Point::new(100.0, 50.0);
        assert_eq!(
            nudged(at, (40.0, 60.0), (400.0, 300.0), 5.0, 1.0, 0.0),
            Point::new(105.0, 50.0)
        );
        assert_eq!(
            nudged(at, (40.0, 60.0), (400.0, 300.0), 2.5, 0.0, -1.0),
            Point::new(100.0, 47.5)
        );
        // At the plate's edges it stays on the plate.
        let corner = Point::new(0.0, 240.0);
        assert_eq!(nudged(corner, (40.0, 60.0), (400.0, 300.0), 5.0, -1.0, 0.0), corner);
        assert_eq!(nudged(corner, (40.0, 60.0), (400.0, 300.0), 5.0, 0.0, 1.0), corner);
        assert_eq!(
            nudged(Point::new(358.0, 0.0), (40.0, 60.0), (400.0, 300.0), 5.0, 1.0, 0.0),
            Point::new(360.0, 0.0)
        );
    }

    /// With the history keys, an arrow press takes the Undo and Redo shortcuts with it, in the
    /// order they came; with no arrow press, nothing is taken (#975).
    #[test]
    fn panel_keys_keep_arrows_and_undo_in_order() {
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let cmd = egui::Modifiers::COMMAND;
        let none = egui::Modifiers::NONE;
        let take = |events: Vec<egui::Event>, history: bool| {
            let ctx = egui::Context::default();
            let mut got = Vec::new();
            let mut left = 0;
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                got = ctx.input_mut(|i| take_keys(i, history));
                left = ctx.input(|i| i.events.len());
            });
            (got, left)
        };
        let events = vec![
            key(egui::Key::ArrowRight, none),
            key(egui::Key::Z, cmd),
            key(egui::Key::ArrowUp, none),
            key(egui::Key::Z, cmd | egui::Modifiers::SHIFT),
            key(egui::Key::Y, cmd),
            key(egui::Key::S, cmd),
        ];
        assert_eq!(
            take(events.clone(), true),
            (
                vec![
                    PanelKey::Nudge(1.0, 0.0),
                    PanelKey::Undo,
                    PanelKey::Nudge(0.0, -1.0),
                    PanelKey::Redo,
                    PanelKey::Redo,
                ],
                1
            ),
            "Ctrl+S is left for the app"
        );
        assert_eq!(
            take(events, false),
            (vec![PanelKey::Nudge(1.0, 0.0), PanelKey::Nudge(0.0, -1.0)], 4)
        );
        assert_eq!(take(vec![key(egui::Key::Z, cmd)], true), (Vec::new(), 1));
    }

    #[test]
    fn a_picked_duct_or_rail_says_how_full_it_is() {
        use wc_core::project::{Endpoint, Page, PlacedSymbol, Wire};
        let tag = |t: &str| wc_core::DeviceTag::parse(t).unwrap_or_default();
        let mut project = wc_core::Project::new("t");
        let mut page = Page::new("p1", "1", "");
        for (id, t) in [("s1", "-K1"), ("s2", "-K2")] {
            page.symbols.push(PlacedSymbol {
                id: id.into(),
                symbol: "wc.coil".into(),
                at: Point::default(),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag(t)),
            });
        }
        let pin = |item: &str| Endpoint::Pin {
            item: item.into(),
            pin: "A1".into(),
        };
        page.wires.push(Wire {
            id: "w1".into(),
            from: pin("s1"),
            to: pin("s2"),
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: wc_core::WireSpec {
                section: Some("2.5 mm²".into()),
                ..Default::default()
            },
        });
        project.pages.push(page);
        let device = |t: &str, x: f64| PanelItem::Device {
            tag: tag(t),
            at: Point::new(x, 100.0),
            width: 20.0,
            height: 40.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let mut panel = wc_core::panel::Panel::new("panel1", "Main", 600.0, 400.0);
        panel.items = vec![
            device("-K1", 100.0),
            // An empty duct at the bottom, then the one the wire runs along, 4 mm across.
            PanelItem::Duct {
                min: Point::new(0.0, 360.0),
                max: Point::new(600.0, 400.0),
            },
            PanelItem::Duct {
                min: Point::new(0.0, 0.0),
                max: Point::new(600.0, 4.0),
            },
            device("-K2", 300.0),
        ];
        project.panels.push(panel.clone());
        assert_eq!(duct_fill_note(&project, &Default::default(), &panel, 1), "");
        // A rail under the two devices (their middles at y 120): 40 of 400 mm taken; a picked
        // rail says so, one with nothing on it nothing.
        let mut railed = panel.clone();
        railed.items.push(PanelItem::Rail {
            at: Point::new(100.0, 120.0),
            length: 400.0,
        });
        railed.items.push(PanelItem::Rail {
            at: Point::new(100.0, 300.0),
            length: 400.0,
        });
        assert_eq!(
            rail_fill_note(&railed, 4),
            "  ·  2 device(s), 40 mm used, 360 mm free (10% full)"
        );
        assert_eq!(rail_fill_note(&railed, 5), "");
        assert_eq!(rail_fill_note(&railed, 0), "", "not a rail");
        // A picked device shows its wire's way; a duct shows none.
        let routes = picked_routes(&project, &panel, Some(0));
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].first(), Some(&Point::new(110.0, 120.0)));
        assert_eq!(routes[0].last(), Some(&Point::new(310.0, 120.0)));
        assert!(routes[0].contains(&Point::new(110.0, 2.0)), "{routes:?}");
        assert!(picked_routes(&project, &panel, Some(1)).is_empty());
        assert!(picked_routes(&project, &panel, None).is_empty());
        // 3.5 mm across: 12.25 of 240 mm².
        assert_eq!(
            duct_fill_note(&project, &Default::default(), &panel, 2),
            "  ·  1 wire(s), 5% full"
        );
        if let Some(wc_core::project::Wire { spec, .. }) = project.pages[0].wires.first_mut() {
            spec.section = Some("16 mm²".into());
        }
        // 7.2 mm across: 51.84 of 240 mm².
        assert_eq!(
            duct_fill_note(&project, &Default::default(), &panel, 2),
            "  ·  1 wire(s), 22% full"
        );
        if let Some(wc_core::project::Wire { spec, .. }) = project.pages[0].wires.first_mut() {
            spec.section = Some("95 mm²".into());
        }
        assert_eq!(
            duct_fill_note(&project, &Default::default(), &panel, 2),
            "  ·  1 wire(s), 112% full, more than 70% (taken as 60 mm deep)"
        );
        // As a core of a cable 10 mm across, from the cable's part: 100 of 240 mm².
        let cable = tag("-W1");
        if let Some(w) = project.pages[0].wires.first_mut() {
            w.cable = Some(wc_core::project::CableCore {
                cable: cable.clone(),
                core: "1".into(),
            });
        }
        project.devices.entry(cable).or_default().part = Some("lapp.cable".into());
        let mut part = wc_core::Part {
            id: "lapp.cable".into(),
            ..Default::default()
        };
        part.properties.insert("Outer diameter".into(), "10 mm".into());
        let parts = std::collections::BTreeMap::from([(part.id.clone(), part)]);
        assert_eq!(
            duct_fill_note(&project, &parts, &panel, 2),
            "  ·  1 wire(s), 1 cable(s) by outer diameter, 42% full"
        );
    }

    /// With nothing picked the line at the bottom says how much heat the plate gives off, and
    /// how warm its enclosure gets.
    #[test]
    fn the_plate_line_says_its_power_loss_and_enclosure_rise() {
        let tag = |t: &str| wc_core::DeviceTag::parse(t).unwrap_or_default();
        let mut project = wc_core::Project::new("x");
        let mut panel = wc_core::panel::Panel::new("panel1", "Main", 600.0, 400.0);
        for (n, t) in ["-T1", "-K1", "-K2"].into_iter().enumerate() {
            let placed = panel.place_device(
                tag(t),
                Point::new(100.0 * n as f64, 100.0),
                (40.0, 80.0),
                wc_core::geom::Rotation::R0,
            );
            assert!(placed.is_ok(), "{placed:?}");
        }
        let symbols = std::collections::BTreeMap::new();
        let mut parts = std::collections::BTreeMap::new();
        // No device says its power loss yet: nothing to tell.
        assert_eq!(heat_note(&project, &symbols, &parts, &panel), "");
        let mut psu = wc_core::Part {
            id: "acme.psu".into(),
            ..Default::default()
        };
        psu.properties.insert("Power loss".into(), "18.5 W".into());
        parts.insert(psu.id.clone(), psu);
        project.devices.entry(tag("-T1")).or_default().part = Some("acme.psu".into());
        assert_eq!(
            heat_note(&project, &symbols, &parts, &panel),
            "18.5 W power loss (2 without one)"
        );
        // 600 x 800 x 250 mm: 1.434 m², 18.5 / (5.5 x 1.434) = 2.3 K.
        panel.enclosure = Some(wc_core::panel::Enclosure {
            width: 600.0,
            height: 800.0,
            depth: 250.0,
        });
        assert_eq!(
            heat_note(&project, &symbols, &parts, &panel),
            "18.5 W power loss (2 without one)  ·  +2.3 K inside its 600 x 800 x 250 mm enclosure"
        );
        // 100 x 100 x 100 mm: 0.05 m², 67.3 K; a fan carries off 18.5 - 5.5 W: 2.015 m³/h, shown 2.1.
        let mut small = panel.clone();
        small.enclosure = wc_core::panel::Enclosure::new(100.0, 100.0, 100.0).ok();
        assert_eq!(
            heat_note(&project, &symbols, &parts, &small),
            "18.5 W power loss (2 without one)  ·  +67.3 K inside its 100 x 100 x 100 mm enclosure, over 20 K: fan 2.1 m³/h"
        );
        // The panel view paints it on its own line when nothing is picked.
        let (_tmp, mut open) = crate::state::tests::project();
        open.parts = parts;
        open.project.devices = project.devices.clone();
        open.project.panels.push(panel);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        let h = Harness::new();
        let painted = |ran: &harness::Ran| -> Vec<String> {
            ran.out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect()
        };
        h.frame(&mut open, &mut ed, Vec::new());
        let texts = painted(&h.frame(&mut open, &mut ed, Vec::new()));
        assert!(
            texts
                .iter()
                .any(|t| t == "18.5 W power loss (2 without one)  ·  +2.3 K inside its 600 x 800 x 250 mm enclosure"),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.starts_with("3 device(s) on the plate  ·  ")),
            "{texts:?}"
        );
        // A picked device shows its own line instead.
        ed.panel_pick = Some(0);
        let texts = painted(&h.frame(&mut open, &mut ed, Vec::new()));
        assert!(!texts.iter().any(|t| t.contains("W power loss")), "{texts:?}");
    }

    /// Each duct with wires along it says how full it is; one fuller than the limit says so in
    /// the error colour. The figure follows an edit of the wires and of the duct.
    #[test]
    fn ducts_show_how_full_they_are() {
        use wc_core::project::{Endpoint, PlacedSymbol, Wire};
        let (_tmp, mut open) = crate::state::tests::project();
        let tag = |t: &str| wc_core::DeviceTag::parse(t).unwrap_or_default();
        let Some(page) = open.project.pages.last_mut() else {
            unreachable!("the project has a page")
        };
        for (id, t) in [("s1", "-K1"), ("s2", "-K2")] {
            page.symbols.push(PlacedSymbol {
                id: id.into(),
                symbol: "wc.coil".into(),
                at: Point::default(),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag(t)),
            });
        }
        page.wires.push(Wire {
            id: "w1".into(),
            from: Endpoint::Pin {
                item: "s1".into(),
                pin: "A1".into(),
            },
            to: Endpoint::Pin {
                item: "s2".into(),
                pin: "A1".into(),
            },
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: wc_core::WireSpec {
                section: Some("95 mm²".into()),
                ..Default::default()
            },
        });
        let device = |t: &str, x: f64| PanelItem::Device {
            tag: tag(t),
            at: Point::new(x, 100.0),
            width: 20.0,
            height: 40.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let mut panel = wc_core::panel::Panel::new("panel1", "Main", 400.0, 300.0);
        // Ducts 5 mm deep: one 40 mm across holds 200 mm², and the 95 mm² wire takes 269 (134 %).
        panel.items = vec![
            device("-K1", 100.0),
            device("-K2", 300.0),
            PanelItem::Duct {
                min: Point::new(0.0, 0.0),
                max: Point::new(400.0, 40.0),
            },
        ];
        open.project.panels.push(panel);
        open.project.meta.duct_depth = Some(5.0);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        let h = Harness::new();
        let error = crate::theme::Theme::of(&h.ctx).error;
        let label_colour = |ran: &harness::Ran, label: &str| {
            ran.out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.fallback_color),
                _ => None,
            })
        };
        h.frame(&mut open, &mut ed, Vec::new());
        let ran = h.frame(&mut open, &mut ed, Vec::new());
        let tinted = |ran: &harness::Ran| {
            ran.out
                .shapes
                .iter()
                .any(|c| matches!(&c.shape, egui::Shape::Rect(r) if r.fill == error.gamma_multiply(0.25)))
        };
        assert_eq!(label_colour(&ran, "134%"), Some(error), "over the limit");
        assert!(tinted(&ran), "the duct is tinted");
        // A thinner wire, once the edit is noted: 16 mm² takes 51.84 of 200 (26 %).
        if let Some(w) = open.project.pages.last_mut().and_then(|p| p.wires.first_mut()) {
            w.spec.section = Some("16 mm²".into());
        }
        open.touch();
        let ran = h.frame(&mut open, &mut ed, Vec::new());
        let colour = label_colour(&ran, "26%");
        assert!(colour.is_some_and(|c| c != error), "{colour:?}");
        assert!(!tinted(&ran), "no tint below the limit");
        // A wider duct: 80 x 5 mm, 400 mm², 13 %.
        if let Some(PanelItem::Duct { max, .. }) = open.project.panels[0].items.last_mut() {
            max.y = 80.0;
        }
        let ran = h.frame(&mut open, &mut ed, Vec::new());
        assert!(label_colour(&ran, "13%").is_some());
    }

    /// A picked device's wires are painted along their routes; nothing is painted for them
    /// once the pick is gone.
    #[test]
    fn a_picked_device_s_wire_routes_are_painted() {
        use wc_core::project::{Endpoint, PlacedSymbol, Wire};
        let (_tmp, mut open) = crate::state::tests::project();
        let tag = |t: &str| wc_core::DeviceTag::parse(t).unwrap_or_default();
        let Some(page) = open.project.pages.last_mut() else {
            unreachable!("the project has a page")
        };
        for (id, t) in [("s1", "-K1"), ("s2", "-K2")] {
            page.symbols.push(PlacedSymbol {
                id: id.into(),
                symbol: "wc.coil".into(),
                at: Point::default(),
                rotation: Default::default(),
                mirror: false,
                tag: Some(tag(t)),
            });
        }
        let pin = |item: &str| Endpoint::Pin {
            item: item.into(),
            pin: "A1".into(),
        };
        page.wires.push(Wire {
            id: "w1".into(),
            from: pin("s1"),
            to: pin("s2"),
            via: vec![],
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        });
        let device = |t: &str, x: f64| PanelItem::Device {
            tag: tag(t),
            at: Point::new(x, 100.0),
            width: 20.0,
            height: 40.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let mut panel = wc_core::panel::Panel::new("panel1", "Main", 400.0, 300.0);
        panel.items = vec![
            device("-K1", 100.0),
            device("-K2", 300.0),
            PanelItem::Duct {
                min: Point::new(0.0, 0.0),
                max: Point::new(400.0, 40.0),
            },
        ];
        open.project.panels.push(panel);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        let h = Harness::new();
        let accent = crate::theme::Theme::of(&h.ctx).accent;
        let routes = |ran: &harness::Ran| {
            ran.out
                .shapes
                .iter()
                .filter(|c| match &c.shape {
                    egui::Shape::Path(path) => {
                        path.stroke.width == 1.5 && path.stroke.color == egui::epaint::ColorMode::Solid(accent)
                    }
                    _ => false,
                })
                .count()
        };
        ed.panel_pick = Some(0);
        h.frame(&mut open, &mut ed, Vec::new());
        let ran = h.frame(&mut open, &mut ed, Vec::new());
        assert_eq!(routes(&ran), 1, "one wire from -K1");
        ed.panel_pick = None;
        let ran = h.frame(&mut open, &mut ed, Vec::new());
        assert_eq!(routes(&ran), 0);
    }

    #[test]
    fn arrow_keys_in_the_panel_view_move_the_picked_device() {
        let (_tmp, mut open) = crate::state::tests::project();
        open.project.panels.push(wc_core::panel::Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
                at: Point::new(100.0, 100.0),
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.panel_pick = Some(0);
        let h = Harness::new().screen(None).margin().snap(2.5);
        let steps = open.undo_steps();
        let ran = h.frame(
            &mut open,
            &mut ed,
            vec![
                key(egui::Key::ArrowRight),
                key(egui::Key::ArrowRight),
                key(egui::Key::ArrowUp),
            ],
        );
        // The keys are used up: nothing after the panel view sees them.
        assert_eq!(ran.left, 0);
        assert_eq!(device_pos(&open, 0), Point::new(105.0, 97.5));
        // One undo step a press.
        assert_eq!(open.undo_steps(), steps + 3);
        for _ in 0..3 {
            assert!(open.undo());
        }
        assert_eq!(device_pos(&open, 0), Point::new(100.0, 100.0));
    }

    #[test]
    fn arrow_keys_in_one_frame_move_the_device_in_the_order_pressed() {
        let (_tmp, mut open) = crate::state::tests::project();
        open.project.panels.push(wc_core::panel::Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
                at: Point::new(0.0, 0.0),
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.panel_pick = Some(0);
        let h = Harness::new().screen(None).margin();
        let steps = open.undo_steps();
        h.frame(
            &mut open,
            &mut ed,
            vec![key(egui::Key::ArrowRight), key(egui::Key::ArrowLeft)],
        );
        // Right moves it off the edge, then Left brings it back: two undo steps.
        assert_eq!(device_pos(&open, 0), Point::new(0.0, 0.0));
        assert_eq!(open.undo_steps(), steps + 2);
    }

    #[test]
    fn arrow_keys_leave_the_picked_device_alone_while_a_dialog_is_open() {
        let (_tmp, mut open) = crate::state::tests::project();
        open.project.panels.push(wc_core::panel::Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
                at: Point::new(100.0, 100.0),
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.panel_pick = Some(0);
        // A dialog is open: keyboard edits are not allowed.
        let h = Harness::new().screen(None).margin().keyboard_edits(false);
        let steps = open.undo_steps();
        let ran = h.frame(&mut open, &mut ed, vec![key(egui::Key::ArrowRight)]);
        // The key is not used up, and the device and the undo history stay as they were.
        assert_eq!(ran.left, 1);
        assert_eq!(device_pos(&open, 0), Point::new(100.0, 100.0));
        assert_eq!(open.undo_steps(), steps);
    }

    #[test]
    fn picks_a_turned_device_by_its_turned_outline() {
        let items = vec![PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-G1").unwrap_or_default(),
            at: Point::new(0.0, 0.0),
            width: 10.0,
            height: 40.0,
            rotation: wc_core::geom::Rotation::R90,
        }];
        // Turned, it covers 40 x 10 mm.
        assert_eq!(device_at(&items, Point::new(30.0, 5.0)), Some(0));
        assert_eq!(device_at(&items, Point::new(5.0, 30.0)), None);
    }

    #[test]
    fn escape_during_a_device_drag_puts_the_device_back() {
        let (_tmp, mut open) = crate::state::tests::project();
        let mut panel = wc_core::panel::Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: Vec::new(),
        };
        let start = Point::new(100.0, 100.0);
        panel.items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: start,
            width: 40.0,
            height: 60.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        open.project.panels.push(panel);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.view.fit = true;
        let h = Harness::new().screen(Some(Vec2::new(1000.0, 700.0))).margin().snap(1.0);
        // Lay the view out, then find where the device's middle is on screen.
        h.frame_at(&mut open, &mut ed, Some(0.5), vec![]);
        let a = h.to_screen(&ed, Point::new(120.0, 130.0));
        let steps_before = open.undo_steps();
        h.frame_at(&mut open, &mut ed, Some(1.0), vec![egui::Event::PointerMoved(a)]);
        h.frame_at(&mut open, &mut ed, Some(1.01), vec![primary(a, true)]);
        for (k, t) in [(1.0, 1.05), (2.0, 1.1), (3.0, 1.15)] {
            let to = h.to_screen(&ed, Point::new(120.0 + 10.0 * k, 130.0));
            h.frame_at(&mut open, &mut ed, Some(t), vec![egui::Event::PointerMoved(to)]);
        }
        assert_ne!(device_pos(&open, 0), start, "the drag moves the device");
        assert_eq!(open.undo_steps(), steps_before + 1);

        h.frame_at(&mut open, &mut ed, Some(1.2), vec![key(egui::Key::Escape)]);
        assert_eq!(device_pos(&open, 0), start, "Escape puts the device back");
        assert_eq!(open.undo_steps(), steps_before, "and drops the drag's undo step");
        assert!(ed.panel_drag.is_none());

        // Moving on and letting go changes nothing.
        let far = h.to_screen(&ed, Point::new(200.0, 160.0));
        h.frame_at(&mut open, &mut ed, Some(1.25), vec![egui::Event::PointerMoved(far)]);
        h.frame_at(&mut open, &mut ed, Some(1.3), vec![primary(far, false)]);
        h.frame_at(&mut open, &mut ed, Some(1.35), vec![]);
        assert_eq!(device_pos(&open, 0), start);
        assert_eq!(open.undo_steps(), steps_before);
    }

    /// Dragged away and back to its start with the button held, then a file-only edit (a
    /// translation, as the assistant's `translations` tool sets one) makes an undo step whose
    /// project is the start too: Escape keeps that step and drops nothing.
    #[test]
    fn escape_keeps_an_undo_step_made_after_the_drags_own() {
        let (_tmp, mut open) = crate::state::tests::project();
        let start = Point::new(100.0, 100.0);
        open.project.panels.push(wc_core::panel::Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
                at: start,
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.view.fit = true;
        let h = Harness::new().screen(Some(Vec2::new(1000.0, 700.0))).margin().snap(1.0);
        h.frame_at(&mut open, &mut ed, Some(0.5), vec![]);
        let a = h.to_screen(&ed, Point::new(120.0, 130.0));
        let steps_before = open.undo_steps();
        h.frame_at(&mut open, &mut ed, Some(1.0), vec![egui::Event::PointerMoved(a)]);
        h.frame_at(&mut open, &mut ed, Some(1.01), vec![primary(a, true)]);
        for (k, t) in [(1.0, 1.05), (2.0, 1.1), (3.0, 1.15), (0.0, 1.2)] {
            let to = h.to_screen(&ed, Point::new(120.0 + 10.0 * k, 130.0));
            h.frame_at(&mut open, &mut ed, Some(t), vec![egui::Event::PointerMoved(to)]);
        }
        assert_eq!(device_pos(&open, 0), start, "dragged back to its start");
        assert_eq!(open.undo_steps(), steps_before + 1);

        let file = open.dir.join(wc_core::translate::TRANSLATIONS_FILE);
        let set = open.translations_change(|dir| wc_core::translate::set_translation(dir, "Motor", "nb", "Motor"));
        assert!(matches!(set, Ok(true)), "{set:?}");
        assert_eq!(open.undo_steps(), steps_before + 2, "the translation is an undo step");
        assert_eq!(open.before_last_change(), Some(&open.project));

        h.frame_at(&mut open, &mut ed, Some(1.25), vec![key(egui::Key::Escape)]);
        assert!(ed.panel_drag.is_none());
        assert_eq!(device_pos(&open, 0), start);
        assert_eq!(open.undo_steps(), steps_before + 2, "Escape drops no step");
        assert!(file.exists());
        // Undo takes back the translation, not the drag.
        assert!(open.undo());
        assert!(!file.exists(), "Undo takes the translation back");
        assert_eq!(open.undo_steps(), steps_before + 1);
    }

    #[test]
    fn picks_a_device_before_the_rail_and_the_rail_before_the_duct() {
        let items = vec![
            PanelItem::Duct {
                min: Point::new(0.0, 0.0),
                max: Point::new(200.0, 60.0),
            },
            PanelItem::Rail {
                at: Point::new(0.0, 50.0),
                length: 100.0,
            },
            PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
                at: Point::new(10.0, 20.0),
                width: 18.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            },
        ];
        assert_eq!(item_at(&items, Point::new(15.0, 50.0)), Some(2));
        // The rail is 35 mm tall about its centre line and lies over the duct.
        assert_eq!(item_at(&items, Point::new(60.0, 40.0)), Some(1));
        assert_eq!(item_at(&items, Point::new(60.0, 66.0)), Some(1));
        assert_eq!(item_at(&items, Point::new(150.0, 30.0)), Some(0));
        assert_eq!(item_at(&items, Point::new(150.0, 90.0)), None);
    }

    /// Drags from `from` to `to` (plate millimetres) with the primary button, a frame per step.
    fn drag_on_plate(o: &mut Open, ed: &mut Editor, from: Point, to: Point) {
        let h = Harness::new();
        h.frame(o, ed, Vec::new());
        let (a, b) = (h.to_screen(ed, from), h.to_screen(ed, to));
        h.frame(o, ed, vec![egui::Event::PointerMoved(a), primary(a, true)]);
        for k in 1..=4 {
            let q = a + (b - a) * (k as f32 / 4.0);
            h.frame(o, ed, vec![egui::Event::PointerMoved(q)]);
        }
        h.frame(o, ed, vec![primary(b, false)]);
        h.frame(o, ed, Vec::new());
    }

    fn plate_with_rail_and_duct() -> (tempfile::TempDir, Open, Editor) {
        let (tmp, mut o) = crate::state::tests::project();
        let mut panel = wc_core::panel::Panel::new("pn1", "Main", 600.0, 400.0);
        panel.items = vec![
            PanelItem::Duct {
                min: Point::new(0.0, 300.0),
                max: Point::new(600.0, 360.0),
            },
            PanelItem::Rail {
                at: Point::new(100.0, 100.0),
                length: 200.0,
            },
        ];
        o.project.panels.push(panel);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.view.fit = true;
        (tmp, o, ed)
    }

    /// A rail dragged moves whole, snapped, as one undo step (#813).
    #[test]
    fn dragging_a_rail_moves_it_in_one_undo_step() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        let mark = o.undo_mark();
        drag_on_plate(&mut o, &mut ed, Point::new(150.0, 100.0), Point::new(200.0, 160.0));
        assert_eq!(ed.panel_pick, Some(1));
        assert_eq!(
            o.project.panels[0].items[1],
            PanelItem::Rail {
                at: Point::new(150.0, 160.0),
                length: 200.0,
            }
        );
        assert!(o.undo());
        assert_eq!(o.undo_mark(), mark);
        assert_eq!(o.project.panels[0].items[1].anchor(), Point::new(100.0, 100.0));
    }

    /// A duct dragged past the plate's edge stops on the plate (#813).
    #[test]
    fn dragging_a_duct_keeps_it_on_the_plate() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        drag_on_plate(&mut o, &mut ed, Point::new(500.0, 330.0), Point::new(450.0, 390.0));
        assert_eq!(ed.panel_pick, Some(0));
        assert_eq!(
            o.project.panels[0].items[0].bounds(),
            (Point::new(0.0, 340.0), Point::new(600.0, 400.0))
        );
    }

    /// A rail's right end dragged changes its length, snapped, as one undo step, and stops
    /// at the plate's edge (#983).
    #[test]
    fn dragging_a_rails_right_end_changes_its_length_in_one_undo_step() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        let mark = o.undo_mark();
        drag_on_plate(&mut o, &mut ed, Point::new(300.0, 101.0), Point::new(452.0, 131.0));
        assert_eq!(ed.panel_pick, Some(1));
        let rail = |o: &Open| o.project.panels[0].items[1].clone();
        assert_eq!(
            rail(&o),
            PanelItem::Rail {
                at: Point::new(100.0, 100.0),
                length: 350.0,
            }
        );
        drag_on_plate(&mut o, &mut ed, Point::new(450.0, 100.0), Point::new(700.0, 100.0));
        assert_eq!(rail(&o).bounds().1.x, 600.0, "kept on the plate");
        assert!(o.undo());
        assert!(o.undo());
        assert_eq!(o.undo_mark(), mark);
        assert_eq!(rail(&o).bounds().1.x, 300.0);
    }

    /// A rail's right end dragged in past a device on it stops at the device (#983).
    #[test]
    fn a_rail_is_not_shortened_past_the_device_on_it() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        o.project.panels[0].items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(160.0, 55.0),
            width: 50.0,
            height: 90.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        drag_on_plate(&mut o, &mut ed, Point::new(300.0, 100.0), Point::new(120.0, 100.0));
        assert_eq!(o.project.panels[0].items[1].bounds().1.x, 210.0);
        assert_eq!(o.project.panels[0].items[2].anchor(), Point::new(160.0, 55.0));
    }

    /// A picked rail drawn right to left has its handle on its real right end, and dragging
    /// that in stops at the device on it (#1746).
    #[test]
    fn a_rail_drawn_right_to_left_resizes_by_its_right_end() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        o.project.panels[0].items[1] = PanelItem::Rail {
            at: Point::new(300.0, 100.0),
            length: -200.0,
        };
        o.project.panels[0].items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(160.0, 55.0),
            width: 50.0,
            height: 90.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        ed.panel_pick = Some(1);
        drag_on_plate(&mut o, &mut ed, Point::new(300.0, 100.0), Point::new(120.0, 100.0));
        assert_eq!(
            o.project.panels[0].items[1],
            PanelItem::Rail {
                at: Point::new(100.0, 100.0),
                length: 110.0,
            }
        );
        assert_eq!(o.project.panels[0].items[2].anchor(), Point::new(160.0, 55.0));
    }

    /// A rail with a device at its right end, picked: `(tmp, open, editor)`.
    fn rail_with_device_at_its_end() -> (tempfile::TempDir, Open, Editor) {
        let (tmp, mut o, mut ed) = plate_with_rail_and_duct();
        o.project.panels[0].items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(270.0, 55.0),
            width: 30.0,
            height: 90.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        ed.panel_pick = Some(1);
        (tmp, o, ed)
    }

    /// With the rail picked, a press on a device at its right end but outside the drawn
    /// handle moves the device, not the rail's end (#983).
    #[test]
    fn a_press_on_a_device_beside_the_handle_moves_the_device() {
        let (_tmp, mut o, mut ed) = rail_with_device_at_its_end();
        drag_on_plate(&mut o, &mut ed, Point::new(295.0, 80.0), Point::new(255.0, 30.0));
        assert_eq!(ed.panel_pick, Some(2));
        assert_ne!(
            o.project.panels[0].items[2].anchor(),
            Point::new(270.0, 55.0),
            "the device moved"
        );
        assert_eq!(
            o.project.panels[0].items[1].bounds().1.x,
            300.0,
            "the rail's length is unchanged"
        );
    }

    /// With the rail picked, a press inside the drawn handle resizes the rail even with a
    /// device over its end; it stops no shorter than the device (#983).
    #[test]
    fn a_press_inside_the_handle_resizes_the_rail() {
        let (_tmp, mut o, mut ed) = rail_with_device_at_its_end();
        drag_on_plate(&mut o, &mut ed, Point::new(299.0, 101.0), Point::new(400.0, 101.0));
        assert_eq!(ed.panel_pick, Some(1));
        assert_eq!(o.project.panels[0].items[1].bounds().1.x, 400.0);
        assert_eq!(
            o.project.panels[0].items[2].anchor(),
            Point::new(270.0, 55.0),
            "the device stays"
        );
    }

    /// A duct's bottom-right corner dragged resizes it, its top-left corner staying (#983).
    #[test]
    fn dragging_a_ducts_corner_resizes_it() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        drag_on_plate(&mut o, &mut ed, Point::new(598.0, 358.0), Point::new(500.0, 380.0));
        assert_eq!(ed.panel_pick, Some(0));
        assert_eq!(
            o.project.panels[0].items[0].bounds(),
            (Point::new(0.0, 300.0), Point::new(500.0, 380.0))
        );
    }

    /// The picked rail's handle is painted after the devices, so a device over the rail's
    /// right end does not hide it (#983).
    #[test]
    fn the_resize_handle_is_painted_over_a_device_at_the_rails_end() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        o.project.panels[0].items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(280.0, 55.0),
            width: 50.0,
            height: 90.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        ed.panel_pick = Some(1);
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let out = h.frame(&mut o, &mut ed, Vec::new()).out;
        let at = |want: Rect| {
            out.shapes.iter().position(|c| {
                matches!(&c.shape, egui::Shape::Rect(r) if (r.rect.min - want.min).length() < 0.01
                    && (r.rect.max - want.max).length() < 0.01)
            })
        };
        let handle = Rect::from_center_size(h.to_screen(&ed, Point::new(300.0, 100.0)), Vec2::splat(HANDLE));
        let device = Rect::from_two_pos(
            h.to_screen(&ed, Point::new(280.0, 55.0)),
            h.to_screen(&ed, Point::new(330.0, 145.0)),
        );
        let (Some(handle), Some(device)) = (at(handle), at(device)) else {
            unreachable!("the handle and the device are painted")
        };
        assert!(
            handle > device,
            "the handle ({handle}) comes after the device ({device})"
        );
    }

    /// A duct with corners that are not whole millimetres, dragged and then Escape: it is
    /// exactly as it was, and the drag leaves no undo step.
    #[test]
    fn escape_puts_a_duct_with_decimal_corners_back_exactly() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        let duct = PanelItem::Duct {
            min: Point::new(0.0, 300.0),
            max: Point::new(60.1, 360.3),
        };
        o.project.panels[0].items[0] = duct.clone();
        let steps = o.undo_steps();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let (a, b) = (
            h.to_screen(&ed, Point::new(30.0, 330.0)),
            h.to_screen(&ed, Point::new(130.0, 330.0)),
        );
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(a), primary(a, true)]);
        for k in 1..=4 {
            let q = a + (b - a) * (k as f32 / 4.0);
            h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(q)]);
        }
        assert_eq!(
            o.project.panels[0].items[0].anchor(),
            Point::new(100.0, 300.0),
            "dragged"
        );
        assert_eq!(o.undo_steps(), steps + 1);
        h.frame(&mut o, &mut ed, vec![key(egui::Key::Escape)]);
        h.frame(&mut o, &mut ed, vec![primary(b, false)]);
        h.frame(&mut o, &mut ed, Vec::new());
        assert_eq!(o.project.panels[0].items[0], duct, "back exactly as it was");
        assert_eq!(o.undo_steps(), steps, "and no undo step is left");
    }

    /// Item `i` dragged from `from` towards `to`; halfway, a translation (as the assistant's
    /// `translations` tool sets one) makes an undo step. The drag ends there: the rest of it
    /// moves nothing, so it never lands in the translation's step, and each Undo takes back
    /// one change.
    fn drag_ends_when_another_step_comes(mut o: Open, mut ed: Editor, i: usize, from: Point, to: Point) {
        let before = o.project.panels[0].items[i].clone();
        let steps = o.undo_steps();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let (a, b) = (h.to_screen(&ed, from), h.to_screen(&ed, to));
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(a), primary(a, true)]);
        for k in 1..=2 {
            let q = a + (b - a) * (k as f32 / 4.0);
            h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(q)]);
        }
        let halfway = o.project.panels[0].items[i].clone();
        assert_ne!(halfway, before, "the drag moves it");
        assert_eq!(o.undo_steps(), steps + 1);

        let file = o.dir.join(wc_core::translate::TRANSLATIONS_FILE);
        let set = o.translations_change(|dir| wc_core::translate::set_translation(dir, "Motor", "nb", "Motor"));
        assert!(matches!(set, Ok(true)), "{set:?}");
        assert_eq!(o.undo_steps(), steps + 2);

        for k in 3..=4 {
            let q = a + (b - a) * (k as f32 / 4.0);
            h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(q)]);
        }
        h.frame(&mut o, &mut ed, vec![primary(b, false)]);
        h.frame(&mut o, &mut ed, Vec::new());
        assert!(ed.panel_drag.is_none());
        assert_eq!(o.project.panels[0].items[i], halfway, "the drag stopped where it was");
        assert_eq!(o.undo_steps(), steps + 2);

        assert!(o.undo());
        assert!(!file.exists(), "Undo takes the translation back");
        assert_eq!(o.project.panels[0].items[i], halfway, "and only the translation");
        assert!(o.undo());
        assert_eq!(
            o.project.panels[0].items[i], before,
            "the next Undo takes the drag back"
        );
    }

    #[test]
    fn a_rail_drag_ends_when_another_undo_step_comes() {
        let (_tmp, o, ed) = plate_with_rail_and_duct();
        drag_ends_when_another_step_comes(o, ed, 1, Point::new(150.0, 100.0), Point::new(150.0, 200.0));
    }

    #[test]
    fn a_device_drag_ends_when_another_undo_step_comes() {
        let (_tmp, mut o, ed) = plate_with_rail_and_duct();
        o.project.panels[0].items.push(PanelItem::Device {
            tag: wc_core::DeviceTag::parse("-K1").unwrap_or_default(),
            at: Point::new(400.0, 150.0),
            width: 40.0,
            height: 60.0,
            rotation: wc_core::geom::Rotation::R0,
        });
        drag_ends_when_another_step_comes(o, ed, 2, Point::new(420.0, 180.0), Point::new(520.0, 180.0));
    }

    /// The secondary button pressed or let go at `pos`.
    fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Where the frame painted the text `label`, the topmost one first.
    fn painted(ran: &harness::Ran, label: &str) -> Option<egui::Pos2> {
        ran.out.shapes.iter().rev().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }

    /// A right-click on a rail picks it and opens a menu with Delete (no Rotate: a rail does not
    /// turn); Delete there leaves the command for the app to run, as the toolbar does (#1131).
    #[test]
    fn right_click_on_a_rail_picks_it_and_offers_delete() {
        let (_tmp, mut o, mut ed) = plate_with_rail_and_duct();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let at = h.to_screen(&ed, Point::new(150.0, 100.0));
        h.frame(
            &mut o,
            &mut ed,
            vec![egui::Event::PointerMoved(at), secondary(at, true)],
        );
        h.frame(&mut o, &mut ed, vec![secondary(at, false)]);
        assert_eq!(ed.panel_pick, Some(1), "the rail is picked");
        let ran = h.frame(&mut o, &mut ed, Vec::new());
        assert!(painted(&ran, "Rotate").is_none(), "a rail does not turn");
        let Some(delete) = painted(&ran, "Delete") else {
            unreachable!("the menu offers Delete")
        };
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(delete)]);
        h.frame(&mut o, &mut ed, vec![primary(delete, true)]);
        h.frame(&mut o, &mut ed, vec![primary(delete, false)]);
        assert_eq!(ed.menu_action, Some(crate::actions::Action::Delete));
        assert_eq!(o.project.panels[0].items.len(), 2, "the app runs it, not the view");
    }

    /// A right-click on a device offers Rotate as well; a right-click drag pans the view and
    /// picks nothing.
    #[test]
    fn right_click_on_a_device_offers_rotate_and_a_right_drag_pans() {
        let (_tmp, mut o, mut ed) = rail_with_device_at_its_end();
        ed.panel_pick = None;
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let Some(PanelItem::Device { at, width, height, .. }) = o.project.panels[0].items.get(2).cloned() else {
            unreachable!("the device is item 2")
        };
        let at = h.to_screen(&ed, Point::new(at.x + width / 2.0, at.y + height / 2.0));
        // Drag first: the view moves and nothing is picked.
        let offset = ed.view.offset;
        h.frame(
            &mut o,
            &mut ed,
            vec![egui::Event::PointerMoved(at), secondary(at, true)],
        );
        for k in 1..=3 {
            h.frame(
                &mut o,
                &mut ed,
                vec![egui::Event::PointerMoved(at + Vec2::new(10.0 * k as f32, 0.0))],
            );
        }
        h.frame(&mut o, &mut ed, vec![secondary(at + Vec2::new(30.0, 0.0), false)]);
        let ran = h.frame(&mut o, &mut ed, Vec::new());
        assert_ne!(ed.view.offset, offset, "the drag pans");
        assert_eq!(ed.panel_pick, None);
        assert!(painted(&ran, "Delete").is_none(), "and opens no menu");
        // Then a right-click on the device where it is now.
        let at = at + (ed.view.offset - offset);
        h.frame(
            &mut o,
            &mut ed,
            vec![egui::Event::PointerMoved(at), secondary(at, true)],
        );
        h.frame(&mut o, &mut ed, vec![secondary(at, false)]);
        assert_eq!(ed.panel_pick, Some(2));
        let ran = h.frame(&mut o, &mut ed, Vec::new());
        assert!(painted(&ran, "Rotate").is_some() && painted(&ran, "Delete").is_some());
    }

    /// The plate with a rail and a duct and two devices away from both, A (item 2) picked.
    fn plate_with_two_devices() -> (tempfile::TempDir, Open, Editor) {
        let (tmp, mut o, mut ed) = plate_with_rail_and_duct();
        for (tag, x) in [("-A1", 100.0), ("-B1", 300.0)] {
            o.project.panels[0].items.push(PanelItem::Device {
                tag: wc_core::DeviceTag::parse(tag).unwrap_or_default(),
                at: Point::new(x, 180.0),
                width: 20.0,
                height: 40.0,
                rotation: wc_core::geom::Rotation::R0,
            });
        }
        ed.panel_pick = Some(2);
        (tmp, o, ed)
    }

    /// View > Pan in the panel view: a primary drag on a device pans the view and neither
    /// picks nor moves the device (#2069).
    #[test]
    fn the_pan_tool_pans_the_panel_view_and_moves_no_device() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        ed.panel_pick = None;
        ed.view_tool = Some(ViewTool::Pan);
        let before = o.project.panels[0].clone();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let offset = ed.view.offset;
        let (a, b) = (
            h.to_screen(&ed, Point::new(110.0, 200.0)),
            h.to_screen(&ed, Point::new(200.0, 260.0)),
        );
        drag_on_plate(&mut o, &mut ed, Point::new(110.0, 200.0), Point::new(200.0, 260.0));
        assert_eq!(o.project.panels[0], before, "nothing on the plate moves");
        assert_eq!(ed.panel_pick, None, "nothing is picked");
        let moved = ed.view.offset - offset;
        assert!((moved - (b - a)).length() < 12.0, "{moved:?} vs {:?}", b - a);
        assert_eq!(ed.view_tool, Some(ViewTool::Pan), "it stays on");
    }

    /// View > Zoom to area in the panel view: the dragged rectangle is zoomed to, the tool
    /// ends, and the device under the drag stays where it is (#2069).
    #[test]
    fn zoom_to_area_zooms_the_panel_view_and_moves_no_device() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        ed.panel_pick = None;
        ed.view_tool = Some(ViewTool::ZoomArea);
        let before = o.project.panels[0].clone();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let zoom = ed.view.zoom;
        drag_on_plate(&mut o, &mut ed, Point::new(90.0, 170.0), Point::new(150.0, 230.0));
        assert_eq!(o.project.panels[0], before, "nothing on the plate moves");
        assert_eq!(ed.panel_pick, None, "nothing is picked");
        assert_eq!(ed.view_tool, None, "one zoom, then the tool ends");
        assert!(ed.view.zoom > zoom * 3.0, "{} from {zoom}", ed.view.zoom);
        // The view's centre shows the rectangle's centre.
        let centre = (ed.view.size / 2.0 - ed.view.offset) / ed.view.zoom;
        assert!((centre - Vec2::new(120.0, 200.0)).length() < 2.0, "{centre:?}");
    }

    /// With snap off the arrow keys still move the picked device by the snap step, as on a
    /// schematic page (#2069).
    #[test]
    fn arrow_keys_with_snap_off_move_by_the_snap_step() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        ed.nudge_step = 2.5;
        // Snap off: the view gets no snap step.
        let h = Harness::new().snap(0.0);
        h.frame(&mut o, &mut ed, Vec::new());
        let at = device_pos(&o, 2);
        h.frame(&mut o, &mut ed, vec![key(egui::Key::ArrowRight)]);
        assert_eq!(device_pos(&o, 2), Point::new(at.x + 2.5, at.y));
    }

    /// View > Line weights off draws the plate's device outlines thin too (#2069).
    #[test]
    fn line_weights_off_draws_the_device_outlines_thin() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        ed.panel_pick = None;
        let h = Harness::new();
        let widths = |o: &mut Open, ed: &mut Editor| {
            let ran = h.frame(o, ed, Vec::new());
            ran.out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Rect(r) if r.stroke.width > 0.0 => Some(r.stroke.width),
                    egui::Shape::LineSegment { stroke, .. } => Some(stroke.width),
                    egui::Shape::Path(p) => Some(p.stroke.width),
                    _ => None,
                })
                .collect::<Vec<f32>>()
        };
        widths(&mut o, &mut ed);
        let shown = widths(&mut o, &mut ed);
        assert!(shown.iter().any(|w| *w > crate::canvas::THIN_LINE_PX), "{shown:?}");
        ed.line_weights = false;
        let thin = widths(&mut o, &mut ed);
        assert!(!thin.is_empty());
        assert!(thin.iter().all(|w| *w <= crate::canvas::THIN_LINE_PX), "{thin:?}");
    }

    /// A right-click on B and an arrow key in the same frame move B, not A that was picked.
    #[test]
    fn an_arrow_key_with_a_right_click_moves_the_device_right_clicked() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let b = h.to_screen(&ed, Point::new(310.0, 200.0));
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(b), secondary(b, true)]);
        h.frame(&mut o, &mut ed, vec![secondary(b, false), key(egui::Key::ArrowRight)]);
        assert_eq!(ed.panel_pick, Some(3));
        assert_eq!(device_pos(&o, 2), Point::new(100.0, 180.0), "A stays");
        assert_eq!(device_pos(&o, 3), Point::new(305.0, 180.0), "B moves");
    }

    /// A right-click during a left-button drag leaves the dragged device picked, and the drag
    /// still moves it.
    #[test]
    fn a_right_click_during_a_drag_keeps_the_dragged_device_picked() {
        let (_tmp, mut o, mut ed) = plate_with_two_devices();
        let h = Harness::new();
        h.frame(&mut o, &mut ed, Vec::new());
        let a = h.to_screen(&ed, Point::new(110.0, 200.0));
        let b = h.to_screen(&ed, Point::new(310.0, 200.0));
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(a), primary(a, true)]);
        for k in 1..=3 {
            h.frame(
                &mut o,
                &mut ed,
                vec![egui::Event::PointerMoved(a + Vec2::new(0.0, 10.0 * k as f32))],
            );
        }
        assert!(ed.panel_drag.is_some(), "the drag is on");
        h.frame(&mut o, &mut ed, vec![egui::Event::PointerMoved(b), secondary(b, true)]);
        h.frame(&mut o, &mut ed, vec![secondary(b, false)]);
        assert_eq!(ed.panel_pick, Some(2), "A stays picked");
        h.frame(&mut o, &mut ed, vec![primary(b, false)]);
        assert_eq!(device_pos(&o, 3), Point::new(300.0, 180.0), "B is not moved");
        assert_ne!(device_pos(&o, 2), Point::new(100.0, 180.0), "the drag moved A");
    }
}
