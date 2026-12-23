//! Panels in windows of their own, on another screen if you like
//! (`editor/dock_floating.py`: Qt's floating docks are windows).
//!
//! A floating panel dragged past the edge of Fio's window leaves it; dropped
//! over Fio's window again it floats inside, and with Shift it docks. The
//! windows share the one egui context (each is a viewport of it) and the one
//! renderer (`Gfx::draw_panels`), and are drawn with every frame of Fio's.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Rect};
use fio_app::docks::{DockId, Out};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Theme, Window, WindowLevel};

use crate::App;

/// A title bar's height, before a window is there to be asked.
const DECORATION: f64 = 30.0;
/// How long a move of a window may take to be answered.
const MOVE_ANSWER: Duration = Duration::from_millis(80);

pub(crate) struct Panel {
    pub id: DockId,
    pub window: Arc<Window>,
    view: egui::ViewportId,
    pub state: egui_winit::State,
    shown: bool,
    pointer: PhysicalPosition<f64>,
    drag: Option<Drag>,
    /// What the pointer was over here in the last frame.
    hovered: Option<usize>,
}

/// The panel's title being dragged: the pointer in the window, in pixels,
/// and when the window was last told to move, until it has.
struct Drag {
    grab: (f64, f64),
    moving: Option<Instant>,
}

/// Whether a panel dragged to `p` is out of the window (`screen`), whose own
/// title bar is above it. One already out comes back at the edge itself.
pub(crate) fn beyond(screen: Rect, p: egui::Pos2, out: bool) -> bool {
    let room = if out { Rect::from_min_max(screen.min, screen.max) } else { Rect::from_min_max(screen.min - vec2(12.0, 44.0), screen.max + vec2(12.0, 12.0)) };
    !room.contains(p)
}

fn frame_of(w: &Window) -> (i32, i32) {
    match (w.inner_position(), w.outer_position()) {
        (Ok(i), Ok(o)) => (i.x - o.x, i.y - o.y),
        _ => (0, (DECORATION * w.scale_factor()) as i32),
    }
}

impl App {
    /// The window the mouse is taken in: the 3D view's, or Fio's.
    pub(crate) fn look_window(&self) -> Option<&Arc<Window>> {
        let out = self.panels.iter().find(|p| p.id == DockId::View3D && p.shown && !self.playing());
        out.map(|p| &p.window).or(self.window.as_ref())
    }

    /// The panels to have windows now: in Play only Properties, which shows
    /// live values; a game that has the screen has it alone.
    fn panels_wanted(&self) -> Vec<(DockId, Out)> {
        if self.kiosk.on || self.splash.is_some() {
            return Vec::new();
        }
        let mut all = self.ui.docks.outside();
        if self.playing() {
            all.retain(|(id, _)| *id == DockId::Properties);
        }
        all
    }

    /// Within the main window's pass: egui keeps the panels' windows.
    pub(crate) fn claim_panels(&self, ctx: &egui::Context) {
        ctx.set_embed_viewports(false);
        for p in self.panels.iter().filter(|p| p.shown) {
            ctx.show_viewport_deferred(p.view, Default::default(), |_, _| {});
        }
    }

    /// Dragged from inside to `p` (points, in Fio's window) and beyond its
    /// edge: the panel's window goes with the pointer.
    pub(crate) fn drag_out(&mut self, id: DockId, p: egui::Pos2, grab: egui::Vec2, size: egui::Vec2) {
        let Some(main) = self.window.clone() else { return };
        let scale = f64::from(self.egui_ctx.zoom_factor()) * main.scale_factor();
        let panel = self.panels.iter().find(|p| p.id == id).map(|p| p.window.clone());
        let frame = panel.as_ref().map_or((0, (DECORATION * main.scale_factor()) as i32), |w| frame_of(w));
        let at = main.inner_position().ok().map(|o| {
            let to = (p - grab).to_vec2();
            (o.x + (f64::from(to.x) * scale) as i32 - frame.0, o.y + (f64::from(to.y) * scale) as i32 - frame.1)
        });
        let was = self.ui.docks.outside().into_iter().find(|o| o.0 == id).map(|o| o.1.size);
        let size = was.unwrap_or(((f64::from(size.x) * scale) as u32, (f64::from(size.y) * scale) as u32));
        self.ui.docks.take_out(id, Out { at, size });
        if let (Some(w), Some((x, y))) = (panel, at) {
            w.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    /// Open, hide and close windows to match the layout.
    fn match_panels(&mut self, el: &ActiveEventLoop) {
        let wanted = self.panels_wanted();
        let outside = self.ui.docks.outside();
        // Put back or closed.
        let gone: Vec<DockId> = self.panels.iter().map(|p| p.id).filter(|id| !outside.iter().any(|o| o.0 == *id)).collect();
        for id in gone {
            if let Some(g) = self.gfx_home() {
                g.remove_panel(id);
            }
            self.panels.retain(|p| p.id != id);
        }
        let had_focus = self.window.as_ref().is_some_and(|w| w.has_focus());
        let mut opened = false;
        for p in &mut self.panels {
            let show = wanted.iter().any(|o| o.0 == p.id);
            if show != p.shown {
                p.window.set_visible(show);
                (p.shown, p.drag) = (show, None);
                opened |= show;
            }
        }
        for (id, out) in wanted {
            if self.panels.iter().any(|p| p.id == id) {
                continue;
            }
            opened = true;
            if !self.open_panel(el, id, out) {
                // No window to be had: it floats inside.
                let r = self.ui.docks.get(id).and_then(|d| d.floating).unwrap_or(Rect::from_min_size(pos2(80.0, 80.0), vec2(420.0, 480.0)));
                self.ui.docks.float(id, r);
                self.ui.status = format!("{} could not have a window of its own", id.menu_name());
            }
        }
        if let Some(w) = self.window.as_ref().filter(|w| opened && had_focus && !w.has_focus()) {
            w.focus_window();
        }
        // Over Fio's window while Fio is in use, as Qt's floating docks; not
        // over other programs. (Windows does it by the window's owner.)
        let front = had_focus || self.panels.iter().any(|p| p.window.has_focus());
        if !cfg!(windows) && (opened || front != self.panels_front) {
            self.panels_front = front;
            for p in &self.panels {
                p.window.set_window_level(if front { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
            }
        }
    }

    fn open_panel(&mut self, el: &ActiveEventLoop, id: DockId, out: Out) -> bool {
        let attrs = Window::default_attributes()
            .with_title(format!("{} - Fio", id.menu_name()))
            .with_theme(Some(Theme::Dark))
            .with_window_icon(crate::window_icon(&self.root))
            .with_inner_size(PhysicalSize::new(out.size.0, out.size.1))
            .with_min_inner_size(LogicalSize::new(220.0, 160.0))
            .with_active(false);
        let attrs = crate::main_window::placed(attrs, el, out);
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match self.window.as_ref().and_then(|w| w.window_handle().ok()).map(|h| h.as_raw()) {
                Some(RawWindowHandle::Win32(h)) => attrs.with_owner_window(h.hwnd.get()),
                _ => attrs,
            }
        };
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("fio-app: no window for {}: {e}", id.title());
                return false;
            }
        };
        let Some(max_tex) = self.gfx_home().and_then(|g| g.add_panel(id, window.clone()).then(|| g.device.limits().max_texture_dimension_2d as usize)) else { return false };
        let view = egui::ViewportId::from_hash_of(("panel", id));
        let scale = Some(window.scale_factor() as f32);
        let state = egui_winit::State::new(self.egui_ctx.clone(), view, &window, scale, Some(Theme::Dark), Some(max_tex));
        self.panels.push(Panel { id, window, view, state, shown: true, pointer: PhysicalPosition::new(0.0, 0.0), drag: None, hovered: None });
        true
    }

    /// Every panel window's interface, for the renderer; how soon one of
    /// them wants drawing again. Each has its own changes to the textures:
    /// the letters' picture may be made anew between two windows, and what
    /// was laid out before that (Fio's window, tessellated by now) needs the
    /// old one.
    pub(crate) fn draw_panels(&mut self, el: &ActiveEventLoop) -> (Vec<crate::gfx::PanelFrame>, Duration) {
        let (mut frames, mut wait) = (Vec::new(), Duration::MAX);
        if self.panels.is_empty() && self.ui.docks.outside().is_empty() {
            return (frames, wait);
        }
        self.match_panels(el);
        let ctx = self.egui_ctx.clone();
        for i in 0..self.panels.len() {
            let p = &mut self.panels[i];
            let size: (u32, u32) = p.window.inner_size().into();
            if !p.shown || size.0 == 0 || size.1 == 0 {
                continue;
            }
            let (id, view, window) = (p.id, p.view, p.window.clone());
            let input = p.state.take_egui_input(&window);
            // Its keys act on the view under its pointer, not Fio's.
            let (main_view, main_point) = (self.ui.hovered_view, self.ui.pointer_world);
            self.ui.hovered_view = p.hovered;
            self.ui.panel_grab = None;
            let mut full = ctx.run_ui(input, |ui| {
                self.console_log.watch_letters(ui.ctx());
                self.shortcuts(ui);
                self.ui.hovered_view = None;
                self.panel_page(ui, id);
                self.console_log.watch_letters(ui.ctx());
            });
            let textures = std::mem::take(&mut full.textures_delta);
            let p = &mut self.panels[i];
            p.hovered = self.ui.hovered_view;
            if self.ui.hovered_view.is_none() {
                (self.ui.hovered_view, self.ui.pointer_world) = (main_view, main_point);
            }
            p.state.handle_platform_output(&window, full.platform_output);
            if let Some(at) = self.ui.panel_grab.take() {
                let k = f64::from(full.pixels_per_point);
                if window.outer_position().is_ok() {
                    p.drag = Some(Drag { grab: (f64::from(at.x) * k, f64::from(at.y) * k), moving: None });
                } else {
                    // (Wayland: only the desktop can move a window. It keeps
                    // the button's release.)
                    let _ = window.drag_window();
                    let release = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
                    p.state.egui_input_mut().events.push(release);
                }
            }
            if let Some(v) = full.viewport_output.get(&view) {
                wait = wait.min(v.repaint_delay);
            }
            let prims = ctx.tessellate(full.shapes, full.pixels_per_point);
            frames.push(crate::gfx::PanelFrame { id, prims, ppp: full.pixels_per_point, size, textures });
        }
        (frames, wait)
    }

    /// Where the pointer that drags panel `i` is in Fio's window (points),
    /// if it is over it.
    fn over_main(&self, i: usize) -> Option<egui::Pos2> {
        let (main, p) = (self.window.as_ref()?, &self.panels[i]);
        let (a, b) = (main.inner_position().ok()?, p.window.inner_position().ok()?);
        let at = (f64::from(b.x - a.x) + p.pointer.x, f64::from(b.y - a.y) + p.pointer.y);
        let size = main.inner_size();
        let within = (0.0..f64::from(size.width)).contains(&at.0) && (0.0..f64::from(size.height)).contains(&at.1);
        let k = f64::from(self.egui_ctx.zoom_factor()) * main.scale_factor();
        (within && main.is_minimized() != Some(true)).then(|| pos2((at.0 / k) as f32, (at.1 / k) as f32))
    }

    /// An event of panel `i`'s window: whether that is all there is to it.
    /// (What is left is for the editor, as from Fio's own window.)
    pub(crate) fn panel_event(&mut self, i: usize, ev: &WindowEvent) -> bool {
        let id = self.panels[i].id;
        let window = self.panels[i].window.clone();
        match ev {
            WindowEvent::RedrawRequested => {
                self.request_redraw();
                return true;
            }
            WindowEvent::CloseRequested => {
                self.ui.docks.close(id);
                self.request_redraw();
                return true;
            }
            // Files are Fio's window's.
            WindowEvent::DroppedFile(_) => return false,
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if let Some(d) = &mut self.panels[i].drag {
                    d.moving = None;
                }
                if self.panels[i].shown && self.ui.docks.is_outside(id) && !window.is_maximized() && window.is_minimized() != Some(true) {
                    let size: (u32, u32) = window.inner_size().into();
                    if size.0 > 0 && size.1 > 0 {
                        self.ui.docks.take_out(id, Out { at: window.outer_position().ok().map(Into::into), size });
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.panels[i].pointer = *position;
                self.drag_panel(i);
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } if self.panels[i].drag.is_some() => self.drop_panel(i),
            _ => {}
        }
        let own = matches!(ev, WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::Focused(true) | WindowEvent::ScaleFactorChanged { .. });
        // In Play the game's keys and buttons are Fio's window's alone.
        if own || self.playing() || self.panels.get(i).is_none_or(|p| p.drag.is_some()) {
            if let Some(p) = self.panels.get_mut(i) {
                let _ = p.state.on_window_event(&window, ev);
            }
            self.request_redraw();
            return true;
        }
        false
    }

    /// The window follows the pointer that holds its title.
    fn drag_panel(&mut self, i: usize) {
        let p = &mut self.panels[i];
        let Some(d) = &mut p.drag else { return };
        // Where the pointer is in the window is old news until it has moved.
        if d.moving.is_some_and(|t| t.elapsed() < MOVE_ANSWER) {
            return;
        }
        let by = ((p.pointer.x - d.grab.0).round() as i32, (p.pointer.y - d.grab.1).round() as i32);
        if by != (0, 0) {
            if let Ok(o) = p.window.outer_position() {
                d.moving = Some(Instant::now());
                p.window.set_outer_position(PhysicalPosition::new(o.x + by.0, o.y + by.1));
            }
        }
        self.ui.panel_over = self.over_main(i).filter(|_| self.mods.shift_key());
    }

    /// Its title let go: over Fio's window it goes in, and docks with Shift.
    fn drop_panel(&mut self, i: usize) {
        let over = self.over_main(i);
        self.ui.panel_over = None;
        let p = &mut self.panels[i];
        let Some(d) = p.drag.take() else { return };
        let (id, size) = (p.id, p.window.inner_size());
        let Some(at) = over else {
            self.ui.status = crate::ui::dock_ui::FLOAT_HINT.into();
            return;
        };
        let k = f64::from(self.egui_ctx.zoom_factor()) * p.window.scale_factor();
        let area = self.ui.docks.area_at(self.ui.dock_full, at).filter(|_| self.mods.shift_key());
        match area {
            Some(a) => self.ui.docks.dock(id, a),
            None => {
                let grab = vec2((d.grab.0 / k) as f32, (d.grab.1 / k) as f32);
                let size = vec2((f64::from(size.width) / k) as f32, (f64::from(size.height) / k) as f32);
                self.ui.docks.float(id, Rect::from_min_size(at - grab, size));
                self.ui.fit_floating = Some(id);
            }
        }
        self.after_dock_change(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_leaves_beyond_the_edge_and_the_title_bar() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        for (p, was_in, was_out) in [((600.0, 400.0), false, false), ((1285.0, 400.0), false, true), ((600.0, -30.0), false, true), ((1300.0, 400.0), true, true), ((-40.0, 5.0), true, true), ((600.0, -60.0), true, true)] {
            assert_eq!((beyond(screen, p.into(), false), beyond(screen, p.into(), true)), (was_in, was_out), "{p:?}");
        }
    }
}
