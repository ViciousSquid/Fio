//! The property page's rows that are more than a value: preview buttons,
//! the eye beside a radius, "Leaves flames behind", a key door's key, a
//! LevelChanger's Destination Spawn, the HD Sky section and a monster's
//! Customise Sprites window. What reaches beyond the object on show is
//! asked for in [`Wants`]; `props_ui` does it.

use crate::forms_ui::{combo_tip, label_cell, put, tip, FormState};
use crate::props_ui::{check, disclosure, group_in};
use crate::qt::ShowDialog;
use egui::{pos2, vec2, Color32, RichText, Sense, Stroke, StrokeKind};
use fio_app::forms::{self, Eye, Field, Preview};
use fio_app::hd_sky_form::{self as hd, LOOKS};
use fio_json::{Map, Value};
use fio_sim::hd_sky::Kind;

const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

/// What the page's rows know of the world around the object, read when the
/// page is built and after every edit.
#[derive(Default)]
pub(crate) struct Around {
    /// The preview running on this object.
    pub previewing: Option<Preview>,
    /// The radii shown for this object (blast, hearing).
    pub eyes: [bool; 2],
    /// The spawner that leaves flames: its name and its fires' picture.
    pub flames: Option<(String, String)>,
    /// A key door's key ("Linked to: ..."), or none in the map.
    pub key: Option<String>,
    /// The LevelChanger's target map's starts, and the target read for.
    pub starts: Vec<String>,
    pub target: Option<String>,
    /// The HD sky values PlayerStarts other than the primary hold.
    pub hd_rest: Map,
}

/// What a row asked for this frame.
#[derive(Default)]
pub(crate) struct Wants {
    /// A preview's button was pressed (start or stop it).
    pub preview: Option<Preview>,
    /// An eye was pressed: show or hide that radius.
    pub eye: Option<(Eye, bool)>,
    pub flames: Option<Flames>,
    /// "Select Key Prop".
    pub key: bool,
}

pub(crate) enum Flames {
    Add,
    Remove,
    Select,
    Fires(&'static str),
}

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

/// `QToolButton` with the eye: checked, it is `on` coloured.
fn eye_button(ui: &mut egui::Ui, on: bool, enabled: bool, colour: Color32) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 24.0), sense);
    let fill = if on {
        colour
    } else if resp.hovered() && enabled {
        Color32::from_rgb(0x5a, 0x7a, 0x82)
    } else {
        Color32::from_rgb(0x42, 0x5f, 0x5d)
    };
    let p = ui.painter();
    p.rect_filled(r, 0.0, fill);
    p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_gray(0x55)), StrokeKind::Inside);
    let ink = if enabled { Color32::WHITE } else { Color32::from_gray(0x80) };
    let c = r.center();
    let lid = |up: f32| -> Vec<egui::Pos2> {
        (0..=12)
            .map(|i| {
                let t = i as f32 / 12.0;
                pos2(c.x - 8.0 + 16.0 * t, c.y - up * 5.5 * (t * std::f32::consts::PI).sin())
            })
            .collect()
    };
    p.add(egui::Shape::line(lid(1.0), Stroke::new(1.5, ink)));
    p.add(egui::Shape::line(lid(-1.0), Stroke::new(1.5, ink)));
    p.circle_filled(c, 2.6, ink);
    resp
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
        if browse.clicked() || !st.assets.contains_key(slot) {
            st.assets.insert(slot, forms::asset_files(&st.root, dir, &["png"]));
        }
        let files = &st.assets[slot];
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
        let clear = ui.add(egui::Button::new("✕").min_size(vec2(28.0, 0.0)));
        if clear.on_hover_text("Clear: use the default sprite").clicked() {
            chosen = Some(String::new());
        }
    });
    chosen
}

/// Draw `f`; false when it is not one of these.
pub(crate) fn row(ui: &mut egui::Ui, f: &Field, enabled: bool, b: &mut Map, st: &mut FormState, refused: &mut Vec<String>) -> bool {
    match *f {
        Field::Range { key, label, lo, hi, default, decimals, suffix, tip: t } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default).clamp(lo, hi);
            let mut pos = (v * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let range = (lo * 100.0).round() as i64..=(hi * 100.0).round() as i64;
                let r = ui.add_enabled(enabled, egui::Slider::new(&mut pos, range).show_value(false));
                let mut v = v;
                let mut changed = tip(r, t).changed();
                if changed {
                    v = pos as f64 / 100.0;
                }
                // The value may be typed too.
                let d = ui.add_enabled(
                    enabled,
                    egui::DragValue::new(&mut v).range(lo..=hi).speed((hi - lo) / 400.0).fixed_decimals(decimals).suffix(suffix),
                );
                changed |= tip(d, t).changed();
                if changed {
                    put(st.thing, b, key, Value::Float((v * 100.0).round() / 100.0), refused);
                }
            });
        }
        Field::EyeSpin { spin, eye, tip: t } => {
            let Field::Spin { key, label, min, max, suffix, default, store, tip: help, .. } = *spin else { return true };
            label_cell(ui, label, enabled);
            ui.horizontal(|ui| {
                let mut v = forms::number(b, key, default).round().clamp(min, max);
                let r = ui.add_enabled(enabled, egui::DragValue::new(&mut v).range(min..=max).speed(1.0).fixed_decimals(0).suffix(suffix));
                if tip(r, help).changed() {
                    let v = v.round();
                    let value = if store == forms::Store::Int { Value::Int(v as i64) } else { Value::Float(v) };
                    put(st.thing, b, key, value, refused);
                }
                let (i, colour) = match eye {
                    Eye::Blast => (0, Color32::from_rgb(0xB3, 0x47, 0x00)),
                    Eye::Hearing => (1, ORANGE),
                };
                let on = st.around.eyes[i];
                if eye_button(ui, on, enabled, colour).on_hover_text(t).clicked() {
                    st.wants.eye = Some((eye, !on));
                }
            });
        }
        Field::Preview(p) => {
            label_cell(ui, if p == Preview::Explosion { "Explosion" } else { "" }, enabled);
            // The shake and the explosion are over by themselves.
            let on = st.around.previewing == Some(p) && !matches!(p, Preview::Shake | Preview::Explosion);
            let fill = if on { Color32::from_rgb(0x8a, 0x2f, 0x2f) } else { Color32::from_rgb(0x3c, 0x3f, 0x41) };
            if tinted(ui, p.text(on), enabled, fill, Color32::WHITE, ORANGE).on_hover_text(p.tip()).clicked() {
                st.wants.preview = Some(p);
            }
        }
        Field::BurnsAgain => {
            ui.label("");
            let kind = forms::text_of(b, "effect_type", "FIRE").to_uppercase();
            let label =
                if kind == "FIRE" { "Burns again after exploding".to_string() } else { format!("Back to {kind} after exploding") };
            let on = forms::flag(b, "return_after_explosion", true);
            let t = "When sent Explode, play the explosion and then go back to this type (a FIRE burns again). Off: it becomes an EXPLOSION for good.";
            if check(ui, &label, on, enabled).on_hover_text(t).clicked() && enabled {
                put(st.thing, b, "return_after_explosion", Value::Bool(!on), refused);
            }
        }
        Field::Flames(what) => {
            ui.label("");
            let linked = st.around.flames.clone();
            let t = format!(
                "When {what} explodes, fires are left burning around where it was: a LogicSpawner wired to its OnExplode \
                 output, added for you (and removed again when this is unticked)."
            );
            if check(ui, "Leaves flames behind", linked.is_some(), enabled).on_hover_text(t).clicked() && enabled {
                st.wants.flames = Some(if linked.is_some() { Flames::Remove } else { Flames::Add });
            }
            if let Some((name, fire)) = linked {
                ui.end_row();
                ui.label("");
                let r = ui.add_enabled(enabled, egui::Button::new(format!("Select fire spawner ({name})")));
                if r.on_hover_text("Select the LogicSpawner that scatters the fires, to adjust it like any entity.").clicked() {
                    st.wants.flames = Some(Flames::Select);
                }
                ui.end_row();
                label_cell(ui, "Fires", enabled);
                let labels = forms::FIRE_VARIANTS.map(|(l, _)| l);
                let mut idx = forms::FIRE_VARIANTS.iter().position(|(_, p)| *p == fire).unwrap_or(0);
                if combo_tip(ui, "flames-fire", 110.0, &mut idx, &labels, enabled, "Which fire the explosion's fire spawner scatters.") {
                    st.wants.flames = Some(Flames::Fires(forms::FIRE_VARIANTS[idx].1));
                }
            }
        }
        Field::DoorKey => {
            ui.label("");
            let key = forms::text_of(b, "door_key_name", "");
            let (text, colour) = match &st.around.key {
                _ if key.is_empty() => ("Warning: No key name set".to_string(), Color32::from_rgb(0xFF, 0x88, 0x00)),
                Some(line) => (line.clone(), Color32::from_rgb(0x88, 0xFF, 0x88)),
                None => (format!("Warning: No key collection named '{key}' found in map"), Color32::from_rgb(0xFF, 0x44, 0x44)),
            };
            ui.scope(|ui| {
                ui.set_max_width((ui.available_width() - 4.0).max(200.0));
                ui.add_enabled(enabled, egui::Label::new(RichText::new(text).color(colour)).wrap());
            });
            if st.around.key.is_some() && !key.is_empty() {
                ui.end_row();
                ui.label("");
                let green = Color32::from_rgb(0x88, 0xFF, 0x88);
                let r = tinted(ui, "Select Key Prop ▸", enabled, Color32::from_rgb(0x2a, 0x5a, 0x2a), green, Color32::from_rgb(0x44, 0xAA, 0x44));
                if r.on_hover_text("Select the Prop that opens this door").clicked() {
                    st.wants.key = true;
                }
            }
        }
        Field::DestinationSpawn => {
            label_cell(ui, "Destination Spawn", enabled);
            let target = forms::text_of(b, "target_map", "");
            if st.around.target.as_ref() != Some(&target) {
                st.around.starts = fio_app::page_data::target_starts(&st.root, &target);
                st.around.target = Some(target);
            }
            let current = forms::text_of(b, "destination_spawn", "");
            let choices = fio_app::page_data::destination_choices(&st.around.starts, &current);
            let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
            let mut idx = choices.iter().position(|(_, v)| *v == current).unwrap_or(0);
            let t = "The PlayerStart the player arrives at in the target map: its primary start, or one by name.";
            if combo_tip(ui, "destination", 220.0, &mut idx, &labels, enabled, t) {
                put(st.thing, b, "destination_spawn", Value::Str(choices[idx].1.clone()), refused);
            }
        }
        Field::CustomiseSprites => {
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
        _ => return false,
    }
    true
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

/// The HD Sky section (`build_hd_sky_section`).
pub(crate) fn hd_sky(ui: &mut egui::Ui, enabled: bool, p: &mut Map, st: &mut FormState) {
    if !st.primary_start {
        return;
    }
    let now = hd::shown(p, &st.around.hd_rest);
    // Open where the map has an HD sky of its own.
    let open = *st.revealed.entry("hd-sky").or_insert(!now.stored.is_empty());
    ui.add_space(4.0);
    if disclosure(ui, "HD Sky", open).clicked() {
        st.revealed.insert("hd-sky", !open);
    }
    if !open {
        return;
    }
    let mut set: Option<(&'static str, Option<Value>)> = None;
    ui.indent("hd-sky", |ui| {
        ui.add(egui::Label::new(RichText::new(hd::NOTE).color(Color32::from_rgb(0x9a, 0xa0, 0xa6))).wrap());
        egui::Grid::new("hd-sky-rows").num_columns(2).spacing(vec2(8.0, 6.0)).min_col_width(crate::props_ui::LABEL_W).show(ui, |ui| {
            for look in LOOKS.iter().filter(|l| now.row(l)) {
                let Some(f) = fio_sim::hd_sky::field(look.key) else { continue };
                tip(ui.add_enabled(enabled, egui::Label::new(format!("{}:", look.label))), look.tip);
                match f.kind {
                    Kind::Choice => {
                        let labels = hd::SKIES.map(|(_, l)| l);
                        let mut idx = hd::SKIES.iter().position(|(k, _)| *k == now.sky).unwrap_or(0);
                        if combo_tip(ui, "hd-sky-mode", 250.0, &mut idx, &labels, enabled, look.tip) {
                            set = Some((look.key, Some(Value::Str(hd::SKIES[idx].0.into()))));
                        }
                    }
                    Kind::Bool => {
                        if tip(check(ui, "", now.sun, enabled), look.tip).clicked() && enabled {
                            set = Some((look.key, Some(Value::Bool(!now.sun))));
                        }
                    }
                    Kind::Float => {
                        let mut v = now.number(look.key);
                        let decimals = if look.step < 1.0 { (-look.step.log10()).ceil() as usize } else { 1 };
                        let d = egui::DragValue::new(&mut v).range(f.low..=f.high).speed(look.step * 0.25).fixed_decimals(decimals);
                        if tip(ui.add_enabled(enabled, d), look.tip).changed() {
                            let q = 10f64.powi(decimals as i32);
                            set = Some((look.key, Some(Value::Float((v * q).round() / q))));
                        }
                    }
                    Kind::Colour => {
                        ui.horizontal(|ui| {
                            let shown = now.colour(look.key);
                            let mut rgb = shown.unwrap_or([255, 244, 220]);
                            let before = rgb;
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size = vec2(100.0, 24.0);
                                ui.add_enabled_ui(enabled, |ui| egui::color_picker::color_edit_button_srgb(ui, &mut rgb));
                            });
                            if rgb != before {
                                let list = rgb.iter().map(|c| Value::Int(i64::from(*c))).collect();
                                set = Some((look.key, Some(Value::Array(list))));
                            }
                            let none = matches!(f.default, fio_sim::hd_sky::Default::None);
                            let text = if none { "From atmosphere" } else { "Default" };
                            let stored = now.stored.contains_key(look.key);
                            if ui.add_enabled(enabled && stored, egui::Button::new(text)).clicked() {
                                set = Some((look.key, None));
                            }
                        });
                    }
                }
                ui.end_row();
            }
        });
    });
    if let Some((key, v)) = set {
        hd::store(p, &st.around.hd_rest, key, v);
    }
}
