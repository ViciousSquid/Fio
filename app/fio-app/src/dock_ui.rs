//! Draws the dock model (`fio_app::docks`) as the Python editor's
//! `QMainWindow` docks behave (`editor/ui.py`, `dock_floating.py`,
//! `hierarchy_dock.py`):
//!
//! * every dock has a title bar (the Scene dock's is its 28 px header with
//!   the fold arrow); docks sharing an area are tabs in it (tabs north);
//! * dragging a docked dock's title (or tab) floats it; a floating dock
//!   stays where it is let go, unless Shift is held, when it docks into the
//!   area under the pointer (outlined while dragging);
//! * a double click on a title bar floats a docked dock or puts a floating
//!   one back where it was docked; the float and close buttons do the same;
//! * the separators between areas are dragged to resize them;
//! * View shows and hides each dock, P the Properties dock, and
//!   View > Reset Layout restores the default arrangement.
//!
//! Only what the model says is drawn: a dock that is a hidden tab or
//! closed costs nothing (its view is not rendered).

use super::*;
use egui::Align2;
use fio_app::docks::{Area, DockId, Docks, Handle, AREAS, STRIP_W};

/// A dock's title bar (Qt's, at the Fio UI font).
const TITLE_H: f32 = 30.0;
/// The Scene dock's header (`SceneHierarchyDock.STRIP_WIDTH`).
const SCENE_HEADER_H: f32 = STRIP_W;
const BUTTON: f32 = 22.0;
/// A floating window's smallest size.
const MIN_FLOAT: egui::Vec2 = vec2(220.0, 160.0);

/// A dock's title being dragged.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TitleDrag {
    id: DockId,
    /// Pointer minus the window's corner.
    grab: egui::Vec2,
}

/// What the title bar asked for this frame.
enum TitleAct {
    None,
    Select(DockId),
    StartDrag(DockId, egui::Pos2),
    ToggleFloat(DockId),
    /// Expand and Shrink: Navigation's, and a LogicSwap's page's.
    Expand,
    /// Its "?".
    Guide,
    Close(DockId),
    Fold,
}

impl App {
    /// The editor's dock windows in `ui`'s free rect, then the floating
    /// ones over everything.
    pub(super) fn dock_area(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap().shrink(3.0);
        self.ui.dock_full = full;
        self.ui.hovered_view = None;
        self.ui.pointer_world = None;
        if self.playing() {
            // Play takes the whole window (the 3D view), as before docks.
            self.ui.scene_visible = true;
            let Some((game, console)) = self.ui.docks.play_split(full) else {
                self.view3d(ui, full);
                return;
            };
            self.view3d(ui, game);
            let between = Rect::from_min_max(pos2(full.min.x, game.max.y), pos2(full.max.x, console.min.y));
            let resp = ui.interact(between.expand(2.0), sid("play-console-separator"), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                ui.painter().rect_filled(between, 0.0, crate::qt::p().accent.gamma_multiply(0.6));
            }
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
                self.ui.docks.console_frac = ((full.max.y - p.y) / full.height()).clamp(0.1, 0.9);
            }
            self.pinned_console(ui, console);
            return;
        }
        self.ui.scene_visible = self.ui.docks.is_showing(DockId::View3D);
        let held = ui.input(|i| i.pointer.any_down());
        self.nav_size(held);
        let arr = self.ui.docks.arrange(full);
        for area in AREAS {
            if let Some(r) = arr.areas[area as usize] {
                let panes = self.ui.docks.panes(area, r);
                if panes.is_empty() {
                    let tabs = self.ui.docks.tabs(area);
                    self.docked_area(ui, area, r, &tabs);
                }
                for (id, r) in panes {
                    self.docked_area(ui, area, r, &[id]);
                }
            }
        }
        for (h, r) in arr.handles {
            self.separator(ui, h, r, full);
        }
        for (id, r) in self.ui.docks.floating() {
            self.floating_dock(ui.ctx(), id, r);
        }
        self.title_drag(ui.ctx(), full);
        // The page is another one now (a LogicSwap's, or no more).
        if !held && self.wide_page() != self.ui.docks.expanded {
            self.request_redraw();
        }
    }

    /// A panel's own window: its title bar and what it holds.
    pub(crate) fn panel_page(&mut self, ui: &mut egui::Ui, id: DockId) {
        let all = ui.ctx().content_rect();
        ui.painter().rect_filled(all, 0.0, crate::qt::p().window);
        let title = Rect::from_min_size(all.min, vec2(all.width(), TITLE_H));
        let act = self.title_bar(ui, title, &[id], id, true);
        self.apply_title(act, all, ui.ctx());
        self.dock_body(ui, id, Rect::from_min_max(pos2(all.min.x, title.max.y), all.max));
    }

    fn docked_area(&mut self, ui: &mut egui::Ui, area: Area, rect: Rect, tabs: &[DockId]) {
        let q = crate::qt::p();
        let shown = match tabs {
            [one] => *one,
            _ => match self.ui.docks.shown(area) {
                Some(s) => s,
                None => return,
            },
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, q.window);
        if area == Area::Left && self.ui.docks.scene_collapsed {
            // The folded strip: just the arrow that unfolds it.
            let b = Rect::from_min_size(rect.min, vec2(STRIP_W, STRIP_W));
            let resp = ui.interact(b, sid(("scene-fold", 1)), Sense::click());
            if resp.hovered() {
                painter.rect_filled(b, 0.0, q.sub_button_hover);
            }
            arrow(&painter, b.center(), false, q.dim);
            if resp.clicked() {
                self.ui.docks.scene_collapsed = false;
            }
            return;
        }
        let th = if shown == DockId::Scene && tabs.len() == 1 { SCENE_HEADER_H } else { TITLE_H };
        let title = Rect::from_min_size(rect.min, vec2(rect.width(), th));
        let act = self.title_bar(ui, title, tabs, shown, false);
        let body = Rect::from_min_max(pos2(rect.min.x, title.max.y), rect.max);
        self.apply_title(act, Rect::from_min_size(body.min + vec2(30.0, 30.0), body.size()), ui.ctx());
        self.dock_body(ui, shown, body);
    }

    /// A title bar: the title (or the area's tabs) and its buttons.
    fn title_bar(&mut self, ui: &mut egui::Ui, r: Rect, tabs: &[DockId], shown: DockId, floating: bool) -> TitleAct {
        let q = crate::qt::p();
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0.0, q.card);
        let mut act = TitleAct::None;
        // Buttons, right to left.
        let mut bx = r.max.x - 4.0;
        let mut button = |ui: &mut egui::Ui, kind: u8| -> bool {
            let b = Rect::from_center_size(pos2(bx - BUTTON * 0.5, r.center().y), vec2(BUTTON, BUTTON));
            bx -= BUTTON + 2.0;
            let resp = ui.interact(b, sid(("dock-button", shown, kind, floating)), Sense::click());
            let p = ui.painter_at(r);
            if resp.hovered() {
                p.rect_filled(b, 0.0, q.sub_button_hover);
            }
            let c = if resp.hovered() { Color32::WHITE } else { q.dim };
            match kind {
                0 => cross(&p, b.center(), c),
                1 => float_icon(&p, b.center(), c),
                _ => arrow(&p, b.center(), true, c),
            }
            resp.on_hover_text(match kind {
                0 => "Close",
                1 if floating => "Dock",
                1 => "Float",
                _ => "Fold the hierarchy",
            })
            .clicked()
        };
        if shown == DockId::Scene && tabs.len() <= 1 && !floating {
            if button(ui, 2) {
                act = TitleAct::Fold;
            }
        } else {
            if button(ui, 0) {
                act = TitleAct::Close(shown);
            }
            if button(ui, 1) {
                act = TitleAct::ToggleFloat(shown);
            }
        }
        let nav = shown == DockId::Properties && self.ui.nav.tab && !self.playing();
        let expand = if shown == DockId::Properties && !floating { self.nav_expand_word() } else { None };
        if let Some(word) = expand {
            let (hit, left) = self.nav_expand_button(ui, pos2(bx - 2.0, r.center().y), word);
            if hit {
                act = TitleAct::Expand;
            }
            bx = left - 4.0;
        }
        if nav {
            let (hit, left) = self.nav_help_button(ui, pos2(bx - 2.0, r.center().y));
            if hit {
                act = TitleAct::Guide;
            }
            bx = left - 4.0;
        }
        let grip = Rect::from_min_max(r.min, pos2(bx, r.max.y));
        let f = crate::qt::font(ui);
        if tabs.len() > 1 {
            let mut x = grip.min.x + 4.0;
            for &t in tabs {
                let w = crate::qt::text_width(ui, t.menu_name(), &f) + 24.0;
                let tr = Rect::from_min_size(pos2(x, r.min.y + 4.0), vec2(w, r.height() - 8.0));
                x += w + 4.0;
                let resp = ui.interact(tr, sid(("dock-tab", t)), Sense::click_and_drag());
                let sel = t == shown;
                let fill = if sel { q.accent } else if resp.hovered() { q.field_hover } else { q.field };
                painter.rect_filled(tr, 0.0, fill);
                let tf = if sel { crate::qt::bold(ui) } else { f.clone() };
                painter.text(tr.center(), Align2::CENTER_CENTER, t.menu_name(), tf, if sel { Color32::WHITE } else { q.dim });
                if resp.double_clicked() {
                    act = TitleAct::ToggleFloat(t);
                } else if resp.clicked() {
                    act = TitleAct::Select(t);
                } else if resp.drag_started() {
                    act = TitleAct::StartDrag(t, resp.interact_pointer_pos().unwrap_or(tr.min));
                }
            }
            // The rest of the bar drags the shown dock.
            let rest = Rect::from_min_max(pos2(x, r.min.y), grip.max);
            if rest.width() > 0.0 {
                act = self.grip(ui, rest, shown, floating, act);
            }
        } else {
            painter.text(
                pos2(r.min.x + 10.0, r.center().y),
                Align2::LEFT_CENTER,
                if nav { "Navigation" } else { shown.title() },
                crate::qt::bold(ui),
                q.text,
            );
            if nav {
                let x = r.min.x + 22.0 + crate::qt::text_width(ui, "Navigation", &crate::qt::bold(ui));
                painter.with_clip_rect(grip).text(pos2(x, r.center().y), Align2::LEFT_CENTER, self.nav_file(), f.clone(), q.dim);
            }
            act = self.grip(ui, grip, shown, floating, act);
            // The title of the tab that expands does so at a double click.
            if nav && expand.is_some() && matches!(act, TitleAct::ToggleFloat(_)) && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
                act = TitleAct::Expand;
            }
        }
        act
    }

    /// The draggable part of a title bar.
    fn grip(&mut self, ui: &mut egui::Ui, r: Rect, id: DockId, floating: bool, act: TitleAct) -> TitleAct {
        let resp = ui.interact(r, sid(("dock-grip", id, floating)), Sense::click_and_drag());
        if resp.double_clicked() {
            TitleAct::ToggleFloat(id)
        } else if resp.drag_started() {
            TitleAct::StartDrag(id, resp.interact_pointer_pos().unwrap_or(r.min))
        } else {
            act
        }
    }

    /// The X of a panel. While it is Navigation, that closes Navigation, as
    /// the X of its bar does, and the panel is Properties again.
    pub(crate) fn close_dock(&mut self, id: DockId) {
        let front = self.ui.nav.tab && !self.playing();
        self.leave_navigation_with(id, false);
        if id != DockId::Properties || !front {
            self.ui.docks.close(id);
        }
    }

    /// The panel that Navigation is in goes (`on`: comes): it is left.
    pub(crate) fn leave_navigation_with(&mut self, id: DockId, on: bool) {
        if id == DockId::Properties && !on && self.ui.nav.open {
            self.open_navigation(false);
        }
    }

    /// Carry out a title bar's request; `float_at` is where a docked dock
    /// floats to.
    fn apply_title(&mut self, act: TitleAct, float_at: Rect, ctx: &egui::Context) {
        let docks = &mut self.ui.docks;
        match act {
            TitleAct::None => {}
            TitleAct::Select(id) => docks.select(id),
            TitleAct::Close(id) => self.close_dock(id),
            TitleAct::Fold => docks.scene_collapsed = true,
            TitleAct::Expand => self.nav_expand(),
            TitleAct::Guide => self.ui.nav.guide = !self.ui.nav.guide,
            TitleAct::ToggleFloat(id) => {
                let r = fit_float(float_at, ctx.content_rect());
                docks.toggle_float(id, r);
                self.after_dock_change(id);
            }
            TitleAct::StartDrag(id, at) if docks.is_outside(id) => self.ui.panel_grab = Some(at),
            TitleAct::StartDrag(id, at) => {
                let r = match docks.get(id).and_then(|d| d.floating) {
                    Some(r) => r,
                    None => {
                        // Qt floats a docked dock as its drag starts, at
                        // its size, under the pointer.
                        let r = fit_float(float_at, ctx.content_rect());
                        let r = Rect::from_min_size(at - vec2(r.width() * 0.3, 10.0), r.size());
                        docks.float(id, r);
                        self.after_dock_change(id);
                        r
                    }
                };
                self.ui.title_drag = Some(TitleDrag { id, grab: at - r.min });
            }
        }
    }

    /// A dock moved between windows: its 2D view frames its new size.
    pub(crate) fn after_dock_change(&mut self, id: DockId) {
        if let DockId::View2D(v) = id {
            self.ui.framed[v] = false;
        }
    }

    /// A title drag in progress: move the window, and with Shift dock it
    /// where it is let go.
    fn title_drag(&mut self, ctx: &egui::Context, full: Rect) {
        if let Some(id) = self.ui.fit_floating.take() {
            if let Some((_, r)) = self.ui.docks.floating().into_iter().find(|f| f.0 == id) {
                self.ui.docks.float(id, fit_float(r, ctx.content_rect()));
            }
        }
        if let Some(a) = self.ui.panel_over.and_then(|p| self.ui.docks.area_at(full, p)) {
            self.outline_area(ctx, full, a);
        }
        let Some(d) = self.ui.title_drag else { return };
        let (ptr, down, shift) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers.shift));
        let target = if shift { ptr.and_then(|p| self.ui.docks.area_at(full, p)) } else { None };
        if down {
            if let Some(p) = ptr {
                let size = self.ui.docks.get(d.id).and_then(|x| x.floating).map(|r| r.size()).unwrap_or(MIN_FLOAT);
                // Past the edge it has a window of its own.
                let out = self.ui.docks.is_outside(d.id);
                if crate::panel_windows::beyond(ctx.content_rect(), p, out) {
                    self.drag_out(d.id, p, d.grab, size);
                } else {
                    let r = fit_float(Rect::from_min_size(p - d.grab, size), ctx.content_rect());
                    self.ui.docks.float(d.id, r);
                }
            }
            if let Some(a) = target {
                self.outline_area(ctx, full, a);
            } else {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            ctx.request_repaint();
        } else {
            self.ui.title_drag = None;
            if let Some(a) = target {
                self.ui.docks.dock(d.id, a);
                self.after_dock_change(d.id);
            } else if ptr.is_some() {
                self.ui.status = FLOAT_HINT.into();
            }
        }
    }

    /// Where a panel would dock: the area outlined in the accent.
    fn outline_area(&self, ctx: &egui::Context, full: Rect, a: Area) {
        let r = self.ui.docks.arrange(full).areas[a as usize].unwrap_or_else(|| edge_rect(full, a));
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, sid("dock-target")));
        let q = crate::qt::p();
        p.rect_filled(r, 0.0, q.accent.gamma_multiply(0.18));
        p.rect_stroke(r, 0.0, Stroke::new(2.0, q.accent), StrokeKind::Inside);
    }

    /// A floating dock's window.
    fn floating_dock(&mut self, ctx: &egui::Context, id: DockId, rect: Rect) {
        let q = crate::qt::p();
        egui::Area::new(sid(("dock-window", id)))
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
                let painter = ui.painter();
                painter.add(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) }.as_shape(r, 0));
                painter.rect_filled(r, 0.0, q.window);
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, q.popup_border), StrokeKind::Outside);
                let title = Rect::from_min_size(r.min, vec2(r.width(), TITLE_H));
                let act = self.title_bar(ui, title, &[id], id, true);
                self.apply_title(act, rect, ctx);
                let body = Rect::from_min_max(pos2(r.min.x, title.max.y), r.max);
                self.dock_body(ui, id, body);
                // Resize from the bottom-right corner.
                let grip = Rect::from_min_max(r.max - vec2(14.0, 14.0), r.max);
                let resp = ui.interact(grip, sid(("dock-resize", id)), Sense::drag());
                let gp = ui.painter();
                for k in 0..3 {
                    let o = 4.0 + k as f32 * 4.0;
                    gp.line_segment([pos2(r.max.x - o, r.max.y - 2.0), pos2(r.max.x - 2.0, r.max.y - o)], Stroke::new(1.0, q.dim));
                }
                if resp.hovered() || resp.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                }
                if resp.dragged() {
                    let mut nr = rect;
                    nr.max += resp.drag_delta();
                    nr.max = nr.max.max(nr.min + MIN_FLOAT);
                    self.ui.docks.float(id, nr);
                }
            });
    }

    /// What a dock holds.
    fn dock_body(&mut self, ui: &mut egui::Ui, id: DockId, body: Rect) {
        let playing = self.playing();
        match id {
            DockId::Scene => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink2(vec2(2.0, 4.0))), |ui| {
                    ui.add_enabled_ui(!playing, |ui| self.outliner(ui));
                });
            }
            DockId::View3D => self.view3d(ui, body),
            DockId::Views2D => {
                let strip = Rect::from_min_max(body.min, pos2(body.max.x, body.min.y + crate::qt::tab_height(ui) + 10.0));
                self.tab_strip(ui, strip);
                let view = Rect::from_min_max(pos2(body.min.x, strip.max.y), body.max);
                self.view2d(ui, view, TAB_VIEWS[self.ui.tab]);
            }
            DockId::View2D(v) => self.view2d(ui, body, v),
            DockId::Properties => self.properties_dock(ui, body, playing),
            DockId::Assets => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                    ui.add_enabled_ui(!playing, |ui| self.asset_browser_dock(ui, body));
                });
            }
        }
    }

    /// A separator between areas: dragged, it resizes them.
    fn separator(&mut self, ui: &mut egui::Ui, h: Handle, r: Rect, full: Rect) {
        let hit = r.expand(2.0);
        let resp = ui.interact(hit, sid(("dock-separator", h as u8)), Sense::drag());
        let icon = if matches!(h, Handle::Rows | Handle::Assets | Handle::CrossY) { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal };
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(icon);
            ui.painter().rect_filled(r, 0.0, crate::qt::p().accent.gamma_multiply(0.6));
        }
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.ui.docks.drag_handle(h, p, full);
                // The views' sizes changed: their 2D views keep their
                // centre and zoom (nothing is re-framed).
            }
        }
    }

    /// View menu: a check per dock (Qt's toggleViewActions).
    pub(super) fn dock_toggles(&mut self, ui: &mut egui::Ui) {
        // The Asset Browser has its own item (View > Asset Browser).
        let ids: Vec<DockId> = self.ui.docks.docks.iter().map(|d| d.id).filter(|&id| id != DockId::Assets).collect();
        for id in ids {
            let mut on = self.ui.docks.get(id).is_some_and(|d| d.visible);
            let label = id.menu_name();
            if menu_check(ui, &mut on, label, if id == DockId::Properties { "P" } else { "" }).changed() {
                self.leave_navigation_with(id, on);
                self.ui.docks.set_visible(id, on);
            }
        }
    }

    /// Write the arrangement to settings.ini's `[Layout]` (on quit, as
    /// Python's `closeEvent`; before a restart, so the new process reads
    /// it). Other keys and sections are kept.
    pub(crate) fn save_layout(&mut self) {
        let text = self.ui.settings.read_text();
        let out = self.store_window(&self.ui.docks.store_ini(&text));
        if out != text {
            if let Err(e) = self.ui.settings.write_text(&out) {
                eprintln!("fio-app: layout not saved: {e}");
            }
        }
    }

    /// View > Reset Layout, confirmed: the default arrangement.
    pub(super) fn reset_layout(&mut self) {
        self.ui.docks = Docks::new(self.ui.settings.layout);
        self.ui.framed = [false; 3];
        self.ui.status = "Layout reset to defaults".into();
    }
}

/// The status line after a dock is left floating (`dock_floating.HINT`).
pub(crate) const FLOAT_HINT: &str = "Floating - hold Shift while dragging to dock it; double-click its title bar to put it back";

/// `r` moved and sized so its title bar stays on `screen`.
fn fit_float(r: Rect, screen: Rect) -> Rect {
    let size = r.size().max(MIN_FLOAT).min(screen.size());
    let min = pos2(
        // `max` last: a window too small for both keeps the title bar's start.
        r.min.x.min(screen.max.x - 80.0).max(screen.min.x - size.x + 80.0),
        r.min.y.min(screen.max.y - TITLE_H).max(screen.min.y),
    );
    Rect::from_min_size(min, size)
}

/// Where an empty area would go, for the drop outline.
fn edge_rect(full: Rect, a: Area) -> Rect {
    let w = 200.0f32.min(full.width() * 0.3);
    match a {
        Area::Left => Rect::from_min_max(full.min, pos2(full.min.x + w, full.max.y)),
        Area::Centre => full,
        Area::Right => Rect::from_min_max(pos2(full.max.x - w, full.min.y), pos2(full.max.x, full.center().y)),
        Area::Below => Rect::from_min_max(pos2(full.max.x - w, full.center().y), full.max),
        Area::Bottom => Rect::from_min_max(pos2(full.min.x, full.max.y - w), full.max),
    }
}

fn cross(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    let s = Stroke::new(1.5, col);
    let d = 4.5;
    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
    p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
}

/// Two overlapping squares (Qt's float button).
fn float_icon(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    let s = Stroke::new(1.2, col);
    let back = Rect::from_min_size(c + vec2(-2.0, -6.0), vec2(8.0, 8.0));
    let front = Rect::from_min_size(c + vec2(-6.0, -2.0), vec2(8.0, 8.0));
    p.line_segment([back.left_top(), back.right_top()], s);
    p.line_segment([back.right_top(), back.right_bottom()], s);
    p.line_segment([back.left_top(), pos2(back.min.x, front.min.y)], s);
    p.line_segment([back.right_bottom(), pos2(front.max.x, back.max.y)], s);
    p.rect_stroke(front, 0.0, s, StrokeKind::Middle);
}

/// A small filled triangle pointing left (`left`) or right.
fn arrow(p: &egui::Painter, c: egui::Pos2, left: bool, col: Color32) {
    let (a, b) = if left { (-3.5, 3.5) } else { (3.5, -3.5) };
    p.add(egui::Shape::convex_polygon(
        vec![c + vec2(a, 0.0), c + vec2(b, -5.0), c + vec2(b, 5.0)],
        col,
        Stroke::NONE,
    ));
}

/// An id from a salt (`Id::new` is deprecated in this egui).
fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    egui::Id::NULL.with(egui::IdSalt::new(salt))
}

/// A checkable menu item: egui's drawn check box (the UI font has no
/// ballot-box glyphs), with the shortcut to its right.
pub(crate) fn menu_check(ui: &mut egui::Ui, on: &mut bool, label: &str, key: &str) -> egui::Response {
    ui.horizontal(|ui| {
        let r = ui.checkbox(on, label);
        if !key.is_empty() {
            ui.add_space(12.0);
            ui.weak(key);
        }
        r
    })
    .inner
}

#[cfg(test)]
#[path = "edge_dock_tests.rs"]
mod edge_dock_tests;
