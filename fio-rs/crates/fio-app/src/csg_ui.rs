//! The tool strip's Subtract, Hollow and Room (`perform_subtraction`,
//! `hollow_selected_brush`, `create_room_from_brush`): the wall thickness
//! asked for, and the terrain a cutter goes through (`fio_editor::csg`).

use super::App;
use crate::qt::ShowDialog;
use crate::ui::surface_inspector_ui::{spin, Spin};
use crate::windows_ui::{button, note, sid};
use egui::{vec2, Align2, Sense};
use fio_app::console::ToastLevel;
use fio_editor::{Command, Outcome};
use fio_sim::terrain::{edit, records};
use fio_world::{Handle, ObjectRef};

/// The question before a Hollow or a Room.
pub(crate) struct Walls {
    brush: Handle,
    room: bool,
    thickness: f64,
    most: f64,
    fresh: bool,
}

#[derive(Default)]
pub(crate) struct Csg {
    ask: Option<Walls>,
    /// The last Hollow's thickness (`last_hollow_thickness`).
    last: Option<f64>,
}

impl App {
    fn csg_say(&mut self, level: ToastLevel, text: String) {
        self.ui.console.toast(level, &text, None);
        self.ui.status = text;
    }

    fn csg_brush(&mut self, or: &str) -> Option<Handle> {
        if self.playing() {
            return None;
        }
        self.sim_home();
        match self.ed.primary() {
            Some(ObjectRef::Brush(h)) => Some(h),
            _ => {
                self.csg_say(ToastLevel::Error, or.into());
                None
            }
        }
    }

    /// Cut the selected brush out of the boxes it meets, and out of the
    /// terrain under it: one undo step.
    pub(crate) fn subtract_brush(&mut self) {
        let Some(brush) = self.csg_brush("Select a brush for CSG Subtract") else { return };
        self.whole_world();
        if let Some(why) = self.ed.subtract_refusal(brush) {
            return self.csg_say(ToastLevel::Error, why);
        }
        let mut commands = vec![Command::Subtract(brush)];
        let mut angled = false;
        let mut cut_ground = false;
        if let Some(rec) = self.ed.world.brushes.record(brush) {
            let mut list: Vec<fio_json::Map> = records(&self.ed.world).into_iter().cloned().collect();
            if fio_geometry::brush::is_plain_aabb_brush(rec) {
                let (lo, hi) = fio_editor::pick::brush_bounds(rec);
                for t in list.iter_mut().filter(|t| !edit::is_locked(t)) {
                    cut_ground |= edit::subtract_aabb(t, lo, hi);
                }
            } else {
                angled = !list.is_empty();
            }
            if cut_ground {
                commands.push(Command::SetLevel { label: "Subtract".into(), values: edit::level_values(list), run: 0 });
            }
        }
        let left = self.ed.subtract_leaves(brush);
        self.ui.status = "Subtracted".into();
        self.edit_now(Command::Together { label: "Subtract".into(), commands });
        if angled {
            self.csg_say(ToastLevel::Error, "Terrain CSG requires a plain axis-aligned box brush".into());
        } else if left > 0 {
            let s = if left == 1 { "brush" } else { "brushes" };
            self.csg_say(ToastLevel::Info, format!("Subtracted. {left} angled, locked or special {s} left as they were"));
        } else if cut_ground {
            self.csg_say(ToastLevel::Info, "Subtracted AABB from terrain".into());
        }
    }

    /// The selected brushes into one, or why not.
    pub(crate) fn merge_brushes(&mut self) {
        if self.playing() {
            return;
        }
        self.sim_home();
        self.whole_world();
        if let Outcome::Toast(Err(why)) = self.edit_now(Command::Merge) {
            self.csg_say(ToastLevel::Error, why);
        }
    }

    /// Rotate 90°, as the 2D view last used shows it.
    pub(crate) fn quarter_turn(&mut self, back: bool) {
        let view = self.active_2d_view();
        if self.ed.selection.is_empty() {
            return self.csg_say(ToastLevel::Error, "Rotate 90°: select something first".into());
        }
        self.edit(Command::QuarterTurn { view, back });
    }

    /// The selection down onto what is below it: brushes, curves or terrain.
    pub(crate) fn drop_to_floor(&mut self) {
        if self.playing() {
            return;
        }
        self.sim_home();
        self.whole_world();
        let set = self.scene.terrain.ground.source().map(|s| &s.set);
        let ground = |x: f64, z: f64| {
            let each = set.into_iter().flat_map(|s| &s.terrains).filter(|t| t.enabled);
            each.filter_map(|t| t.height_at_safe(x, z)).reduce(f64::max)
        };
        match self.ed.drops(&ground) {
            Err(why) => self.csg_say(ToastLevel::Error, why),
            Ok(by) if by.is_empty() => self.csg_say(ToastLevel::Info, "Drop to Floor: it is resting on something already".into()),
            Ok(by) => self.edit(Command::Lower(by)),
        }
    }

    /// The magnet: what is selected goes onto the grid; with nothing off
    /// it, snapping goes on or off.
    pub(crate) fn magnet(&mut self) {
        if self.playing() || !self.snap_selected() {
            self.edit(Command::ToggleSnap);
        }
    }

    /// Edit > Snap to Grid.
    pub(crate) fn snap_to_grid(&mut self) {
        if self.playing() || self.snap_selected() {
            return;
        }
        if self.ed.selection.is_empty() {
            return self.csg_say(ToastLevel::Error, "Snap to Grid: select something first".into());
        }
        self.csg_say(ToastLevel::Info, format!("Snap to Grid: already on the {} grid, or locked", self.ed.grid.size));
    }

    /// Whether anything selected was off the grid; it is on it now.
    fn snap_selected(&mut self) -> bool {
        self.sim_home();
        self.whole_world();
        let n = self.ed.off_grid().len();
        if n > 0 {
            self.edit(Command::SnapSelection);
            let what = if n == 1 { "moved".into() } else { format!("{n} moved") };
            self.csg_say(ToastLevel::Info, format!("Snap to Grid: {what} onto the {} grid", self.ed.grid.size));
        }
        n > 0
    }

    /// Isolate: only what is selected shows, or everything again.
    pub(crate) fn toggle_isolate(&mut self) {
        if self.ui.view_filters.isolating() {
            return self.ui.view_filters.isolate(None);
        }
        if self.ed.selection.is_empty() {
            return self.csg_say(ToastLevel::Error, "Isolate: select what to keep in view first".into());
        }
        let w = &self.ed.world;
        let brushes = w.brushes.records.iter().enumerate().filter_map(|(r, rec)| {
            let id = rec.get("id").and_then(fio_json::Value::as_str)?;
            Some((ObjectRef::Brush(w.brushes.handle(r)), id.to_string()))
        });
        let things = (0..w.things.len()).map(|r| (ObjectRef::Thing(w.things.handle(r)), w.things.ids[r].to_string()));
        let apart = brushes.chain(things).filter(|(o, _)| !self.ed.selection.contains(o)).map(|(_, id)| id).collect();
        self.ui.view_filters.isolate(Some(apart));
    }

    /// Hollow, or Room (`room`): asks how thick the walls are.
    pub(crate) fn ask_walls(&mut self, room: bool) {
        let or = if room { "Please select a brush to convert to a room." } else { "Select a brush to hollow." };
        if let Some(brush) = self.csg_brush(or) {
            self.ask_walls_of(brush, room);
        }
    }

    /// The same of `brush` (its right-click menu's Hollow).
    pub(crate) fn ask_walls_of(&mut self, brush: Handle, room: bool) {
        // Whatever is wrong but the thickness, said before it is asked.
        if let Some(why) = self.ed.hollow_refusal(brush, 0.0) {
            return self.csg_say(ToastLevel::Error, why);
        }
        let least = self.ed.world.brushes.record(brush).map_or(0.0, |rec| {
            let (lo, hi) = fio_editor::pick::brush_bounds(rec);
            (0..3).map(|k| hi[k] - lo[k]).fold(f64::INFINITY, f64::min)
        });
        let most = ((least / 2.0).floor() - 1.0).max(8.0);
        let first = if room { 16.0 } else { self.ui.csg.last.unwrap_or(16.0) };
        self.ui.csg.ask = Some(Walls { brush, room, thickness: first.clamp(8.0, most), most, fresh: true });
    }

    pub(crate) fn walls_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.ui.csg.ask.take() else { return };
        if self.playing() {
            return;
        }
        let title = if w.room { "Create Room" } else { "Hollow Brush" };
        let (mut open, mut ok, mut cancel) = (true, false, false);
        let refused = self.ed.hollow_refusal(w.brush, w.thickness);
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show_dialog(ctx, |ui| {
                ui.set_width(300.0);
                ui.label("Wall thickness (grid units):");
                let (r, _) = ui.allocate_exact_size(vec2(300.0, 28.0), Sense::hover());
                spin(ui, r, sid("wall thickness"), &mut w.thickness, &Spin::new(8.0, w.most, 1.0, 0), "How thick each wall is");
                if let Some(why) = &refused {
                    note(ui, why);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(refused.is_none(), |ui| ok = button(ui, "OK", true).clicked());
                    cancel = button(ui, "Cancel", false).clicked();
                });
            });
        // The key that opened the window is not its answer.
        if !std::mem::take(&mut w.fresh) {
            ok |= refused.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
            cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        }
        if ok {
            if !w.room {
                self.ui.csg.last = Some(w.thickness);
            }
            self.sim_home();
            self.edit_now(Command::Hollow { brush: w.brush, thickness: w.thickness, room: w.room });
        } else if open && !cancel && self.ed.world.brushes.row(w.brush).is_some() {
            self.ui.csg.ask = Some(w);
        }
    }
}
