//! A monster's Customise Sprites window (`MonsterCustomiseDialog`), and a
//! key door's key: what it is linked to, and the way to it.

use crate::forms_ui::FormState;
use crate::props_ui::group_in;
use crate::qt::ShowDialog;
use egui::{vec2, Color32, RichText, Stroke};
use fio_app::forms;
use fio_json::{Map, Value};

const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

/// The Customise Sprites window: its fields until OK.
#[derive(Clone)]
pub(crate) struct Customise {
    paths: [String; 4],
    size: [i64; 2],
    /// A file named that is not there, asked about before saving.
    missing: Option<String>,
}

const SLOTS: [(&str, &str, &str); 4] = [
    ("custom_idle", "Idle PNG", "Default  (monster_type / idle.png)"),
    ("custom_shoot", "Shoot PNG", "Default  (monster_type / shoot.png)"),
    ("custom_dead", "Dead PNG", "Default  (monster_type / dead.png)"),
    ("sprite_2d", "Sprite PNG", "Default  (assets/sprites/monster.png)"),
];

/// `MONSTER_SPRITE_SIZES`.
fn default_size(p: &Map) -> [i64; 2] {
    match forms::text_of(p, "monster_type", "human").as_str() {
        "human" => [128, 192],
        "flying" => [160, 160],
        _ => [128, 128],
    }
}

/// A button drawn in `ink` over `fill`, with a border of its own.
fn tinted(ui: &mut egui::Ui, text: &str, enabled: bool, fill: Color32, ink: Color32, edge: Color32) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).color(ink)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(0.0);
    ui.add_enabled(enabled, b)
}

/// A read-only path with Browse... and a clear button; what was chosen.
#[allow(clippy::too_many_arguments)]
fn path_row(ui: &mut egui::Ui, st: &mut FormState, slot: &'static str, current: &str, dir: &str, hint: &str) -> Option<String> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        let mut shown = current;
        let w = (ui.available_width() - 150.0).max(160.0);
        ui.add(egui::TextEdit::singleline(&mut shown).desired_width(w).hint_text(hint));
        let browse = ui.add(egui::Button::new("Browse…").min_size(vec2(80.0, 0.0)));
        if browse.clicked() {
            st.assets.insert(slot, forms::project_assets(&st.root, dir, &["png"]));
        }
        let files = st.assets.get(slot).map_or(&[][..], Vec::as_slice);
        egui::Popup::menu(&browse).id(ui.make_persistent_id(("path", slot))).show(|ui| {
            if files.is_empty() {
                ui.label(format!("No PNG files under {dir}"));
            }
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for f in files {
                    if ui.selectable_label(f == current, f.as_str()).clicked() {
                        chosen = Some(f.clone());
                        ui.close();
                    }
                }
            });
        });
        let clear = ui.add(egui::Button::new("X").min_size(vec2(28.0, 0.0)));
        if clear.on_hover_text("Clear: use the default sprite").clicked() {
            chosen = Some(String::new());
        }
    });
    chosen
}

/// `_update_door_key_link`.
pub(crate) fn door_key(ui: &mut egui::Ui, enabled: bool, b: &Map, st: &mut FormState) {
    ui.label("");
    let key = forms::text_of(b, "door_key_name", "");
    let (text, colour) = match &st.key {
        _ if key.is_empty() => ("Warning: No key name set".to_string(), Color32::from_rgb(0xFF, 0x88, 0x00)),
        Some(line) => (line.clone(), Color32::from_rgb(0x88, 0xFF, 0x88)),
        None => (format!("Warning: No key collection named '{key}' found in map"), Color32::from_rgb(0xFF, 0x44, 0x44)),
    };
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - 4.0).max(200.0));
        ui.add_enabled(enabled, egui::Label::new(RichText::new(text).color(colour)).wrap());
    });
    if st.key.is_some() && !key.is_empty() {
        ui.end_row();
        ui.label("");
        let green = Color32::from_rgb(0x88, 0xFF, 0x88);
        let r = tinted(ui, "Select Key Prop", enabled, Color32::from_rgb(0x2a, 0x5a, 0x2a), green, Color32::from_rgb(0x44, 0xAA, 0x44));
        if r.on_hover_text("Select the Prop that opens this door").clicked() {
            st.key_action = true;
        }
    }
}

/// "Customise Sprites..." and its window.
pub(crate) fn row(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    ui.label("");
    let r = tinted(ui, "Customise Sprites…", enabled, Color32::from_rgb(0x3c, 0x3f, 0x41), ORANGE, ORANGE);
    if r.on_hover_text("Assign custom idle / shoot / dead PNGs and billboard size").clicked() {
        let d = default_size(b);
        let size = ["sprite_width", "sprite_height"].map(|k| b.get(k).and_then(Value::as_f64).map(|v| v as i64));
        st.customise = Some(Customise {
            paths: SLOTS.map(|(k, _, _)| forms::text_of(b, k, "")),
            size: [size[0].unwrap_or(d[0]).clamp(16, 1024), size[1].unwrap_or(d[1]).clamp(16, 1024)],
            missing: None,
        });
    }
    customise(ui, b, st);
}

/// `MonsterCustomiseDialog`: nothing is written until OK.
fn customise(ui: &mut egui::Ui, b: &mut Map, st: &mut FormState) {
    let Some(mut c) = st.customise.take() else { return };
    let (mut open, mut save, mut close) = (true, false, false);
    let window = egui::Window::new("Customise Monster Sprites").collapsible(false).resizable(false).open(&mut open);
    window.show_dialog(ui.ctx(), |ui| {
        ui.set_width(520.0);
        if let Some(path) = c.missing.clone() {
            ui.label(format!(
                "The file could not be found on disk:\n  {path}\n\nThe default sprite is drawn while this file is missing. Save anyway?"
            ));
            ui.horizontal(|ui| {
                save = ui.button("Yes").clicked();
                if ui.button("No").clicked() {
                    c.missing = None;
                }
            });
            return;
        }
        let grid = |ui: &mut egui::Ui, id: &str, body: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Grid::new(("customise", id)).num_columns(2).spacing(vec2(8.0, 8.0)).min_col_width(80.0).show(ui, |ui| body(ui));
        };
        group_in(ui, "Sprite Frames: Eight Facing Directions", ORANGE, |ui| {
            grid(ui, "frames", &mut |ui| {
                for (i, (key, label, hint)) in SLOTS.iter().enumerate().take(3) {
                    ui.label(format!("{label}:"));
                    if let Some(v) = path_row(ui, st, key, &c.paths[i], "assets/sprites/monsters", hint) {
                        c.paths[i] = v;
                    }
                    ui.end_row();
                }
            });
        });
        group_in(ui, "2D View Sprite", ORANGE, |ui| {
            grid(ui, "2d", &mut |ui| {
                let (key, label, hint) = SLOTS[3];
                ui.label(format!("{label}:"));
                if let Some(v) = path_row(ui, st, key, &c.paths[3], "assets/sprites", hint) {
                    c.paths[3] = v;
                }
                ui.end_row();
            });
            ui.label(RichText::new("The icon shown in the 2D editor views only. Does not affect the 3D billboard.").small().weak());
        });
        group_in(ui, "3D Billboard Size", ORANGE, |ui| {
            grid(ui, "size", &mut |ui| {
                for (i, label) in ["Width", "Height"].into_iter().enumerate() {
                    ui.label(format!("{label}:"));
                    ui.add(egui::DragValue::new(&mut c.size[i]).range(16..=1024).speed(2.0).suffix(" px"))
                        .on_hover_text(format!("Billboard {} in the 3D view", label.to_lowercase()));
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        ui.label(
            "Sprites must be PNG files inside  assets/sprites/monsters/\n\
             Idle and attack sets use name_1.png through name_8.png; select any view.\n\
             1 = front, 3 = left, 5 = back, 7 = right; the other views are diagonals.\n\
             Missing views use the matching built-in direction. Death uses one image.",
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Reset to Defaults").clicked() {
                c.paths = Default::default();
                c.size = default_size(b);
            }
            ui.add_space((ui.available_width() - 130.0).max(0.0));
            if ui.add(egui::Button::new("OK").min_size(vec2(56.0, 0.0))).clicked() {
                c.missing = c.paths.iter().find(|p| !p.is_empty() && !st.root.join(p).is_file()).cloned();
                save = c.missing.is_none();
            }
            close = ui.add(egui::Button::new("Cancel").min_size(vec2(56.0, 0.0))).clicked();
        });
    });
    if save {
        for ((key, _, _), path) in SLOTS.iter().zip(&c.paths) {
            if path.is_empty() {
                b.remove(*key);
            } else {
                b.insert(*key, Value::Str(path.clone()));
            }
        }
        b.insert("sprite_width", Value::Int(c.size[0]));
        b.insert("sprite_height", Value::Int(c.size[1]));
    } else if open && !close {
        st.customise = Some(c);
    }
}
