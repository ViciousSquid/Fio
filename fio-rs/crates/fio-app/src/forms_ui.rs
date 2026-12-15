//! Drawing a brush tab's [`Field`]s (`fio_app::forms`) as Python's
//! `QFormLayout`s and group boxes, against the page's working copy of the
//! brush. A control writes the copy at once (through `forms::set`, so
//! Python's side effects come with it); the page sends what changed as
//! editor commands once the mouse is up and no field is being typed in.

use crate::props_ui::{check, group_in};
use egui::{vec2, Sense};
use fio_app::forms::{self, Field, Store};
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use std::collections::HashMap;

/// What a page keeps for its fields between frames.
#[derive(Default)]
pub(crate) struct FormState {
    /// Text being typed, by field (`key` or `key#i`).
    pub bufs: HashMap<String, String>,
    /// The path node names, `(none)` first.
    pub path_nodes: Vec<String>,
    /// A physics brush's (density, mass): the mass is solved again only
    /// when the density changed.
    pub mass: Option<(f64, f64)>,
    /// The fields are an entity's properties (`forms::set_thing`), not a
    /// brush.
    pub thing: bool,
    /// An entity page's path nodes and cutscene files.
    pub lists: forms::Lists,
    /// The entity's own name (a path node is not its own Next Node).
    pub own_name: String,
    /// Where the entity is (a mover's offset is taken from it).
    pub pos: [f64; 3],
    /// The Fio root (asset lists).
    pub root: std::path::PathBuf,
    /// A checkbox that only shows rows ("Attach to Mover", "Follow Path"):
    /// ticked or not, kept while the page shows the same object.
    pub revealed: HashMap<&'static str, bool>,
    /// The files an asset field's Browse... lists, read when it opens.
    pub assets: HashMap<&'static str, Vec<String>>,
    /// A portal page's other portals' names, in things order.
    pub portals: Vec<String>,
    /// "Select ->" asked for the portal of this name.
    pub select: Option<String>,
}

/// One drawable row, or a group, after `When` / `Enabled` are resolved.
enum Item<'a> {
    Row(&'a Field, bool),
    Group(&'a Field, bool),
}

fn flatten<'a>(fields: &'a [Field], b: &Map, enabled: bool, out: &mut Vec<Item<'a>>) {
    for f in fields {
        match f {
            Field::When { cond, fields } => {
                if cond.holds(b) {
                    flatten(fields, b, enabled, out);
                }
            }
            Field::Enabled { cond, fields } => flatten(fields, b, enabled && cond.holds(b), out),
            Field::Rows(fields) => flatten(fields, b, enabled, out),
            Field::Group { .. } => out.push(Item::Group(f, enabled)),
            _ => out.push(Item::Row(f, enabled)),
        }
    }
}

/// Draw `fields`; refusals (a colour on a trigger ...) are returned.
pub(crate) fn draw(ui: &mut egui::Ui, salt: &str, fields: &[Field], b: &mut Map, st: &mut FormState) -> Vec<String> {
    let mut refused = Vec::new();
    let snapshot = b.clone();
    let mut items = Vec::new();
    flatten(fields, &snapshot, true, &mut items);
    let mut run: Vec<(&Field, bool)> = Vec::new();
    let mut n = 0;
    let flush = |ui: &mut egui::Ui, run: &mut Vec<(&Field, bool)>, b: &mut Map, st: &mut FormState, refused: &mut Vec<String>, n: &mut usize| {
        if run.is_empty() {
            return;
        }
        *n += 1;
        egui::Grid::new((salt, *n)).num_columns(2).spacing(vec2(8.0, 6.0)).min_col_width(crate::props_ui::LABEL_W).show(ui, |ui| {
            for (f, enabled) in run.drain(..) {
                row(ui, f, enabled, b, st, refused);
                ui.end_row();
            }
        });
    };
    for item in items {
        match item {
            Item::Row(f, e) => run.push((f, e)),
            Item::Group(Field::Group { title, colour, fields }, enabled) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                let colour = egui::Color32::from_rgb(colour[0], colour[1], colour[2]);
                let inner_salt = format!("{salt}/{title}");
                ui.add_enabled_ui(enabled, |ui| {
                    group_in(ui, title, colour, |ui| {
                        refused.extend(draw(ui, &inner_salt, fields, b, st));
                    });
                });
            }
            Item::Group(..) => {}
        }
    }
    flush(ui, &mut run, b, st, &mut refused, &mut n);
    refused
}

fn label_cell(ui: &mut egui::Ui, text: &str, enabled: bool) {
    if text.is_empty() {
        ui.label("");
    } else {
        ui.add_enabled(enabled, egui::Label::new(format!("{text}:")));
    }
}

fn tip(r: egui::Response, tip: &str) -> egui::Response {
    if tip.is_empty() {
        r
    } else {
        r.on_hover_text(tip)
    }
}

fn combo(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, idx: &mut usize, labels: &[&str], enabled: bool) -> bool {
    combo_tip(ui, id, width, idx, labels, enabled, "")
}

fn combo_tip(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, idx: &mut usize, labels: &[&str], enabled: bool, t: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    tip(resp, t);
    let id = ui.make_persistent_id(id);
    ui.add_enabled_ui(enabled, |ui| crate::qt::combo(ui, r, id, idx, labels)).inner
}

fn put(thing: bool, b: &mut Map, key: &str, v: Value, refused: &mut Vec<String>) {
    if thing {
        forms::set_thing(b, key, v);
    } else if let Err(why) = forms::set(b, key, v) {
        refused.push(why);
    }
}

/// An editable pick list: `names[0]` is "(none)" (stored ""); the current
/// value is added when it is none of them, `missing` after it.
fn pick(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, current: &str, names: &[String], missing: &str, enabled: bool, t: &str) -> Option<String> {
    let mut shown: Vec<String> = names.to_vec();
    if !current.is_empty() && !names.iter().any(|n| n == current) {
        shown.push(format!("{current}{missing}"));
    }
    let labels: Vec<&str> = shown.iter().map(String::as_str).collect();
    let mut idx = if current.is_empty() {
        0
    } else {
        names.iter().position(|n| n == current).unwrap_or(shown.len() - 1)
    };
    let before = idx;
    let w = (ui.available_width() - 4.0).clamp(140.0, 260.0);
    if combo_tip(ui, id, w, &mut idx, &labels, enabled, t) && idx != before {
        return Some(if idx == 0 { String::new() } else if idx < names.len() { names[idx].clone() } else { current.to_string() });
    }
    None
}

/// A text field holding `initial` until edited; `Some(text)` when editing
/// ends.
#[allow(clippy::too_many_arguments)]
fn text_field(
    ui: &mut egui::Ui,
    st: &mut FormState,
    slot: String,
    initial: impl FnOnce() -> String,
    width: f32,
    hint: &str,
    enabled: bool,
    t: &str,
) -> Option<String> {
    let buf = st.bufs.entry(slot).or_insert_with(initial);
    let r = tip(ui.add_enabled(enabled, egui::TextEdit::singleline(buf).desired_width(width).hint_text(hint)), t);
    r.lost_focus().then(|| buf.clone())
}

fn row(ui: &mut egui::Ui, f: &Field, enabled: bool, b: &mut Map, st: &mut FormState, refused: &mut Vec<String>) {
    let wide = (ui.available_width() - 4.0).max(280.0);
    match *f {
        Field::Check { key, label, default, invert, tip: t } => {
            ui.label("");
            let on = forms::flag(b, key, default) != invert;
            if tip(check(ui, label, on, enabled), t).clicked() && enabled {
                put(st.thing, b, key, Value::Bool(on == invert), refused);
            }
        }
        Field::Choice { key, label, items, default, tip: t } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, default);
            let mut idx = items
                .iter()
                .position(|(s, shown)| s.eq_ignore_ascii_case(current.trim()) || *shown == current)
                .or_else(|| items.iter().position(|(s, _)| *s == default))
                .unwrap_or(0);
            let shown: Vec<&str> = items.iter().map(|(_, s)| *s).collect();
            let w = shown.iter().map(|s| s.len()).max().unwrap_or(4) as f32 * 8.0 + 48.0;
            if combo_tip(ui, ("choice", key), w.max(110.0), &mut idx, &shown, enabled, t) {
                put(st.thing, b, key, Value::Str(items[idx].0.into()), refused);
            }
        }
        Field::Nearest { key, label, items, default, tip: t } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default);
            let mut idx = (0..items.len())
                .min_by(|a, c| (items[*a].1 - v).abs().total_cmp(&(items[*c].1 - v).abs()))
                .unwrap_or(0);
            let shown: Vec<&str> = items.iter().map(|(s, _)| *s).collect();
            if combo_tip(ui, ("nearest", key), 110.0, &mut idx, &shown, enabled, t) {
                put(st.thing, b, key, Value::Float(items[idx].1), refused);
            }
        }
        Field::Line { key, label, placeholder, tip: t } => {
            label_cell(ui, label, enabled);
            let initial = || forms::text_of(b, key, "");
            if let Some(text) = text_field(ui, st, key.to_string(), initial, wide, placeholder, enabled, t) {
                put(st.thing, b, key, Value::Str(text.trim().to_string()), refused);
            }
        }
        Field::Number { key, label, default } => {
            label_cell(ui, label, enabled);
            let initial = || match b.get(key) {
                None => py_str(&Value::Float(default)),
                Some(v) => py_str(v),
            };
            if let Some(text) = text_field(ui, st, key.to_string(), initial, wide, "", enabled, "") {
                let v = if text.trim().is_empty() { Some(default) } else { text.trim().parse::<f64>().ok() };
                if let Some(v) = v {
                    put(st.thing, b, key, Value::Float(v), refused);
                }
            }
        }
        Field::Spin { key, label, min, max, step, decimals, suffix, default, store, tip: t } => {
            label_cell(ui, label, enabled);
            let mut v = forms::number(b, key, default).clamp(min, max);
            let r = ui.add_enabled(
                enabled,
                egui::DragValue::new(&mut v).range(min..=max).speed(step * 0.25).fixed_decimals(decimals).suffix(suffix),
            );
            if tip(r, t).changed() {
                let value = match store {
                    Store::Int => Value::Int(v.round() as i64),
                    // A QDoubleSpinBox's value has its decimals.
                    Store::Float => {
                        let f = 10f64.powi(decimals as i32);
                        Value::Float((v * f).round() / f)
                    }
                };
                put(st.thing, b, key, value, refused);
            }
        }
        Field::Slider { key, label, lo, hi, scale, default, decimals, tip: t } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default);
            let mut pos = ((v * scale).round() as i64).clamp(lo, hi);
            ui.horizontal(|ui| {
                let r = ui.add_enabled(enabled, egui::Slider::new(&mut pos, lo..=hi).show_value(false));
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / scale), refused);
                }
                ui.label(format!("{:.*}", decimals, forms::number(b, key, default)));
            });
        }
        Field::Vec3 { key, label, default } => {
            label_cell(ui, label, enabled);
            let v = forms::vec3(b, key, default);
            let mut done = false;
            ui.horizontal(|ui| {
                for (i, axis) in ["X:", "Y:", "Z:"].iter().enumerate() {
                    ui.add_enabled(enabled, egui::Label::new(*axis));
                    let initial = || py_str(&Value::Float(v[i]));
                    done |= text_field(ui, st, format!("{key}#{i}"), initial, 52.0, "", enabled, "").is_some();
                }
            });
            if done {
                let mut out = v;
                for (i, o) in out.iter_mut().enumerate() {
                    if let Some(x) = st.bufs.get(&format!("{key}#{i}")).and_then(|t| t.trim().parse::<f64>().ok()) {
                        *o = x;
                    }
                }
                if out != v {
                    put(st.thing, b, key, forms::floats(out), refused);
                }
            }
        }
        Field::Colour { key, label, default } => {
            label_cell(ui, label, enabled);
            let c = forms::colour_of(b, key, default);
            let mut rgb = [c[0] as f32, c[1] as f32, c[2] as f32];
            let r = ui.add_enabled_ui(enabled, |ui| egui::color_picker::color_edit_button_rgb(ui, &mut rgb)).inner;
            if r.changed() {
                put(st.thing, b, key, forms::floats([rgb[0] as f64, rgb[1] as f64, rgb[2] as f64]), refused);
            }
        }
        Field::BrushColour { label, reset, tip: t } => {
            label_cell(ui, label, enabled);
            let c = forms::brush_colour(b);
            let mut rgb = [c[0] as f32, c[1] as f32, c[2] as f32];
            ui.horizontal(|ui| {
                let r = ui.add_enabled_ui(enabled, |ui| egui::color_picker::color_edit_button_rgb(ui, &mut rgb)).inner;
                if tip(r, t).changed() {
                    put(st.thing, b, "colour", forms::floats([rgb[0] as f64, rgb[1] as f64, rgb[2] as f64]), refused);
                }
                if reset && ui.add_enabled(enabled, egui::Button::new("Reset")).on_hover_text("Reset to default grey").clicked() {
                    put(st.thing, b, "colour", forms::floats([0.8, 0.8, 0.8]), refused);
                }
            });
        }
        Field::Actors { key, default } => {
            ui.label("");
            let on = forms::actors(b, key, default);
            ui.vertical(|ui| {
                for (i, actor) in forms::ACTORS.iter().enumerate() {
                    let ticked = on.contains(actor);
                    if check(ui, forms::ACTOR_LABELS[i], ticked, enabled).on_hover_text(forms::actor_tip(i)).clicked() && enabled {
                        let list: Vec<Value> = forms::ACTORS
                            .iter()
                            .filter(|a| if *a == actor { !ticked } else { on.contains(a) })
                            .map(|a| Value::Str((*a).into()))
                            .collect();
                        put(st.thing, b, key, Value::Array(list), refused);
                    }
                }
            });
        }
        Field::PathNode { key, label } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            let mut names: Vec<&str> = if st.thing {
                std::iter::once("(none)").chain(st.lists.nodes.iter().map(|(n, _)| n.as_str())).collect()
            } else {
                st.path_nodes.iter().map(String::as_str).collect()
            };
            if names.is_empty() {
                names.push("(none)");
            }
            if !current.is_empty() && !names.contains(&current.as_str()) {
                names.push(current.as_str());
            }
            let mut idx = if current.is_empty() { 0 } else { names.iter().position(|n| *n == current).unwrap_or(0) };
            if combo(ui, ("path", key), wide.min(260.0), &mut idx, &names, enabled) {
                let v = if idx == 0 { String::new() } else { names[idx].to_string() };
                put(st.thing, b, key, Value::Str(v), refused);
            }
        }
        Field::Mass => {
            label_cell(ui, "Mass", enabled);
            let density = forms::number(b, "physics_density", 1.0);
            let solver = fio_geometry::brush::Solve;
            let mass = match st.mass {
                Some((d, m)) if d == density => m,
                _ => {
                    let m = fio_physics::brush_body::mass(b, &solver);
                    st.mass = Some((density, m));
                    m
                }
            };
            let mut kg = mass;
            let r = ui.add_enabled(
                enabled,
                egui::DragValue::new(&mut kg)
                    .range(fio_physics::brush_body::MIN_MASS..=1.0e7)
                    .speed(0.25)
                    .fixed_decimals(1)
                    .suffix(" kg"),
            );
            let r = r.on_hover_text(
                "What the brush weighs, in kilograms. It goes with the brush's size: resize the brush and its mass \
                 follows (a 64-unit cube weighs 20 kg). Setting it here makes the brush that much denser or lighter, \
                 and it goes on following its size. From 200 kg the player cannot push it: it pushes the player, and \
                 crushes one it pins.",
            );
            if r.changed() {
                fio_physics::brush_body::set_mass(b, &Value::Float(kg), &solver);
                st.mass = Some((forms::number(b, "physics_density", 1.0), kg));
            }
        }
        Field::Caustics => {
            label_cell(ui, "Caustics", enabled);
            let mode = forms::caustics_of(b);
            let mut idx = forms::CAUSTICS.iter().position(|c| *c == mode).unwrap_or(0);
            let reach = forms::caustic_reach(b);
            let strength = forms::caustic_strength(b);
            let changed = combo(ui, "caustics", 110.0, &mut idx, &forms::CAUSTICS_SHOWN, enabled);
            if changed {
                forms::set_caustics(b, forms::CAUSTICS[idx], reach, strength);
            }
            if forms::caustics_of(b) != "off" {
                ui.end_row();
                label_cell(ui, "Caustic Reach", enabled);
                let mut r = reach.round() as i64;
                ui.horizontal(|ui| {
                    let resp = ui.add_enabled(enabled, egui::Slider::new(&mut r, 16..=4096).show_value(false)).on_hover_text(
                        "How far the caustics reach from the water, in world units (a player is about 64 tall): above it \
                         for Top, out from its sides for Side. Full strength to half this, gone at it.",
                    );
                    if resp.changed() {
                        b.insert("caustic_reach", Value::Float(r as f64));
                    }
                    ui.label(format!("{:.0}", forms::caustic_reach(b)));
                });
                ui.end_row();
                label_cell(ui, "Caustic Strength", enabled);
                let mut s = (strength * 100.0).round() as i64;
                ui.horizontal(|ui| {
                    let resp = ui.add_enabled(enabled, egui::Slider::new(&mut s, 0..=800).show_value(false)).on_hover_text(
                        "How bright the caustics are: 1 is as they come, 0 none, up to 8 for bright water in a dark room.",
                    );
                    if resp.changed() {
                        b.insert("caustic_strength", Value::Float(s as f64 / 100.0));
                    }
                    ui.label(format!("{:.2}", forms::caustic_strength(b)));
                });
            }
        }
        Field::Flow => {
            ui.label("");
            let flowing = forms::flow_of(b);
            let speed = forms::flow_speed(b);
            ui.horizontal(|ui| {
                let r = check(ui, "Direction", flowing.is_some(), enabled).on_hover_text(
                    "Make the water flow: its waves, ripples, foam and caustics drift the way chosen beside it.\nOff: \
                     still water, exactly as before.",
                );
                if r.clicked() && enabled {
                    forms::set_flow(b, flowing.is_none(), flowing.unwrap_or("N"), speed);
                }
                if let Some(d) = flowing {
                    ui.add_space(10.0);
                    let mut idx = forms::FLOW_DIRECTIONS.iter().position(|x| *x == d).unwrap_or(0);
                    if combo(ui, "flow", 64.0, &mut idx, &forms::FLOW_DIRECTIONS, enabled) {
                        forms::set_flow(b, true, forms::FLOW_DIRECTIONS[idx], speed);
                    }
                }
            });
            if flowing.is_some() {
                ui.end_row();
                label_cell(ui, "Flow Speed", enabled);
                let mut s = speed.round() as i64;
                ui.horizontal(|ui| {
                    let resp = ui
                        .add_enabled(enabled, egui::Slider::new(&mut s, 1..=256).show_value(false))
                        .on_hover_text("How fast the water flows, in world units a second (a player is about 64 tall)");
                    if resp.changed() {
                        b.insert("water_flow_speed", Value::Float(s as f64));
                    }
                    ui.label(format!("{:.0}", forms::flow_speed(b)));
                });
            }
        }
        Field::Percent { key, label, default, tip: t } => {
            label_cell(ui, label, enabled);
            let mut pos = (forms::number(b, key, default).clamp(0.0, 1.0) * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(enabled, egui::Slider::new(&mut pos, 0..=100).show_value(false));
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / 100.0), refused);
                }
                ui.label(format!("{pos} %"));
            });
        }
        Field::Pick { key, label, items, tip: t } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            let names: Vec<String> = items.iter().map(|s| s.to_string()).collect();
            if let Some(v) = pick(ui, ("pick", key), current.trim(), &names, "", enabled, t) {
                put(st.thing, b, key, Value::Str(v), refused);
            }
        }
        Field::MonsterType => {
            label_cell(ui, "Monster Type", enabled);
            let current = forms::text_of(b, "monster_type", "human");
            let mut idx = forms::MONSTER_TYPES.iter().position(|t| *t == current).unwrap_or(0);
            if combo(ui, "monster_type", 130.0, &mut idx, &forms::MONSTER_TYPES, enabled) {
                put(st.thing, b, "monster_type", Value::Str(forms::MONSTER_TYPES[idx].into()), refused);
            }
            ui.end_row();
            label_cell(ui, "Variant", enabled);
            let kind = forms::text_of(b, "monster_type", "human");
            let variants = forms::monster_variants(&kind);
            let cur = forms::text_of(b, "variant", "<None>");
            let mut idx = variants.iter().position(|v| *v == cur).unwrap_or(0);
            let r = combo_tip(ui, "variant", 130.0, &mut idx, variants, enabled, "Sprite variant — selects an alternate sprite subfolder.");
            if r {
                put(st.thing, b, "variant", Value::Str(variants[idx].into()), refused);
            }
        }
        Field::PatrolNode => {
            label_cell(ui, "Target Node", enabled);
            let mtype = forms::text_of(b, "monster_type", "human").to_lowercase();
            let mut names = vec!["(none)".to_string()];
            let mut wants = Vec::new();
            for (n, a) in &st.lists.nodes {
                if a == "both" || *a == mtype {
                    names.push(n.clone());
                } else {
                    wants.push(format!("{n}  (wants {a})"));
                }
            }
            let accepted = names.len();
            names.extend(wants);
            let current = forms::text_of(b, "patrol_target", "");
            if let Some(v) = pick(ui, "patrol_target", current.trim(), &names, "  (missing)", enabled, "") {
                // A node that wants the other type cannot be chosen.
                let ok = v.is_empty() || names[..accepted].contains(&v) || !names.contains(&v);
                if ok && !v.contains("  (wants ") {
                    put(st.thing, b, "patrol_target", Value::Str(v), refused);
                }
            }
        }
        Field::NextNode => {
            label_cell(ui, "Next Node", enabled);
            let mut names = vec!["(none)".to_string()];
            names.extend(st.lists.nodes.iter().map(|(n, _)| n.clone()).filter(|n| *n != st.own_name));
            let current = forms::text_of(b, "next_node", "");
            if let Some(v) = pick(ui, "next_node", current.trim(), &names, "  (missing)", enabled, "") {
                put(st.thing, b, "next_node", Value::Str(v), refused);
            }
        }
        Field::Cutscene => {
            label_cell(ui, "Cutscene File", enabled);
            let mut names = vec!["(none)".to_string()];
            names.extend(st.lists.cutscenes.iter().cloned());
            let current = forms::text_of(b, "cutscene_file", "").replace('\\', "/");
            let t = "Play this authored cutscene JSON. When set, it takes precedence over Path Target.";
            if let Some(v) = pick(ui, "cutscene_file", current.trim(), &names, "", enabled, t) {
                put(st.thing, b, "cutscene_file", Value::Str(v), refused);
            }
        }
        Field::Rgb255 { key, label, default } => {
            label_cell(ui, label, enabled);
            let mut rgb = forms::rgb255(b, key, default);
            let before = rgb;
            ui.scope(|ui| {
                ui.spacing_mut().interact_size = vec2(200.0, 32.0);
                ui.add_enabled_ui(enabled, |ui| egui::color_picker::color_edit_button_srgb(ui, &mut rgb));
            });
            if rgb != before {
                let v = Value::Array(rgb.iter().map(|c| Value::Int(*c as i64)).collect());
                put(st.thing, b, key, v, refused);
            }
        }
        Field::AttachMover => {
            ui.label("");
            let attached = !forms::text_of(b, "parent_mover", "").is_empty();
            let open = *st.revealed.entry("attach").or_insert(attached);
            if check(ui, "Attach to Mover", open, enabled).clicked() && enabled {
                st.revealed.insert("attach", !open);
                if open {
                    forms::attach_to_mover(b, "", st.pos, &[]);
                }
            }
            if st.revealed["attach"] {
                ui.end_row();
                label_cell(ui, "Parent Mover", enabled);
                let mut names = vec!["(none)".to_string()];
                names.extend(st.lists.movers.iter().map(|(n, _)| n.clone()));
                let current = forms::text_of(b, "parent_mover", "");
                if let Some(v) = pick(ui, "parent_mover", &current, &names, " (missing)", enabled, "") {
                    forms::attach_to_mover(b, &v, st.pos, &st.lists.movers);
                }
            }
        }
        Field::FollowPath => {
            ui.label("");
            let following = !forms::text_of(b, "path_target", "").is_empty();
            let open = *st.revealed.entry("path").or_insert(following);
            let t = "Travel along a chain of path nodes in Play, pausing at\neach node's Wait Time; a chain that loops back \
                     keeps going.\nI/O: StartPath, StopPath, TogglePath; OnPathNodeReached,\nOnPathEnd. Ignored while attached \
                     to a mover.";
            if tip(check(ui, "Follow Path", open, enabled), t).clicked() && enabled {
                st.revealed.insert("path", !open);
                if open {
                    put(st.thing, b, "path_target", Value::Str(String::new()), refused);
                }
            }
            if st.revealed["path"] {
                // A light on a mover follows the mover instead.
                let on = enabled && forms::text_of(b, "parent_mover", "").is_empty();
                ui.end_row();
                label_cell(ui, "Path Start", on);
                let mut names = vec!["(none)".to_string()];
                names.extend(st.lists.light_path_nodes());
                let current = forms::text_of(b, "path_target", "");
                if let Some(v) = pick(ui, "path_target", &current, &names, " (missing)", on, "The path node the light travels to first") {
                    put(st.thing, b, "path_target", Value::Str(v), refused);
                }
                ui.end_row();
                let speed = Field::Spin {
                    key: "path_speed",
                    label: "Path Speed",
                    min: 0.0,
                    max: forms::MAX_PATH_SPEED,
                    step: 8.0,
                    decimals: 1,
                    suffix: " u/s",
                    default: forms::PATH_SPEED,
                    store: Store::Float,
                    tip: "World units a second, times each node's Speed",
                };
                row(ui, &speed, on, b, st, refused);
                ui.end_row();
                let start = Field::Check {
                    key: "path_start_on",
                    label: "Start moving with Play",
                    default: true,
                    invert: false,
                    tip: "Off: the light waits where it is for StartPath",
                };
                row(ui, &start, on, b, st, refused);
            }
        }
        Field::Asset { key, label, dir, fallback, exts, strip, placeholder, tip: t } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            ui.horizontal(|ui| {
                let mut shown = current.as_str();
                let w = (ui.available_width() - 150.0).max(120.0);
                let line = egui::TextEdit::singleline(&mut shown).desired_width(w).hint_text(placeholder);
                tip(ui.add_enabled(enabled, line), t);
                let browse = ui.add_enabled(enabled, egui::Button::new("Browse...").min_size(vec2(80.0, 0.0)));
                if browse.clicked() || !st.assets.contains_key(key) {
                    let start = if st.root.join(dir).is_dir() { dir } else { fallback };
                    st.assets.insert(key, forms::asset_files(&st.root, start, exts));
                }
                let files = &st.assets[key];
                let mut chosen = None;
                egui::Popup::menu(&browse).id(ui.make_persistent_id(("asset", key))).show(|ui| {
                    if files.is_empty() {
                        ui.label(format!("No pictures under {dir}"));
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for f in files {
                            let name = f.strip_prefix(strip).unwrap_or(f);
                            if ui.selectable_label(name == current, name).clicked() {
                                chosen = Some(name.to_string());
                                ui.close();
                            }
                        }
                    });
                });
                let clear = ui.add_enabled(enabled && !current.is_empty(), egui::Button::new("Clear").min_size(vec2(50.0, 0.0)));
                if clear.clicked() {
                    chosen = Some(String::new());
                }
                if let Some(v) = chosen {
                    put(st.thing, b, key, Value::Str(v), refused);
                }
            });
        }
        Field::Region => {
            label_cell(ui, "Texture region", enabled);
            let region = forms::region_of(b.get(forms::REGION)).unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let mut boxes = region;
            ui.horizontal(|ui| {
                for (i, name) in ["u0 ", "v0 ", "u1 ", "v1 "].iter().enumerate() {
                    let r = ui.add_enabled(
                        enabled,
                        egui::DragValue::new(&mut boxes[i]).range(0.0..=1.0).speed(0.0125).fixed_decimals(3).prefix(*name),
                    );
                    r.on_hover_text("The part of the picture measured: u across from its left, v down from its top (0..1).");
                }
            });
            if boxes != region {
                put(st.thing, b, forms::REGION, forms::region_value(boxes), refused);
            }
        }
        Field::Text { key, label, placeholder, tip: t } => {
            label_cell(ui, label, enabled);
            let initial = || forms::text_of(b, key, "");
            if let Some(text) = text_field(ui, st, key.to_string(), initial, wide, placeholder, enabled, t) {
                if text != forms::text_of(b, key, "") {
                    put(st.thing, b, key, Value::Str(text), refused);
                }
            }
        }
        Field::PercentSlider { key, label, lo, hi, default, signed, tip: t } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default).clamp(lo as f64 / 100.0, hi as f64 / 100.0);
            let mut pos = (v * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(enabled, egui::Slider::new(&mut pos, lo..=hi).show_value(false));
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / 100.0), refused);
                }
                ui.label(if signed { format!("{pos:+}%") } else { format!("{pos}%") });
            });
        }
        Field::Tint { key, tip: t } => {
            label_cell(ui, "Tint", enabled);
            let c = forms::colour_of(b, key, [1.0, 1.0, 1.0]);
            let mut rgb = [c[0] as f32, c[1] as f32, c[2] as f32];
            ui.horizontal(|ui| {
                let r = ui
                    .scope(|ui| {
                        ui.spacing_mut().interact_size = vec2(140.0, 28.0);
                        ui.add_enabled_ui(enabled, |ui| egui::color_picker::color_edit_button_rgb(ui, &mut rgb)).inner
                    })
                    .inner;
                if tip(r, t).changed() {
                    put(st.thing, b, key, forms::floats([rgb[0] as f64, rgb[1] as f64, rgb[2] as f64]), refused);
                }
                if ui.add_enabled(enabled, egui::Button::new("Reset")).on_hover_text("No tint (white)").clicked() {
                    put(st.thing, b, key, forms::floats([1.0, 1.0, 1.0]), refused);
                }
            });
        }
        Field::Font => {
            label_cell(ui, "Font", enabled);
            let names = &st.lists.fonts;
            let current = forms::font_name(b.get("font"), names);
            let labels: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut idx = names.iter().position(|n| *n == current).unwrap_or(0);
            if !labels.is_empty() && combo_tip(ui, "font", 220.0, &mut idx, &labels, enabled, "The font the decal's text is drawn in") {
                put(st.thing, b, "font", Value::Str(names[idx].clone()), refused);
            }
        }
        Field::PortalTarget => {
            label_cell(ui, "Portal Target", enabled);
            let current = forms::text_of(b, "portal_target", "");
            ui.horizontal(|ui| {
                let mut names = vec!["(none)".to_string()];
                names.extend(st.portals.iter().cloned());
                if let Some(v) = pick(ui, "portal_target", &current, &names, " (missing)", enabled, "") {
                    put(st.thing, b, "portal_target", Value::Str(v), refused);
                }
                let r = ui.add_enabled(enabled, egui::Button::new("Select ->").min_size(vec2(70.0, 0.0)));
                if r.on_hover_text("Select the linked portal in the viewport").clicked() {
                    st.select = Some(forms::text_of(b, "portal_target", ""));
                }
            });
        }
        Field::Shimmer => {
            label_cell(ui, "Shimmer", enabled);
            let mut idx = forms::shimmer_of(b);
            let t = "Blends the portal's edges into what is around it.\nOff: a hard edge.\nFeather: the edges fade into the \
                     surroundings.\nRim: feathered, with a faint rim of the Rim Colour.";
            if combo_tip(ui, "shimmer", 110.0, &mut idx, &forms::SHIMMERS_SHOWN, enabled, t) {
                put(st.thing, b, "shimmer", Value::Str(forms::SHIMMERS[idx].into()), refused);
            }
            let name = forms::SHIMMERS[forms::shimmer_of(b)];
            if name == "feather" {
                ui.end_row();
                let pulse = Field::Check {
                    key: "shimmer_pulse",
                    label: "Pulse and flicker",
                    default: true,
                    invert: false,
                    tip: "The feathered edge breathes slowly and flickers.",
                };
                row(ui, &pulse, enabled, b, st, refused);
            }
            // The outline is drawn in the Rim Colour too.
            if name == "rim" || forms::flag(b, "show_rim", false) {
                ui.end_row();
                let colour = Field::Rgb255 { key: "color", label: "Rim Colour", default: [255, 255, 255] };
                row(ui, &colour, enabled, b, st, refused);
            }
        }
        Field::Note(text) => {
            ui.add_enabled(enabled, egui::Label::new(text));
            ui.label("");
        }
        Field::Group { .. } | Field::When { .. } | Field::Enabled { .. } | Field::Rows(_) => {}
    }
}
