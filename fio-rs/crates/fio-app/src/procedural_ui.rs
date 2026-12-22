//! The Procedural Map Generator's window (`editor/procedural_generator.py`,
//! `ProceduralMapWidget`), beside the 3D view: Generate opens a new map as
//! often as it is pressed, without asking while the last one is untouched.

use crate::qt::{self, Rows, ShowDialog};
use crate::App;
use egui::{vec2, Color32, Id, Rect, Sense};
use fio_app::procedural::{limits, Params};
use std::time::{Duration, Instant};

const W: f32 = 340.0;
const ROW: f32 = 28.0;
const GREEN: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
const GREEN_HOVER: Color32 = Color32::from_rgb(0x38, 0x8E, 0x3C);
/// Generate rests this long after a press.
const COOLDOWN: Duration = Duration::from_secs(1);
use fio_app::procedural::WORLD_SIZES as SIZES;
const SIZE_NAMES: [&str; 3] = ["Small (1024x1024)", "Medium (2048x2048)", "Large (4096x4096)"];

#[derive(Default)]
pub(crate) struct ProceduralWin {
    pub open: bool,
    pub params: Params,
    last: Option<Instant>,
    last_cancel: bool,
}

fn id(what: &str) -> Id {
    Id::NULL.with(egui::IdSalt::new(("procedural", what)))
}

impl App {
    pub(crate) fn toggle_procedural(&mut self) {
        self.ui.procedural.open = !self.ui.procedural.open;
    }

    pub(crate) fn procedural_window(&mut self, ctx: &egui::Context) {
        if !self.ui.procedural.open {
            return;
        }
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(W, 440.0));
        let mut generate = false;
        egui::Window::new("Procedural Map Generator")
            .open(&mut open)
            .default_pos(at)
            .resizable(false)
            .show_dialog(ctx, |ui| {
                const ROWS: f32 = 11.0;
                let (r, _) = ui.allocate_exact_size(vec2(W, (ROW + 6.0) * ROWS + 8.0), Sense::hover());
                generate = self.procedural_form(ui, r);
            });
        let cancelled = std::mem::take(&mut self.ui.procedural.last_cancel);
        if !open || cancelled {
            self.ui.procedural.open = false;
        }
        if generate {
            self.ui.procedural.last = Some(Instant::now());
            let params = self.ui.procedural.params.clone();
            self.generate_map(&params);
        }
    }

    /// The buttons and the settings; whether Generate was pressed.
    fn procedural_form(&mut self, ui: &mut egui::Ui, r: Rect) -> bool {
        let w = &mut self.ui.procedural;
        let p = &mut w.params;
        let mut rows = Rows::new(r, 6.0);
        let [cancel, go] = qt::halves(rows.row(ROW + 4.0));
        w.last_cancel = qt::button(ui, cancel, id("cancel"), "Cancel", false).clicked();
        let left = w.last.and_then(|t| COOLDOWN.checked_sub(t.elapsed()));
        let resp = ui.interact(go, id("generate"), if left.is_none() { Sense::click() } else { Sense::hover() });
        let (fill, ink) = match left {
            Some(wait) => {
                ui.ctx().request_repaint_after(wait);
                (Color32::from_gray(0x60), Color32::from_gray(0xa0))
            }
            None if resp.hovered() => (GREEN_HOVER, Color32::WHITE),
            None => (GREEN, Color32::WHITE),
        };
        ui.painter().rect_filled(go, 0.0, fill);
        let font = qt::bold(ui);
        ui.painter().text(go.center(), egui::Align2::CENTER_CENTER, "Generate", font, ink);

        let q = qt::p();
        let split = |r: Rect| {
            let c = qt::columns(r, &[None, Some(150.0)], 6.0);
            (c[0], c[1])
        };
        let (l, f) = split(rows.row(ROW));
        qt::label(ui, l, "Map Size:", q.text);
        let mut size = SIZES.iter().position(|s| *s == p.world_width).unwrap_or(1);
        if qt::combo(ui, f, id("size"), &mut size, &SIZE_NAMES) {
            (p.world_width, p.world_height) = (SIZES[size], SIZES[size]);
        }
        for (label, key, v, (min, max), step) in [
            ("Target Rooms:", "rooms", &mut p.room_count, limits::ROOM_COUNT, 1),
            ("Min Room Size:", "min", &mut p.min_room, limits::MIN_ROOM, 64),
            ("Max Room Size:", "max", &mut p.max_room, limits::MAX_ROOM, 64),
        ] {
            let (l, f) = split(rows.row(ROW));
            qt::label(ui, l, label, q.text);
            qt::spin(ui, f, id(key), v, min, max, step, "");
        }
        let (l, f) = split(rows.row(ROW));
        qt::label(ui, l, "Wall Texture:", q.text);
        ui.put(f, egui::TextEdit::singleline(&mut p.wall_tex).id(id("wall")).vertical_align(egui::Align::Center))
            .on_hover_text("A file of assets/textures; default.png where there is none of that name");
        qt::check(ui, rows.row(ROW), id("random wall"), &mut p.random_wall_texture, "Random Wall Texture");
        qt::check(ui, rows.row(ROW), id("random floor"), &mut p.random_floor_texture, "Random Floor Texture");
        for (label, key, on, v, (min, max)) in [
            ("Spawn Monsters", "monsters", &mut p.spawn_monsters, &mut p.monster_count, limits::MONSTER_COUNT),
            ("Spawn Health", "health", &mut p.spawn_health, &mut p.health_count, limits::HEALTH_COUNT),
            ("Steps", "steps", &mut p.enable_floors, &mut p.floor_room_count, limits::FLOOR_ROOM_COUNT),
        ] {
            let (l, f) = split(rows.row(ROW));
            qt::check(ui, l, id(key), on, label);
            qt::spin(ui, f, id(key).with("n"), v, min, max, 1, "");
        }
        left.is_none() && resp.clicked()
    }
}
