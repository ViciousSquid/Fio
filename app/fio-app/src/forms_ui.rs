//! Drawing a brush tab's [`Field`]s (`fio_app::forms`) as Python's
//! `QFormLayout`s and group boxes, against the page's working copy of the
//! brush. A control writes the copy at once (through `forms::set`, so
//! Python's side effects come with it); the page sends what changed as
//! editor commands once the mouse is up and no field is being typed in.

use crate::props_ui::{check, group_in};
use crate::qt::ShowDialog;
use egui::{pos2, vec2, Color32, Rect, Sense};
use fio_app::forms::{self, Field, Store};
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use std::collections::HashMap;

/// The Sky cycle dialog's.
pub(crate) const CYCLE_SIZE: egui::Vec2 = vec2(560.0, 460.0);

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
    /// The page is the level's primary PlayerStart.
    pub primary_start: bool,
    /// What its Play with offers.
    pub play_with: crate::play_with::Page,
    /// The map's `hd_*` values (`hd_sky_properties_from_map`) and sky image,
    /// on the primary start's page; `None` elsewhere.
    pub hd_sky: Option<(Map, String)>,
    /// The 3D view is Classic's.
    pub classic: bool,
    /// A LogicState of the same store name is persistent, so this one is.
    pub persistent: bool,
    /// The Persistent box was clicked: what all of the store are to be.
    pub persist: Option<bool>,
    /// Its Primary box was ticked.
    pub make_primary: bool,
    /// The Sky cycle dialog's text, while it is open.
    pub cycle_text: Option<String>,
    /// Where it opens: beside the 3D view.
    pub cycle_at: egui::Pos2,
    /// The LogicState table's selected row.
    pub kv_row: Option<usize>,
    /// The LogicState's values in Play, as they were when the page was built
    /// or refreshed.
    pub live: Option<fio_logic::values::StateMap>,
    /// "Refresh Live Values" asked for the page again.
    pub refresh: bool,
    /// What "Hurts on contact" was before Props was ticked; kept while the
    /// page shows the same object.
    pub hurt_before: Option<bool>,
    /// Sections folded shut, by title.
    pub collapsed: std::collections::HashSet<&'static str>,
    /// One component of a list was typed (`update_object_prop(component=)`):
    /// the rest of the selection takes just that element.
    pub component: Option<(&'static str, usize)>,
    /// A Collection control made the edit (`_collection_edit`): a plain
    /// Prop selected with the prop_physics takes none of it.
    pub collection: bool,
    /// Keys written on this object alone, not through
    /// `update_object_prop` (Explodes' settings, Collision Size).
    pub own: Vec<&'static str>,
    /// What a LogicSwap's page shows beside it, and what was pressed there.
    pub swap: crate::swap_ui::SwapPage,
    /// What the Collision rows show (`_refresh_collision_status`), set by
    /// the page each frame.
    pub collision: fio_app::collision::Rows,
    /// The object is being previewed, and a preview button was pressed.
    pub previewing: bool,
    /// A key door's key ("Linked to: ..."), or none in the map; and "Select
    /// Key Prop" was pressed.
    pub key: Option<String>,
    pub key_action: bool,
    /// The Customise Sprites window, while it is open.
    pub customise: Option<crate::customise_ui::Customise>,
    pub preview: Option<forms::Preview>,
    /// The eye beside a reach is on, and it was pressed.
    pub eye: bool,
    pub eye_action: Option<bool>,
    /// The 3D view is this camera's, and its eye was pressed.
    pub through: bool,
    pub through_action: bool,
    /// The fire spawner's name and its fire, and what a flames row asked for.
    pub flames: Option<(String, String)>,
    pub flames_action: Option<forms::Flames>,
    /// What a Collision row asked for (Show, Edit, Save, Discard).
    pub collision_action: Option<fio_app::collision::Action>,
}

/// One drawable row, or a group, after `When` / `Enabled` are resolved.
enum Item<'a> {
    Row(&'a Field, bool),
    Group(&'a Field, bool),
    Section(&'a Field, bool),
    /// A field as wide as the page, outside the form's two columns.
    Wide(bool),
    /// A LogicSwap's, as wide as the page.
    Swap(bool),
    /// The HD Sky section, as wide as the page.
    HdSky(bool),
    /// Fields two to a line.
    Pairs(Vec<(&'a Field, bool)>),
    /// A heading across the form (`_section`).
    Heading(&'static str),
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
            Field::Pairs(fields) => {
                let mut cells = Vec::new();
                flatten(fields, b, enabled, &mut cells);
                let cells = cells.into_iter().filter_map(|i| {
                    if let Item::Row(f, e) = i {
                        Some((f, e))
                    } else {
                        None
                    }
                });
                out.push(Item::Pairs(cells.collect()));
            }
            Field::Group { .. } => out.push(Item::Group(f, enabled)),
            Field::Section { .. } => out.push(Item::Section(f, enabled)),
            Field::KeyValue => out.push(Item::Wide(enabled)),
            Field::Swap => out.push(Item::Swap(enabled)),
            Field::HdSky => out.push(Item::HdSky(enabled)),
            Field::Heading(text) => out.push(Item::Heading(text)),
            _ => out.push(Item::Row(f, enabled)),
        }
    }
}

/// Draw `fields`; refusals (a colour on a trigger ...) are returned.
pub(crate) fn draw(
    ui: &mut egui::Ui,
    salt: &str,
    fields: &[Field],
    b: &mut Map,
    st: &mut FormState,
) -> Vec<String> {
    let mut refused = Vec::new();
    let snapshot = b.clone();
    let mut items = Vec::new();
    flatten(fields, &snapshot, true, &mut items);
    let mut run: Vec<(&Field, bool)> = Vec::new();
    let mut n = 0;
    let flush = |ui: &mut egui::Ui,
                 run: &mut Vec<(&Field, bool)>,
                 b: &mut Map,
                 st: &mut FormState,
                 refused: &mut Vec<String>,
                 n: &mut usize| {
        if run.is_empty() {
            return;
        }
        *n += 1;
        egui::Grid::new((salt, *n))
            .num_columns(2)
            .spacing(vec2(8.0, 6.0))
            .min_col_width(crate::props_ui::LABEL_W)
            .show(ui, |ui| {
                for (f, enabled) in run.drain(..) {
                    row(ui, f, enabled, b, st, refused);
                    ui.end_row();
                }
            });
    };
    for item in items {
        match item {
            Item::Row(f, e) => run.push((f, e)),
            Item::Group(
                Field::Group {
                    title,
                    colour,
                    fields,
                },
                enabled,
            ) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                let colour = egui::Color32::from_rgb(colour[0], colour[1], colour[2]);
                let inner_salt = format!("{salt}/{title}");
                ui.add_enabled_ui(enabled, |ui| {
                    group_in(ui, title, colour, |ui| {
                        refused.extend(draw(ui, &inner_salt, fields, b, st));
                    });
                });
            }
            Item::Section(Field::Section { title, fields }, enabled) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                let mut rows = Vec::new();
                flatten(fields, &snapshot, enabled, &mut rows);
                let open = !st.collapsed.contains(title);
                ui.add_space(4.0);
                if crate::props_ui::disclosure(ui, &format!("{title} ({})", rows.len()), open)
                    .clicked()
                {
                    if open {
                        st.collapsed.insert(title);
                    } else {
                        st.collapsed.remove(title);
                    }
                }
                if open {
                    let inner_salt = format!("{salt}/{title}");
                    ui.indent(("section", title), |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            refused.extend(draw(ui, &inner_salt, fields, b, st))
                        });
                    });
                }
            }
            Item::Wide(enabled) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                key_value(ui, enabled, b, st, &mut refused);
            }
            Item::Swap(enabled) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                crate::swap_ui::draw(ui, enabled, b, st);
            }
            Item::HdSky(enabled) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                hd_sky(ui, enabled, b, st);
            }
            Item::Pairs(cells) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                for line in cells.chunks(2) {
                    pair(ui, line, b, st, &mut refused);
                }
            }
            Item::Heading(text) => {
                flush(ui, &mut run, b, st, &mut refused, &mut n);
                crate::props_ui::section(ui, text);
            }
            Item::Group(..) | Item::Section(..) => {}
        }
    }
    flush(ui, &mut run, b, st, &mut refused, &mut n);
    refused
}

/// A line of [`Field::Pairs`]: each in its own half of the page.
fn pair(
    ui: &mut egui::Ui,
    line: &[(&Field, bool)],
    b: &mut Map,
    st: &mut FormState,
    refused: &mut Vec<String>,
) {
    let w = room(ui);
    ui.horizontal(|ui| {
        let from = ui.cursor().min.x;
        for (i, (f, enabled)) in line.iter().enumerate() {
            // (A first one that needs more than its half has it.)
            ui.add_space((from + w * 0.52 * i as f32 - ui.cursor().min.x).max(0.0));
            if let Field::Check {
                key,
                label,
                default,
                invert,
                tip: t,
            } = **f
            {
                let on = forms::flag(b, key, default) != invert;
                if tip(check(ui, label, on, *enabled), t).clicked() && *enabled {
                    put(st.thing, b, key, Value::Bool(on == invert), refused);
                }
            } else if let Field::Pick {
                key,
                label,
                items,
                tip: t,
            } = **f
            {
                label_cell(ui, label, *enabled);
                let w = (from + w * 0.5 - ui.cursor().min.x).clamp(84.0, 160.0);
                if let Some(v) = name_box(
                    ui,
                    st,
                    key,
                    w,
                    forms::text_of(b, key, "").trim(),
                    items,
                    *enabled,
                    t,
                ) {
                    put(st.thing, b, key, Value::Str(v), refused);
                }
            } else {
                ui.horizontal(|ui| row(ui, f, *enabled, b, st, refused));
            }
        }
    });
}

/// The Picture section, the HD Sky one (`build_hd_sky_section`) and the
/// Clouds': the last two open from the start only on a map that has set
/// something of them.
fn hd_sky(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    use crate::ui::surface_inspector_ui::{spin, Spin};
    use fio_app::hd_sky_form::{ROWS, SECTIONS, SKIES};
    use fio_sim::hd_sky::Kind;
    let Some((stored, image)) = st.hd_sky.take() else {
        return;
    };
    let mut set: Vec<(&'static str, Option<Value>)> = Vec::new();
    for (section, (title, note, first)) in SECTIONS.into_iter().enumerate() {
        let rows = || ROWS.iter().filter(|r| r.section() == section);
        let has = rows().any(|r| stored.contains_key(r.key));
        let open = *st.revealed.entry(title).or_insert(first || has);
        ui.add_space(4.0);
        if crate::props_ui::disclosure(ui, title, open).clicked() {
            st.revealed.insert(title, !open);
        }
        if !open {
            continue;
        }
        ui.add(egui::Label::new(egui::RichText::new(note).color(crate::qt::p().note)).wrap());
        let mut s = fio_sim::hd_sky::sky_settings(&stored, &image);
        if st.classic {
            // The box is ticked where clouds are seen: Classic has them only
            // where they were switched on.
            s.clouds.get_or_insert(false);
        }
        let now = s.to_value();
        let field =
            |ui: &mut egui::Ui, w: f32| ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        egui::Grid::new(title)
            .num_columns(2)
            .spacing(vec2(8.0, 6.0))
            .min_col_width(crate::props_ui::LABEL_W)
            .show(ui, |ui| {
                for r in rows().filter(|r| r.shown(&s)) {
                    tip(
                        ui.add_enabled(enabled, egui::Label::new(format!("{}:", r.label))),
                        r.tip,
                    );
                    let id = ui.make_persistent_id(r.key);
                    let value = now.get(&r.key[3..]);
                    match r.field().kind {
                        Kind::Choice => {
                            let mut i = SKIES.iter().position(|k| k.1 == s.sky).unwrap_or(0);
                            if combo_tip(
                                ui,
                                r.key,
                                260.0,
                                &mut i,
                                &SKIES.map(|k| k.0),
                                enabled,
                                r.tip,
                            ) {
                                set.push((r.key, Some(Value::Str(SKIES[i].1.into()))));
                            }
                        }
                        Kind::Bool => {
                            let mut on = match r.key {
                                "hd_clouds" => s.has_clouds(),
                                _ => value.is_some_and(Value::truthy),
                            };
                            let (rect, _) = field(ui, 26.0);
                            if tip(
                                ui.add_enabled_ui(enabled, |ui| {
                                    crate::qt::check(ui, rect, id, &mut on, "")
                                })
                                .inner,
                                r.tip,
                            )
                            .clicked()
                            {
                                set.push((r.key, Some(Value::Bool(on))));
                            }
                        }
                        Kind::Float => {
                            let mut v = value.and_then(Value::as_f64).unwrap_or(0.0);
                            let (rect, _) = field(ui, 130.0);
                            let how = Spin::new(r.field().low, r.field().high, r.step, r.decimals);
                            if ui
                                .add_enabled_ui(enabled, |ui| {
                                    spin(ui, rect, id, &mut v, &how, r.tip)
                                })
                                .inner
                            {
                                set.push((r.key, r.stored(Value::Float(v))));
                            }
                        }
                        Kind::Colour => {
                            let auto = r.field().default == fio_sim::hd_sky::Default::None;
                            ui.horizontal(|ui| {
                                let held = r.rgb(&stored);
                                // Opening the picker on "auto" starts from sunlight.
                                let mut rgb = held.unwrap_or([255, 244, 220]);
                                let c = crate::qt::colour_button(ui, &mut rgb, enabled);
                                if tip(c, r.tip).changed() {
                                    set.push((
                                        r.key,
                                        Some(Value::Array(
                                            rgb.iter().map(|c| Value::Int(i64::from(*c))).collect(),
                                        )),
                                    ));
                                }
                                if held.is_none() {
                                    ui.label("auto");
                                }
                                if ui
                                    .add_enabled(
                                        enabled,
                                        egui::Button::new(if auto {
                                            "From atmosphere"
                                        } else {
                                            "Default"
                                        }),
                                    )
                                    .clicked()
                                {
                                    set.push((r.key, None));
                                }
                            });
                        }
                    }
                    ui.end_row();
                }
            });
    }
    // The primary owns them: an edit writes the map's values here, and
    // `Editor::set_thing_props` clears them from the other starts.
    if !set.is_empty() {
        let mut all = stored.clone();
        for (k, v) in set {
            match v {
                Some(v) => {
                    all.insert(k, v);
                }
                None => {
                    all.remove(k);
                }
            }
        }
        for f in &fio_sim::hd_sky::FIELDS {
            match all.get(f.key) {
                Some(v) => {
                    b.insert(f.key, v.clone());
                }
                None => {
                    b.remove(f.key);
                }
            }
        }
        st.hd_sky = Some((all, image));
    } else {
        st.hd_sky = Some((stored, image));
    }
}

pub(crate) fn label_cell(ui: &mut egui::Ui, text: &str, enabled: bool) {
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

fn combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    idx: &mut usize,
    labels: &[&str],
    enabled: bool,
) -> bool {
    combo_tip(ui, id, width, idx, labels, enabled, "")
}

pub(crate) fn combo_tip(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    idx: &mut usize,
    labels: &[&str],
    enabled: bool,
    t: &str,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    tip(resp, t);
    let id = ui.make_persistent_id(id);
    ui.add_enabled_ui(enabled, |ui| crate::qt::combo(ui, r, id, idx, labels))
        .inner
}

fn put(thing: bool, b: &mut Map, key: &str, v: Value, refused: &mut Vec<String>) {
    if thing {
        forms::set_thing(b, key, v);
    } else if let Err(why) = forms::set(b, key, v) {
        refused.push(why);
    }
}

/// The width left on this line of what can be seen: `available_width` has
/// grown with whatever ran off the page before.
fn room(ui: &egui::Ui) -> f32 {
    ui.available_width()
        .min(ui.clip_rect().max.x - ui.cursor().min.x)
        - 4.0
}

/// An editable combo (`setEditable(True)`): a name to type, or to choose
/// from the list, whose first is "(none)" (stored ""). `Some` when it is
/// chosen, or typed and done.
#[allow(clippy::too_many_arguments)]
fn name_box(
    ui: &mut egui::Ui,
    st: &mut FormState,
    key: &str,
    w: f32,
    current: &str,
    names: &[&str],
    enabled: bool,
    t: &str,
) -> Option<String> {
    let none = |s: &str| {
        if s.trim() == "(none)" {
            String::new()
        } else {
            s.trim().to_string()
        }
    };
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    tip(resp, t);
    let id = ui.make_persistent_id(("name", key));
    let mut idx = names
        .iter()
        .position(|n| none(n) == current)
        .unwrap_or(usize::MAX);
    // The list's own frame and arrow; what it shows is the box over it.
    let chosen = ui
        .add_enabled_ui(enabled, |ui| {
            crate::qt::edit_combo(ui, r, id, &mut idx, names)
        })
        .inner;
    let buf = st
        .bufs
        .entry(format!("name:{key}"))
        .or_insert_with(|| current.to_string());
    if chosen {
        *buf = none(names[idx]);
        return Some(buf.clone());
    }
    let inner = Rect::from_min_max(r.min + vec2(10.0, 3.0), r.max - vec2(24.0, 3.0));
    let edit = egui::TextEdit::singleline(buf)
        .id(id.with("text"))
        .frame(egui::Frame::NONE)
        .hint_text("(none)")
        .margin(egui::Margin::ZERO)
        .align(egui::Align2::LEFT_CENTER)
        .text_color(crate::qt::p().text);
    let e = ui.add_enabled_ui(enabled, |ui| ui.put(inner, edit)).inner;
    let done = tip(e, t).lost_focus();
    (done && none(buf) != current).then(|| none(buf))
}

/// A pick list: `names[0]` is "(none)" (stored ""); the current value is
/// added when it is none of them, `missing` after it.
fn pick(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: &str,
    names: &[String],
    missing: &str,
    enabled: bool,
    t: &str,
) -> Option<String> {
    let w = room(ui).clamp(140.0, 260.0);
    let mut shown: Vec<String> = names.to_vec();
    if !current.is_empty() && !names.iter().any(|n| n == current) {
        shown.push(format!("{current}{missing}"));
    }
    let labels: Vec<&str> = shown.iter().map(String::as_str).collect();
    let mut idx = if current.is_empty() {
        0
    } else {
        names
            .iter()
            .position(|n| n == current)
            .unwrap_or(shown.len() - 1)
    };
    let before = idx;
    if combo_tip(ui, id, w, &mut idx, &labels, enabled, t) && idx != before {
        return Some(if idx == 0 {
            String::new()
        } else if idx < names.len() {
            names[idx].clone()
        } else {
            current.to_string()
        });
    }
    None
}

/// A green tick: it has this.
fn tick(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(16.0, 24.0), Sense::hover());
    let (c, green) = (
        r.center(),
        egui::Stroke::new(2.5, egui::Color32::from_rgb(0x4C, 0xC3, 0x5A)),
    );
    ui.painter().line(
        vec![
            c + vec2(-6.0, 0.0),
            c + vec2(-2.0, 5.0),
            c + vec2(6.0, -6.0),
        ],
        green,
    );
}

/// [`Field::Inventory`].
fn inventory(
    ui: &mut egui::Ui,
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
    refused: &mut Vec<String>,
) {
    let shown = |name: &str| {
        forms::CARRIED
            .iter()
            .find(|k| k.0 == name)
            .map_or(name.to_string(), |k| k.1.to_string())
    };
    let held = b
        .get("inventory")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut now = held.clone();
    // One more: a kind Fio knows, or a name.
    label_cell(ui, "Add", enabled);
    let mut labels: Vec<&str> = forms::CARRIED.iter().map(|k| k.1).collect();
    labels.push("Other...");
    let other = labels.len() - 1;
    let mut idx = st
        .bufs
        .get("inventory#kind")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0usize)
        .min(other);
    let mut add = false;
    let kind =
        "What to add: something Fio knows, or Other for a name of your own (gold, letter...)";
    ui.horizontal(|ui| {
        if combo_tip(
            ui,
            "inventory kind",
            (room(ui) - 56.0).clamp(100.0, 150.0),
            &mut idx,
            &labels,
            enabled,
            kind,
        ) {
            st.bufs.insert("inventory#kind".into(), idx.to_string());
        }
        if idx != other {
            add = tip(
                ui.add_enabled(enabled, egui::Button::new("Add")),
                "Put it in",
            )
            .clicked();
        }
    });
    if idx == other {
        ui.end_row();
        label_cell(ui, "Item name", enabled);
        ui.horizontal(|ui| {
            let w = (room(ui) - 64.0).clamp(90.0, 150.0);
            let buf = st.bufs.entry("inventory#name".into()).or_default();
            let r = ui.add_enabled(
                enabled,
                egui::TextEdit::singleline(buf)
                    .desired_width(w)
                    .hint_text("gold"),
            );
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            add = tip(
                ui.add_enabled(enabled, egui::Button::new("Add")),
                "Put it in",
            )
            .clicked()
                || entered;
        });
    }
    // What it has, under that: Add stays where it is as the list grows.
    for (name, n) in held.iter() {
        ui.end_row();
        ui.horizontal(|ui| {
            tick(ui);
            label_cell(ui, &shown(name.as_str()), enabled);
        });
        ui.horizontal(|ui| {
            let mut count = fio_ai::props::py_int(n).unwrap_or(1).max(1);
            let r = ui.add_enabled(
                enabled,
                egui::DragValue::new(&mut count)
                    .range(1..=99999)
                    .speed(0.25),
            );
            if tip(r, "How many it begins with").changed() {
                now.insert(name.as_str(), Value::Int(count));
            }
            if tip(
                ui.add_enabled(enabled, egui::Button::new("Remove")),
                "Take it out",
            )
            .clicked()
            {
                now.remove(name.as_str());
            }
        });
    }
    if add {
        let name = match forms::CARRIED.get(idx) {
            Some(k) => k.0.to_string(),
            None => st
                .bufs
                .insert("inventory#name".into(), String::new())
                .unwrap_or_default()
                .trim()
                .to_string(),
        };
        if !name.is_empty() && !now.contains_key(&name) {
            now.insert(name.as_str(), Value::Int(1));
        }
    }
    if now != held {
        put(st.thing, b, "inventory", Value::Object(now), refused);
    }
}

/// A text field holding `initial` until edited; `Some(text)` when editing
/// ends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_field(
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
    let r = tip(
        ui.add_enabled(
            enabled,
            egui::TextEdit::singleline(buf)
                .desired_width(width)
                .hint_text(hint),
        ),
        t,
    );
    r.lost_focus().then(|| buf.clone())
}

/// A [`Field::Spin`]'s number box.
#[allow(clippy::too_many_arguments)]
fn spin_box(
    ui: &mut egui::Ui,
    key: &'static str,
    [min, max, step]: [f64; 3],
    decimals: usize,
    suffix: &str,
    default: f64,
    store: Store,
    t: &str,
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
    refused: &mut Vec<String>,
) {
    let mut v = forms::number(b, key, default).clamp(min, max);
    let r = ui.add_enabled(
        enabled,
        egui::DragValue::new(&mut v)
            .range(min..=max)
            .speed(step * 0.25)
            .fixed_decimals(decimals)
            .suffix(suffix)
            // `setSpecialValueText`: 0 is the renderer's own size.
            .custom_formatter(|v, _| match key {
                "shadow_map_size" if v < 0.5 => "Default (settings)".into(),
                _ => format!("{v:.decimals$}"),
            }),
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

/// The eye button beside a reach (`eye.svg`): `colour` while it is on.
fn eye(ui: &mut egui::Ui, on: bool, colour: [u8; 3], t: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 24.0), Sense::click());
    let [red, g, b] = colour;
    let fill = match (on, resp.hovered()) {
        (true, _) => egui::Color32::from_rgb(red, g, b),
        (false, true) => egui::Color32::from_rgb(0x5a, 0x7a, 0x82),
        (false, false) => egui::Color32::from_rgb(0x42, 0x5f, 0x5d),
    };
    let p = ui.painter();
    p.rect(
        r,
        0.0,
        fill,
        egui::Stroke::new(1.0, egui::Color32::from_gray(0x55)),
        egui::StrokeKind::Inside,
    );
    let (c, white) = (r.center(), egui::Stroke::new(1.5, egui::Color32::WHITE));
    let lid = |s: f32| {
        (0..=12)
            .map(|k| {
                c + vec2(
                    k as f32 - 6.0,
                    s * 5.0 * (1.0 - ((k as f32 - 6.0) / 6.0).powi(2)),
                )
            })
            .collect::<Vec<_>>()
    };
    p.line(lid(1.0), white);
    p.line(lid(-1.0), white);
    p.circle_filled(c, 2.2, egui::Color32::WHITE);
    tip(resp, t)
}

fn variant_names(kind: &str, variants: &[&'static str]) -> Vec<&'static str> {
    variants
        .iter()
        .map(|v| fio_app::monster_looks::variant_name(kind, v))
        .collect()
}

const FLYER_TIP: &str = "The colour of its skin. Its horns, eye and mouth stay as they are.\nExample: purple, for one that stands out from the red ones.";

const VARIANT_TIP: &str = "Who it is.\nExample: Angel, a winged eye that always looks at you, instead of the usual flyer.";

/// What a flying monster is until it is given a colour.
fn flyer_colour(b: &Map) -> [u8; 3] {
    match &*forms::text_of(b, "variant", "<None>") {
        fio_entities::core_types::ANGEL => fio_app::monster_looks::PALE,
        _ => fio_app::monster_looks::RED,
    }
}

/// The colour a human `variant`'s suit comes in; `None`: it takes no other.
fn suit_colour(variant: &str) -> Option<[u8; 3]> {
    match variant {
        "<None>" => Some(fio_app::monster_looks::GREEN),
        "hazmat" => Some(fio_app::monster_looks::ORANGE),
        _ => None,
    }
}

/// The Helmet choice of a human `variant` (nothing for one that has none):
/// what was chosen.
fn helmet_row(
    ui: &mut egui::Ui,
    variant: &str,
    stored: &str,
    enabled: bool,
) -> Option<&'static str> {
    let can = fio_entities::core_types::helmets_of(variant);
    // (Nothing to choose for one whose head is always covered.)
    let own = *can.first().filter(|_| can.len() > 1)?;
    let all: Vec<&'static str> = fio_entities::core_types::HELMETS
        .iter()
        .map(|h| h.0)
        .filter(|h| can.contains(h))
        .collect();
    let worn = if can.contains(&stored) { stored } else { own };
    let mut i = all.iter().position(|h| *h == worn).unwrap_or(0);
    ui.end_row();
    label_cell(ui, "Helmet", enabled);
    let tip = "variant1 is the soldier's helmet, variant2 the hazmat hood in\nthe colour of the suit. Only how it looks: it protects from nothing.";
    combo_tip(ui, ("helmet", variant), 130.0, &mut i, &all, enabled, tip).then(|| all[i])
}

fn row(
    ui: &mut egui::Ui,
    f: &Field,
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
    refused: &mut Vec<String>,
) {
    let wide = (ui.available_width() - 4.0).max(280.0);
    match *f {
        Field::Check {
            key,
            label,
            default,
            invert,
            tip: t,
        } => {
            ui.label("");
            let on = forms::flag(b, key, default) != invert;
            if tip(check(ui, label, on, enabled), t).clicked() && enabled {
                put(st.thing, b, key, Value::Bool(on == invert), refused);
            }
        }
        Field::Choice {
            key,
            label,
            items,
            default,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, default);
            let known = items
                .iter()
                .position(|(s, shown)| s.eq_ignore_ascii_case(current.trim()) || *shown == current);
            let mut shown: Vec<&str> = items.iter().map(|(_, s)| *s).collect();
            // A value that is none of them is shown as it is (Python shows
            // the default, which it is not).
            let own = known.is_none() && !current.trim().is_empty();
            let mut idx = if own {
                shown.push(&current);
                items.len()
            } else {
                known
                    .or_else(|| items.iter().position(|(s, _)| *s == default))
                    .unwrap_or(0)
            };
            let w = shown.iter().map(|s| s.len()).max().unwrap_or(4) as f32 * 8.0 + 48.0;
            if combo_tip(
                ui,
                ("choice", key),
                w.max(110.0),
                &mut idx,
                &shown,
                enabled,
                t,
            ) && idx < items.len()
            {
                put(st.thing, b, key, Value::Str(items[idx].0.into()), refused);
            }
        }
        Field::Nearest {
            key,
            label,
            items,
            default,
            tip: t,
        } => {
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
        Field::Line {
            key,
            label,
            placeholder,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let initial = || forms::text_of(b, key, "");
            if let Some(text) = text_field(
                ui,
                st,
                key.to_string(),
                initial,
                wide,
                placeholder,
                enabled,
                t,
            ) {
                put(
                    st.thing,
                    b,
                    key,
                    Value::Str(text.trim().to_string()),
                    refused,
                );
            }
        }
        Field::Number {
            key,
            label,
            default,
        } => {
            label_cell(ui, label, enabled);
            let initial = || match b.get(key) {
                None => py_str(&Value::Float(default)),
                Some(v) => py_str(v),
            };
            if let Some(text) = text_field(ui, st, key.to_string(), initial, wide, "", enabled, "")
            {
                let v = if text.trim().is_empty() {
                    Some(default)
                } else {
                    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
                };
                if let Some(v) = v {
                    put(st.thing, b, key, Value::Float(v), refused);
                }
            }
        }
        Field::Spin {
            key,
            label,
            min,
            max,
            step,
            decimals,
            suffix,
            default,
            store,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            spin_box(
                ui,
                key,
                [min, max, step],
                decimals,
                suffix,
                default,
                store,
                t,
                enabled,
                b,
                st,
                refused,
            );
        }
        Field::Slider {
            key,
            label,
            lo,
            hi,
            scale,
            default,
            decimals,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default);
            let mut pos = ((v * scale).round() as i64).clamp(lo, hi);
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    enabled,
                    egui::Slider::new(&mut pos, lo..=hi).show_value(false),
                );
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / scale), refused);
                }
                ui.label(format!("{:.*}", decimals, forms::number(b, key, default)));
            });
        }
        Field::Vec3 {
            key,
            label,
            default,
        }
        | Field::Vec3Tip {
            key,
            label,
            default,
            ..
        } => {
            let t = if let Field::Vec3Tip { tip, .. } = *f {
                tip
            } else {
                ""
            };
            label_cell(ui, label, enabled);
            let v = forms::vec3(b, key, default);
            let mut done = false;
            ui.horizontal(|ui| {
                for (i, axis) in ["X:", "Y:", "Z:"].iter().enumerate() {
                    ui.add_enabled(enabled, egui::Label::new(*axis));
                    let initial = || py_str(&Value::Float(v[i]));
                    done |= text_field(ui, st, format!("{key}#{i}"), initial, 52.0, "", enabled, t)
                        .is_some();
                }
            });
            if done {
                let mut out = v;
                for (i, o) in out.iter_mut().enumerate() {
                    if let Some(x) = st
                        .bufs
                        .get(&format!("{key}#{i}"))
                        .and_then(|t| t.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
                    {
                        *o = x;
                    }
                }
                if out != v {
                    put(st.thing, b, key, forms::floats(out), refused);
                }
            }
        }
        Field::Degrees {
            key,
            index,
            label,
            most,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let own = fio_sim::views::rotation(b);
            let mut v = own[index];
            let r = ui.add_enabled(
                enabled,
                egui::DragValue::new(&mut v)
                    .range(-most..=most)
                    .speed(0.5)
                    .fixed_decimals(1)
                    .suffix("°"),
            );
            if tip(r, t).changed() {
                let mut out = own;
                out[index] = (v * 10.0).round() / 10.0;
                put(st.thing, b, key, forms::floats(out), refused);
                st.component = Some((key, index));
            }
        }
        Field::LookThrough => {
            label_cell(ui, "Look through it", enabled);
            let t = "See in the 3D view what this camera sees, for 5 seconds. Esc, or this again, goes back sooner.\n\
                     The angles can be changed meanwhile.\n\
                     Example: press it to see whether the whole arena is in the picture.";
            if eye(ui, st.through, [0x42, 0xA5, 0xF5], t).clicked() && enabled {
                st.through_action = true;
            }
        }
        Field::Colour {
            key,
            label,
            default,
        } => {
            label_cell(ui, label, enabled);
            let c = forms::colour_of(b, key, default);
            if let (_, Some(c)) = crate::qt::colour_button_01(ui, c, enabled) {
                put(st.thing, b, key, forms::floats(c), refused);
            }
        }
        Field::BrushColour {
            label,
            reset,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let c = forms::brush_colour(b);
            ui.horizontal(|ui| {
                let (r, picked) = crate::qt::colour_button_01(ui, c, enabled);
                tip(r, t);
                if let Some(c) = picked {
                    put(st.thing, b, "colour", forms::floats(c), refused);
                }
                if reset
                    && ui
                        .add_enabled(enabled, egui::Button::new("Reset"))
                        .on_hover_text(
                            "No tint: textures as they are, a plain brush the default grey",
                        )
                        .clicked()
                {
                    put(
                        st.thing,
                        b,
                        "colour",
                        forms::floats([0.8, 0.8, 0.8]),
                        refused,
                    );
                    st.own.push("colour");
                }
            });
        }
        Field::Actors { key, default } => {
            ui.label("");
            let on = forms::actors(b, key, default);
            ui.vertical(|ui| {
                for (i, actor) in forms::ACTORS.iter().enumerate() {
                    let ticked = on.contains(actor);
                    if check(ui, forms::ACTOR_LABELS[i], ticked, enabled)
                        .on_hover_text(forms::actor_tip(i))
                        .clicked()
                        && enabled
                    {
                        let list: Vec<Value> = forms::ACTORS
                            .iter()
                            .filter(|a| if *a == actor { !ticked } else { on.contains(a) })
                            .map(|a| Value::Str((*a).into()))
                            .collect();
                        if key == "trigger_filters" {
                            forms::set_trigger_filters(b, Value::Array(list), &mut st.hurt_before);
                        } else {
                            put(st.thing, b, key, Value::Array(list), refused);
                        }
                    }
                }
            });
        }
        Field::PathNode { key, label } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            let mut names: Vec<&str> = if st.thing {
                std::iter::once("(none)")
                    .chain(st.lists.nodes.iter().map(|(n, _)| n.as_str()))
                    .chain(st.lists.places.iter().map(String::as_str))
                    .collect()
            } else {
                st.path_nodes.iter().map(String::as_str).collect()
            };
            if names.is_empty() {
                names.push("(none)");
            }
            let names: Vec<String> = names.into_iter().map(String::from).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            if let Some(v) = name_box(
                ui,
                st,
                key,
                wide.min(260.0),
                current.trim(),
                &names,
                enabled,
                "",
            ) {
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
                st.own.push("physics_density");
            }
        }
        Field::Caustics => {
            label_cell(ui, "Caustics", enabled);
            let mode = forms::caustics_of(b);
            let mut idx = forms::CAUSTICS.iter().position(|c| *c == mode).unwrap_or(0);
            let reach = forms::caustic_reach(b);
            let strength = forms::caustic_strength(b);
            let changed = combo(
                ui,
                "caustics",
                110.0,
                &mut idx,
                &forms::CAUSTICS_SHOWN,
                enabled,
            );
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
        Field::Percent {
            key,
            label,
            default,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let mut pos = (forms::number(b, key, default).clamp(0.0, 1.0) * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    enabled,
                    egui::Slider::new(&mut pos, 0..=100).show_value(false),
                );
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / 100.0), refused);
                }
                ui.label(format!("{pos} %"));
            });
        }
        Field::Pick {
            key,
            label,
            items,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            let w = room(ui).clamp(140.0, 260.0);
            if let Some(v) = name_box(ui, st, key, w, current.trim(), items, enabled, t) {
                put(st.thing, b, key, Value::Str(v), refused);
            }
        }
        Field::MonsterType => {
            label_cell(ui, "Monster Type", enabled);
            let current = forms::text_of(b, "monster_type", "human");
            let mut idx = forms::MONSTER_TYPES
                .iter()
                .position(|t| *t == current)
                .unwrap_or(0);
            if combo(
                ui,
                "monster_type",
                130.0,
                &mut idx,
                &forms::MONSTER_TYPES,
                enabled,
            ) {
                put(
                    st.thing,
                    b,
                    "monster_type",
                    Value::Str(forms::MONSTER_TYPES[idx].into()),
                    refused,
                );
            }
            ui.end_row();
            let kind = forms::text_of(b, "monster_type", "human");
            if kind == "flying" {
                label_cell(ui, "Variant", enabled);
                let variants = forms::monster_variants(&kind);
                let cur = forms::text_of(b, "variant", "<None>");
                let mut idx = variants.iter().position(|v| *v == cur).unwrap_or(0);
                let names = variant_names(&kind, variants);
                if combo_tip(ui, "variant", 130.0, &mut idx, &names, enabled, VARIANT_TIP) {
                    let to = Value::Str(variants[idx].into());
                    put(st.thing, b, "variant", to, refused);
                }
                ui.end_row();
                label_cell(ui, "Colour", enabled);
                let mut rgb = forms::rgb255(b, "tint", flyer_colour(b));
                let r = crate::qt::colour_button(ui, &mut rgb, enabled);
                if tip(r, FLYER_TIP).changed() {
                    let rgb = rgb.map(|c| Value::Int(i64::from(c))).to_vec();
                    put(st.thing, b, "tint", Value::Array(rgb), refused);
                }
                ui.end_row();
                return;
            }
            label_cell(ui, "Variant", enabled);
            let variants = forms::monster_variants(&kind);
            let cur = forms::text_of(b, "variant", "<None>");
            let mut idx = variants.iter().position(|v| *v == cur).unwrap_or(0);
            let r = combo_tip(
                ui,
                "variant",
                130.0,
                &mut idx,
                &variant_names(&kind, variants),
                enabled,
                "Sprite variant — selects an alternate sprite subfolder.",
            );
            if r {
                put(
                    st.thing,
                    b,
                    "variant",
                    Value::Str(variants[idx].into()),
                    refused,
                );
            }
            if kind == "human" {
                let variant = variants[idx];
                if let Some(default) = suit_colour(variant) {
                    ui.end_row();
                    row(
                        ui,
                        &Field::Rgb255 {
                            key: "tint",
                            label: "Suit Colour",
                            default,
                        },
                        enabled,
                        b,
                        st,
                        refused,
                    );
                }
                if let Some(v) = helmet_row(ui, variant, &forms::text_of(b, "helmet", ""), enabled)
                {
                    put(st.thing, b, "helmet", Value::Str(v.into()), refused);
                }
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
            if let Some(v) = pick(
                ui,
                "patrol_target",
                current.trim(),
                &names,
                "  (missing)",
                enabled,
                "",
            ) {
                // A node that wants the other type cannot be chosen.
                let ok = v.is_empty() || names[..accepted].contains(&v) || !names.contains(&v);
                if ok && !v.contains("  (wants ") {
                    put(st.thing, b, "patrol_target", Value::Str(v), refused);
                }
            }
        }
        Field::Navigation => {
            label_cell(ui, "Navigation", enabled);
            const AUTOMATIC: &str = "Automatic";
            const NONE: &str = "None";
            let key = fio_nav::MONSTER_KEY;
            let mut names = vec![AUTOMATIC.to_string()];
            names.extend(st.lists.meshes.iter().map(|m| m.1.clone()));
            names.push(NONE.into());
            let held = forms::text_of(b, key, "");
            let current = match held.trim() {
                "" => String::new(),
                fio_nav::NO_MESH => NONE.into(),
                id => st
                    .lists
                    .meshes
                    .iter()
                    .find(|m| m.0 == id)
                    .map_or("A mesh that is gone".into(), |m| m.1.clone()),
            };
            let t = "The navigation mesh this monster finds its way by (Tools > Navigation).\nAutomatic: the one for its kind that its body fits.";
            if let Some(v) = pick(ui, key, &current, &names, "", enabled, t) {
                let id = match &*v {
                    "" => String::new(),
                    NONE => fio_nav::NO_MESH.into(),
                    name => st
                        .lists
                        .meshes
                        .iter()
                        .find(|m| m.1 == name)
                        .map_or(held.clone(), |m| m.0.clone()),
                };
                put(st.thing, b, key, Value::Str(id), refused);
            }
        }
        Field::NextNode => {
            label_cell(ui, "Next Node", enabled);
            let mut names = vec!["(none)".to_string()];
            names.extend(
                st.lists
                    .nodes
                    .iter()
                    .map(|(n, _)| n.clone())
                    .filter(|n| *n != st.own_name),
            );
            let current = forms::text_of(b, "next_node", "");
            if let Some(v) = pick(
                ui,
                "next_node",
                current.trim(),
                &names,
                "  (missing)",
                enabled,
                "",
            ) {
                put(st.thing, b, "next_node", Value::Str(v), refused);
            }
        }
        Field::Cutscene => {
            label_cell(ui, "Cutscene File", enabled);
            let files = st.lists.cutscenes.clone();
            let names: Vec<&str> = std::iter::once("(none)")
                .chain(files.iter().map(String::as_str))
                .collect();
            let current = forms::text_of(b, "cutscene_file", "").replace('\\', "/");
            let t =
                "Play this authored cutscene JSON. When set, it takes precedence over Path Target.";
            let w = room(ui).clamp(140.0, 260.0);
            if let Some(v) = name_box(
                ui,
                st,
                "cutscene_file",
                w,
                current.trim(),
                &names,
                enabled,
                t,
            ) {
                put(st.thing, b, "cutscene_file", Value::Str(v), refused);
            }
        }
        Field::Rgb255 {
            key,
            label,
            default,
        } => {
            label_cell(ui, label, enabled);
            let mut rgb = forms::rgb255(b, key, default);
            let before = rgb;
            crate::qt::colour_button(ui, &mut rgb, enabled);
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
                if let Some(v) = pick(
                    ui,
                    "parent_mover",
                    &current,
                    &names,
                    " (missing)",
                    enabled,
                    "",
                ) {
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
                    put(
                        st.thing,
                        b,
                        "path_target",
                        Value::Str(String::new()),
                        refused,
                    );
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
                if let Some(v) = pick(
                    ui,
                    "path_target",
                    &current,
                    &names,
                    " (missing)",
                    on,
                    "The path node the light travels to first",
                ) {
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
        Field::Asset {
            key,
            label,
            dir,
            fallback,
            exts,
            strip,
            placeholder,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            // (On a narrow page the buttons go under the path.)
            let all = room(ui).max(150.0);
            let narrow = all < 270.0;
            let lines = |ui: &mut egui::Ui| {
                let mut shown = current.as_str();
                let w = if narrow { all - 8.0 } else { all - 150.0 };
                let line = egui::TextEdit::singleline(&mut shown)
                    .desired_width(w)
                    .hint_text(placeholder);
                tip(ui.add_enabled(enabled, line), t);
                ui.horizontal(|ui| {
                    let browse = ui.add_enabled(
                        enabled,
                        egui::Button::new("Browse...").min_size(vec2(80.0, 0.0)),
                    );
                    if browse.clicked() {
                        let start = if st.root.join(dir).is_dir() {
                            dir
                        } else {
                            fallback
                        };
                        st.assets
                            .insert(key, forms::project_assets(&st.root, start, exts));
                    }
                    let files = st.assets.get(key).map_or(&[][..], Vec::as_slice);
                    let id = ui.make_persistent_id(("asset", key));
                    let mut chosen = crate::asset_pick::popup(
                        &browse,
                        id,
                        &st.root,
                        files,
                        &current,
                        strip,
                        &format!("No pictures under {dir}"),
                        crate::asset_pick::Other {
                            kind: crate::file_dialog::FileKind {
                                label: "Images",
                                extensions: exts,
                            },
                            into: dir,
                            inside: if strip.is_empty() {
                                &["assets/"]
                            } else {
                                std::slice::from_ref(&strip)
                            },
                        },
                    )
                    .map(|f| f.strip_prefix(strip).unwrap_or(&f).to_string());
                    let clear = ui.add_enabled(
                        enabled && !current.is_empty(),
                        egui::Button::new("Clear").min_size(vec2(50.0, 0.0)),
                    );
                    if clear.clicked() {
                        chosen = Some(String::new());
                    }
                    if let Some(v) = chosen {
                        put(st.thing, b, key, Value::Str(v), refused);
                    }
                });
            };
            if narrow {
                ui.vertical(lines);
            } else {
                ui.horizontal(lines);
            }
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
                put(
                    st.thing,
                    b,
                    forms::REGION,
                    forms::region_value(boxes),
                    refused,
                );
            }
        }
        Field::Text {
            key,
            label,
            placeholder,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let initial = || forms::text_of(b, key, "");
            if let Some(text) = text_field(
                ui,
                st,
                key.to_string(),
                initial,
                wide,
                placeholder,
                enabled,
                t,
            ) {
                if text != forms::text_of(b, key, "") {
                    put(st.thing, b, key, Value::Str(text), refused);
                }
            }
        }
        Field::PercentSlider {
            key,
            label,
            lo,
            hi,
            default,
            signed,
            tip: t,
        } => {
            label_cell(ui, label, enabled);
            let v = forms::number(b, key, default).clamp(lo as f64 / 100.0, hi as f64 / 100.0);
            let mut pos = (v * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    enabled,
                    egui::Slider::new(&mut pos, lo..=hi).show_value(false),
                );
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / 100.0), refused);
                }
                ui.label(if signed {
                    format!("{pos:+}%")
                } else {
                    format!("{pos}%")
                });
            });
        }
        Field::Tint { key, tip: t } => {
            label_cell(ui, "Tint", enabled);
            let c = forms::colour_of(b, key, [1.0, 1.0, 1.0]);
            ui.horizontal(|ui| {
                let (r, picked) = crate::qt::colour_button_01(ui, c, enabled);
                tip(r, t);
                if let Some(c) = picked {
                    put(st.thing, b, key, forms::floats(c), refused);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Reset"))
                    .on_hover_text("No tint (white)")
                    .clicked()
                {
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
            if !labels.is_empty()
                && combo_tip(
                    ui,
                    "font",
                    220.0,
                    &mut idx,
                    &labels,
                    enabled,
                    "The font the decal's text is drawn in",
                )
            {
                put(st.thing, b, "font", Value::Str(names[idx].clone()), refused);
            }
        }
        Field::StartPrimary => {
            label_cell(ui, "Start", enabled);
            let primary = st.primary_start;
            let t = "Play starts at the primary PlayerStart, as does a WorldChanger whose Destination Spawn is <Primary>. \
                     To move it, make another PlayerStart primary.";
            if tip(check(ui, "Primary", primary, enabled && !primary), t).clicked()
                && enabled
                && !primary
            {
                st.make_primary = true;
            }
        }
        Field::PlayWith => {
            if !st.primary_start {
                return;
            }
            let said = forms::text_of(b, crate::play_with::KEY, "");
            if let Some(to) = crate::play_with::rows(ui, enabled, &said, &st.play_with) {
                put(st.thing, b, crate::play_with::KEY, Value::Str(to), refused);
            }
        }
        Field::SkyImage => {
            if !st.primary_start {
                return;
            }
            label_cell(ui, "Sky image", enabled);
            let value = forms::text_of(b, "sky_image", "").trim().to_string();
            let custom = !value.is_empty() && !forms::SKY_PRESETS.iter().any(|(_, p)| *p == value);
            let mut shown: Vec<String> = forms::SKY_PRESETS
                .iter()
                .map(|(n, _)| n.to_string())
                .collect();
            if custom {
                let base = value.rsplit('/').next().unwrap_or(&value);
                shown.push(format!("Custom: {base}"));
            }
            let mut idx = forms::SKY_PRESETS
                .iter()
                .position(|(_, p)| *p == value)
                .unwrap_or(if custom { 3 } else { 0 });
            let labels: Vec<&str> = shown.iter().map(String::as_str).collect();
            ui.horizontal(|ui| {
                let t = "Background panorama used in the editor and Play mode. Choose Cloudy sky or Space, or Browse for a \
                         custom 360-degree image.";
                let before = idx;
                if combo_tip(ui, "sky_image", 200.0, &mut idx, &labels, enabled, t) && idx != before && idx < 3 {
                    put(st.thing, b, "sky_image", Value::Str(forms::SKY_PRESETS[idx].1.into()), refused);
                }
                let browse = ui.add_enabled(enabled, egui::Button::new("Browse...")).on_hover_text("A panorama from assets/backgrounds/");
                if browse.clicked() {
                    let exts = ["png", "jpg", "jpeg", "bmp", "webp", "hdr", "exr"];
                    st.assets.insert("sky_image", forms::project_assets(&st.root, "assets/backgrounds", &exts));
                }
                let files = st.assets.get("sky_image").map_or(&[][..], Vec::as_slice);
                let id = ui.make_persistent_id("sky-browse");
                let mut chosen = crate::asset_pick::popup(&browse, id, &st.root, files, &value, "", "No panoramas under assets/backgrounds", crate::asset_pick::Other { inside: &["assets/backgrounds/"], ..crate::asset_pick::Other::new("Images", &["png", "jpg", "jpeg", "bmp", "webp", "hdr", "exr"], "assets/backgrounds") });
                let clear = ui.add_enabled(enabled && custom, egui::Button::new("Clear")).on_hover_text("Clear the selected custom panorama");
                if clear.clicked() {
                    chosen = Some(String::new());
                }
                if let Some(v) = chosen {
                    put(st.thing, b, "sky_image", Value::Str(v), refused);
                }
            });
        }
        Field::SkyCycle => {
            if !st.primary_start {
                return;
            }
            label_cell(ui, "Sky cycle", enabled);
            let set = fio_editor::sky_cycle_value(b);
            ui.horizontal(|ui| {
                let t = "The time of day passing slowly in Play: the sky panorama, the HD look and the lights moving from \
                         one keyframe to the next.";
                ui.add_enabled(enabled, egui::Label::new(forms::sky_cycle_summary(b)).wrap()).on_hover_text(t);
                if ui.add_enabled(enabled, egui::Button::new("Edit...")).clicked() {
                    st.cycle_text = Some(match &set {
                        Some(v) => fio_json::dumps_indent(v, 2),
                        None => forms::SKY_CYCLE_TEMPLATE.to_string(),
                    });
                }
                if ui.add_enabled(enabled && set.is_some(), egui::Button::new("Clear")).clicked() {
                    put(st.thing, b, "sky_cycle", Value::Str(String::new()), refused);
                }
            });
            // The dialog: the value as JSON, checked as it is typed; it is
            // stored only when it has no problem.
            if let Some(mut text) = st.cycle_text.take() {
                let mut open = true;
                let mut done = None;
                egui::Window::new("Sky cycle")
                    .collapsible(false)
                    .default_pos(st.cycle_at)
                    .default_size(CYCLE_SIZE)
                    .open(&mut open)
                    .show_dialog(ui.ctx(), |ui| {
                        let problems = forms::sky_cycle_problems(&text);
                        egui::ScrollArea::vertical()
                            .max_height(360.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut text)
                                        .code_editor()
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(18),
                                );
                            });
                        for p in &problems {
                            ui.colored_label(egui::Color32::from_rgb(0xff, 0x80, 0x60), p);
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(problems.is_empty(), egui::Button::new("OK"))
                                .clicked()
                            {
                                done = fio_json::parse(&text).ok();
                            }
                            if ui.button("Cancel").clicked() {
                                done = Some(Value::Null);
                            }
                        });
                    });
                match done {
                    Some(Value::Null) => {}
                    Some(v) => put(st.thing, b, "sky_cycle", v, refused),
                    None if open => st.cycle_text = Some(text),
                    None => {}
                }
            }
        }
        Field::SpawnFire => {
            if !forms::spawns_fire(b) {
                return;
            }
            label_cell(ui, "Fire", enabled);
            let current = forms::text_of(
                &forms::spawned(b),
                "fire_texture",
                forms::FIRE_VARIANTS[0].1,
            )
            .replace('\\', "/");
            let mut idx = forms::FIRE_VARIANTS
                .iter()
                .position(|(_, p)| *p == current)
                .unwrap_or(0);
            let labels: Vec<&str> = forms::FIRE_VARIANTS.iter().map(|(l, _)| *l).collect();
            if combo_tip(
                ui,
                "spawn_fire",
                130.0,
                &mut idx,
                &labels,
                enabled,
                "Which fire it spawns (when it spawns a FIRE Effect).",
            ) {
                forms::set_spawned(b, |sp| {
                    sp.insert(
                        "fire_texture",
                        Value::Str(forms::FIRE_VARIANTS[idx].1.into()),
                    );
                });
            }
        }
        Field::SpawnMonster => {
            let sp = forms::spawned(b);
            let random = forms::flag(&sp, "random", false);
            let mtype = forms::text_of(&sp, "monster_type", "human");
            let on = enabled && !random;
            label_cell(ui, "Monster Type", on);
            let mut ti = forms::MONSTER_TYPES
                .iter()
                .position(|t| *t == mtype)
                .unwrap_or(0);
            if combo(ui, "spawn_mtype", 130.0, &mut ti, &forms::MONSTER_TYPES, on) {
                forms::set_spawned(b, |sp| {
                    // (Its size, variant and colour are the type's, as a placed one's.)
                    let own = ["sprite_width", "sprite_height"].map(|k| sp.contains_key(k));
                    forms::set_thing(
                        sp,
                        "monster_type",
                        Value::Str(forms::MONSTER_TYPES[ti].into()),
                    );
                    for (k, own) in ["sprite_width", "sprite_height"].into_iter().zip(own) {
                        if !own {
                            sp.remove(k);
                        }
                    }
                });
            }
            ui.end_row();
            let shown_type = forms::MONSTER_TYPES[ti];
            let variants = forms::monster_variants(shown_type);
            let cur = forms::text_of(&sp, "variant", "<None>");
            let mut vi = variants.iter().position(|v| *v == cur).unwrap_or(0);
            let flies = shown_type == "flying";
            label_cell(ui, "Variant", on);
            let names = variant_names(shown_type, variants);
            let hint = if flies { VARIANT_TIP } else { "Sprite variant" };
            if combo_tip(ui, "spawn_variant", 130.0, &mut vi, &names, on, hint) {
                forms::set_spawned(b, |sp| {
                    let own = ["sprite_width", "sprite_height"].map(|k| sp.contains_key(k));
                    forms::set_thing(sp, "variant", Value::Str(variants[vi].into()));
                    for (k, own) in ["sprite_width", "sprite_height"].into_iter().zip(own) {
                        if !own {
                            sp.remove(k);
                        }
                    }
                });
            }
            if flies {
                ui.end_row();
                label_cell(ui, "Colour", on);
                let mut rgb = forms::rgb255(&sp, "tint", flyer_colour(&sp));
                let r = crate::qt::colour_button(ui, &mut rgb, on);
                if tip(r, FLYER_TIP).changed() {
                    forms::set_spawned(b, |sp| {
                        let rgb = rgb.map(|c| Value::Int(i64::from(c))).to_vec();
                        sp.insert("tint", Value::Array(rgb));
                    });
                }
            }
            if shown_type == "human" && !random {
                if let Some(own) = suit_colour(variants[vi]) {
                    ui.end_row();
                    label_cell(ui, "Suit Colour", on);
                    let mut rgb = forms::rgb255(&sp, "tint", own);
                    let r = crate::qt::colour_button(ui, &mut rgb, on);
                    if r.changed() {
                        forms::set_spawned(b, |sp| {
                            sp.insert(
                                "tint",
                                Value::Array(rgb.map(|c| Value::Int(i64::from(c))).to_vec()),
                            );
                        });
                    }
                }
                if let Some(v) =
                    helmet_row(ui, variants[vi], &forms::text_of(&sp, "helmet", ""), on)
                {
                    forms::set_spawned(b, |sp| {
                        sp.insert("helmet", Value::Str(v.into()));
                    });
                }
            }
            ui.end_row();
            ui.label("");
            if check(ui, "Spawn random type & variant each time", random, enabled).clicked()
                && enabled
            {
                // on_random: random drops the type and variant; off stores
                // what the combos show.
                forms::set_spawned(b, |sp| {
                    sp.insert("random", Value::Bool(!random));
                    if random {
                        sp.insert("monster_type", Value::Str(shown_type.into()));
                        sp.insert("variant", Value::Str(variants[vi].into()));
                    } else {
                        forms::remove(sp, &["monster_type", "variant"]);
                    }
                });
            }
        }
        Field::KeyValue => {}
        Field::PortalTarget => {
            label_cell(ui, "Portal Target", enabled);
            let current = forms::text_of(b, "portal_target", "");
            ui.horizontal(|ui| {
                let mut names = vec!["(none)".to_string()];
                names.extend(st.portals.iter().cloned());
                if let Some(v) = pick(
                    ui,
                    "portal_target",
                    &current,
                    &names,
                    " (missing)",
                    enabled,
                    "",
                ) {
                    put(st.thing, b, "portal_target", Value::Str(v), refused);
                }
                let r = ui.add_enabled(
                    enabled,
                    egui::Button::new("Select ->").min_size(vec2(70.0, 0.0)),
                );
                if r.on_hover_text("Select the linked portal in the viewport")
                    .clicked()
                {
                    st.select = Some(forms::text_of(b, "portal_target", ""));
                }
            });
        }
        Field::Shimmer => {
            label_cell(ui, "Shimmer", enabled);
            let mut idx = forms::shimmer_of(b);
            let t = "Blends the portal's edges into what is around it.\nOff: a hard edge.\nFeather: the edges fade into the \
                     surroundings.\nRim: feathered, with a faint rim of the Rim Colour.";
            if combo_tip(
                ui,
                "shimmer",
                110.0,
                &mut idx,
                &forms::SHIMMERS_SHOWN,
                enabled,
                t,
            ) {
                put(
                    st.thing,
                    b,
                    "shimmer",
                    Value::Str(forms::SHIMMERS[idx].into()),
                    refused,
                );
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
            // The outline is drawn in the Rim Colour too, and the rim's light.
            let lit = forms::flag(b, "rim_light", false) || forms::flag(b, "glare", false);
            if name == "rim" || lit || forms::flag(b, "show_rim", false) {
                ui.end_row();
                let colour = Field::Rgb255 {
                    key: "color",
                    label: "Rim Colour",
                    default: [255, 255, 255],
                };
                row(ui, &colour, enabled, b, st, refused);
            }
        }
        Field::Note(text) => {
            ui.add_enabled(enabled, egui::Label::new(text));
            ui.label("");
        }
        Field::Hint(text) | Field::Warn(text) => {
            ui.label("");
            let (colour, italic) = if matches!(f, Field::Hint(_)) {
                (egui::Color32::from_rgb(0x88, 0xaa, 0xff), true)
            } else {
                (egui::Color32::from_rgb(0xff, 0xac, 0x1c), false)
            };
            let mut t = egui::RichText::new(text).color(colour);
            if italic {
                t = t.italics();
            }
            ui.scope(|ui| {
                ui.set_max_width(wide);
                ui.add_enabled(enabled, egui::Label::new(t).wrap());
            });
        }
        Field::Representation => {
            label_cell(ui, "Representation", enabled);
            let mut idx = forms::is_billboard(b) as usize;
            let t = "Model renders the Prop as its 3D model. Sprite renders it as a camera-facing 2D sprite.";
            if combo_tip(
                ui,
                "representation",
                120.0,
                &mut idx,
                &["Model", "Sprite"],
                enabled,
                t,
            ) && idx != forms::is_billboard(b) as usize
            {
                forms::set_representation(b, idx == 0);
            }
        }
        Field::ModelPreset => {
            label_cell(ui, "Presets", enabled);
            let current = forms::text_of(b, "model_path", "");
            let (names, at) = forms::model_presets(&current);
            let labels: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut idx = at;
            let shown = if current.is_empty() {
                fio_entities::prop::DEFAULT_MODEL_PATH.to_string()
            } else {
                current.clone()
            };
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 96.0).clamp(140.0, 260.0);
                if combo_tip(ui, "model-preset", w, &mut idx, &labels, enabled, &shown)
                    && idx < fio_entities::prop::MODEL_PRESETS.len()
                {
                    forms::choose_model(b, fio_entities::prop::MODEL_PRESETS[idx].1);
                }
                let browse = ui
                    .add_enabled(enabled, egui::Button::new("Browse..."))
                    .on_hover_text("Load another model (.obj or .glb)");
                if browse.clicked() {
                    st.assets.insert(
                        "model_path",
                        forms::project_assets(&st.root, "assets/models", &["obj", "glb"]),
                    );
                }
                let files = st.assets.get("model_path").map_or(&[][..], Vec::as_slice);
                let id = ui.make_persistent_id("model-browse");
                let chosen = crate::asset_pick::popup(
                    &browse,
                    id,
                    &st.root,
                    files,
                    &current,
                    "assets/models/",
                    "No models under assets/models",
                    crate::asset_pick::Other::new("Model Files", &["obj", "glb"], "assets/models"),
                );
                if let Some(path) = chosen {
                    forms::choose_model(b, &path);
                }
            });
        }
        Field::BarrelVariant => {
            use fio_entities::prop::{oil_barrel_variant, OIL_BARREL_VARIANTS};
            label_cell(ui, "Variant", enabled);
            if b.get("explosive").is_some_and(Value::truthy) {
                let t = "A barrel that explodes is always red, with a fire sign on it.\nUntick Explodes for the others: blue, orange, avocado, black\nand white.";
                combo_tip(ui, "barrel-red", 120.0, &mut 0, &["Red"], false, t);
                return;
            }
            let current =
                oil_barrel_variant(&forms::text_of(b, "model_path", "")).unwrap_or("Blue");
            let mut idx = OIL_BARREL_VARIANTS
                .iter()
                .position(|(n, _)| *n == current)
                .unwrap_or(0);
            let labels: Vec<&str> = OIL_BARREL_VARIANTS.iter().map(|(n, _)| *n).collect();
            let t = "How the barrel looks. It behaves the same.\nWhite takes any colour you pick, but for red: only a barrel\nthat explodes is red.";
            if combo_tip(ui, "barrel-variant", 120.0, &mut idx, &labels, enabled, t)
                && labels[idx] != current
            {
                put(
                    st.thing,
                    b,
                    "model_path",
                    Value::Str(OIL_BARREL_VARIANTS[idx].1.into()),
                    refused,
                );
            }
            if labels[idx] == "White" {
                ui.end_row();
                label_cell(ui, "Colour", enabled);
                let mut rgb = forms::rgb255(b, "tint", [255; 3]);
                let r = crate::qt::colour_button(ui, &mut rgb, enabled);
                let t = "The colour of its paint. The rust stays rust.\nExample: yellow, for a warehouse. Red turns to orange.";
                if tip(r, t).changed() {
                    let of = rgb.map(|c| f64::from(c) / 255.0);
                    let of = fio_entities::prop::barrel_paint(of);
                    let rgb = of.map(|c| Value::Int((c * 255.0).round() as i64)).to_vec();
                    put(st.thing, b, "tint", Value::Array(rgb), refused);
                }
            }
        }
        Field::Vector { key, label } => {
            label_cell(ui, label, enabled);
            let own = match b.get(key) {
                Some(Value::Array(a)) if a.len() == 3 => a.clone(),
                _ => vec![Value::Int(0); 3],
            };
            let mut done = None;
            ui.horizontal(|ui| {
                for (i, v) in own.iter().enumerate() {
                    if text_field(
                        ui,
                        st,
                        format!("{key}#{i}"),
                        || py_str(v),
                        50.0,
                        "",
                        enabled,
                        "",
                    )
                    .is_some()
                    {
                        done = Some(i);
                    }
                }
            });
            if let Some(i) = done {
                let typed = st
                    .bufs
                    .get(&format!("{key}#{i}"))
                    .and_then(|t| t.trim().parse::<f64>().ok().filter(|v| v.is_finite()));
                if let Some(x) = typed.filter(|x| Value::Float(*x) != own[i]) {
                    let mut out = own;
                    out[i] = Value::Float(x);
                    put(st.thing, b, key, Value::Array(out), refused);
                    st.component = Some((key, i));
                }
            }
        }
        Field::SpriteSize => {
            label_cell(ui, "Sprite Size", enabled);
            let size = forms::sprite_size(b);
            ui.horizontal(|ui| {
                for (i, v) in size.iter().enumerate() {
                    let mut x = v.clamp(1.0, 4096.0);
                    if ui
                        .add_enabled(
                            enabled,
                            egui::DragValue::new(&mut x)
                                .range(1.0..=4096.0)
                                .speed(0.25)
                                .fixed_decimals(1),
                        )
                        .changed()
                    {
                        forms::set_sprite_size(b, i, (x * 10.0).round() / 10.0);
                    }
                }
            });
        }
        Field::File {
            key,
            label,
            dir,
            exts,
            tip: about,
        } => {
            label_cell(ui, label, enabled);
            let current = forms::text_of(b, key, "");
            ui.horizontal(|ui| {
                let mut shown = current.as_str();
                let w = (ui.available_width() - 44.0).max(120.0);
                let named = ui.add_enabled(
                    enabled,
                    egui::TextEdit::singleline(&mut shown).desired_width(w),
                );
                tip(named, about);
                let browse = tip(
                    ui.add_enabled(enabled, egui::Button::new("...").min_size(vec2(30.0, 0.0))),
                    about,
                );
                if browse.clicked() {
                    st.assets
                        .insert(key, forms::project_assets(&st.root, dir, exts));
                }
                let files = st.assets.get(key).map_or(&[][..], Vec::as_slice);
                let id = ui.make_persistent_id(("file", key));
                let chosen = crate::asset_pick::popup(
                    &browse,
                    id,
                    &st.root,
                    files,
                    &current,
                    "",
                    &format!("No pictures under {dir}"),
                    crate::asset_pick::Other::new("Images", exts, dir),
                );
                if let Some(v) = chosen {
                    put(st.thing, b, key, Value::Str(v), refused);
                }
            });
        }
        Field::Sound { key } => {
            label_cell(ui, "Sound File", enabled);
            let current = forms::text_of(b, key, "");
            ui.horizontal(|ui| {
                let mut shown = current.as_str();
                let w = (ui.available_width() - 90.0).max(120.0);
                ui.add_enabled(enabled, egui::TextEdit::singleline(&mut shown).desired_width(w));
                let browse = tip(
                    ui.add_enabled(enabled, egui::Button::new("Browse...")),
                    "Choose a sound from assets/sounds or assets/music\n(or double-click one in the Asset Browser's Audio tab).",
                );
                if browse.clicked() {
                    st.assets.insert(key, fio_app::asset_browser::speaker_sounds(&st.root));
                }
                let files = st.assets.get(key).map_or(&[][..], Vec::as_slice);
                let id = ui.make_persistent_id(("sound", key));
                let chosen = crate::asset_pick::popup(&browse, id, &st.root, files, &current, "", "No sounds", crate::asset_pick::Other { inside: &["assets/sounds/", "assets/music/"], ..crate::asset_pick::Other::new("Sound Files", &["wav", "mp3", "ogg"], "assets/sounds") });
                if let Some(v) = chosen {
                    put(st.thing, b, key, Value::Str(v), refused);
                }
            });
        }
        Field::Destination => {
            label_cell(ui, "Destination Spawn", enabled);
            let current = forms::text_of(b, "destination_spawn", "");
            let mut names = forms::start_names(&st.root, &forms::text_of(b, "target_map", ""));
            if !current.is_empty() && !names.contains(&current) {
                // Never rewritten here: said to be missing.
                names.push(current.clone());
            }
            let missing = forms::start_names(&st.root, &forms::text_of(b, "target_map", "")).len()
                < names.len();
            let mut labels = vec!["<Primary>".to_string()];
            labels.extend(names.iter().cloned());
            if missing {
                *labels.last_mut().unwrap() += " (missing)";
            }
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let mut idx = names
                .iter()
                .position(|n| *n == current)
                .map_or(0, |i| i + 1);
            let was = idx;
            let t = "The PlayerStart the player arrives at in the target map: its primary start, or one by name.";
            if combo_tip(ui, "destination", 200.0, &mut idx, &labels, enabled, t) && idx != was {
                let name = idx
                    .checked_sub(1)
                    .map(|i| names[i].clone())
                    .unwrap_or_default();
                put(st.thing, b, "destination_spawn", Value::Str(name), refused);
            }
        }
        Field::Eye {
            spin,
            colour,
            tip: t,
        } => {
            // The spin's own two cells, the second shared with the eye.
            let Field::Spin {
                key,
                label,
                min,
                max,
                step,
                decimals,
                suffix,
                default,
                store,
                tip: spin_tip,
            } = *spin
            else {
                return;
            };
            label_cell(ui, label, enabled);
            ui.horizontal(|ui| {
                spin_box(
                    ui,
                    key,
                    [min, max, step],
                    decimals,
                    suffix,
                    default,
                    store,
                    spin_tip,
                    enabled,
                    b,
                    st,
                    refused,
                );
                if eye(ui, st.eye, colour, t).clicked() {
                    st.eye_action = Some(!st.eye);
                }
            });
        }
        Field::Preview(what) => {
            use forms::Preview as P;
            ui.label("");
            let (text, t) = match what {
                P::Mover => ("Preview Movement", ""),
                P::Door => ("Preview Door", ""),
                P::Rotate => (
                    "Preview Rotate",
                    "Rotate the model in the 3D view, as it will in Play (Turn to angle: there and back again). Stops when pressed \
                     again, the selection changes or Play starts; the model goes back as placed.",
                ),
                P::Shake => ("Test shake", "Shake the 3D view once, as it would in Play. Only the view moves."),
                P::Explosion => (
                    "Play explosion",
                    "Play this Effect's explosion in the 3D view, with its light, sound and particles. In the editor it is a \
                     preview (nothing changes, no outputs fire); in Play it sends Explode.",
                ),
            };
            // Room left for the mark, which Fio UI's font has no glyph for.
            let text = format!("     {}", if st.previewing { "Stop Preview" } else { text });
            let r = ui
                .add_enabled_ui(enabled, |ui| {
                    crate::windows_ui::button(ui, &text, st.previewing)
                })
                .inner;
            let c = pos2(r.rect.min.x + 19.0, r.rect.center().y);
            if st.previewing {
                ui.painter().rect_filled(
                    Rect::from_center_size(c, vec2(9.0, 9.0)),
                    0.0,
                    Color32::WHITE,
                );
            } else {
                let tri = [(-4.0, -5.0), (5.0, 0.0), (-4.0, 5.0)].map(|(x, y)| c + vec2(x, y));
                ui.painter().add(egui::Shape::convex_polygon(
                    tri.to_vec(),
                    crate::qt::p().text,
                    egui::Stroke::NONE,
                ));
            }
            if tip(r, t).clicked() && enabled {
                st.preview = Some(what);
            }
        }
        Field::DoorKey => crate::customise_ui::door_key(ui, enabled, b, st),
        Field::Inventory => inventory(ui, enabled, b, st, refused),
        Field::CustomiseSprites => crate::customise_ui::row(ui, enabled, b, st),
        Field::Flames(what) => {
            ui.label("");
            let on = st.flames.is_some();
            let t = format!(
                "When {what} explodes, fires are left burning around where it was: a LogicSpawner wired to its OnExplode output, \
                 added for you (and removed again when this is unticked)."
            );
            if check(ui, "Leaves flames behind", on, enabled)
                .on_hover_text(t)
                .clicked()
                && enabled
            {
                st.flames_action = Some(forms::Flames::Leave(!on));
            }
            if let Some((name, fire)) = &st.flames {
                ui.end_row();
                ui.label("");
                let r = crate::windows_ui::button(ui, &format!("Select fire spawner ({name})"), false)
                    .on_hover_text("Select the LogicSpawner that scatters the fires, to adjust it like any entity.");
                if r.clicked() {
                    st.flames_action = Some(forms::Flames::Select);
                }
                ui.end_row();
                label_cell(ui, "Fires", enabled);
                let mut idx = forms::FIRE_VARIANTS
                    .iter()
                    .position(|(_, p)| p == fire)
                    .unwrap_or(0);
                let labels: Vec<&str> = forms::FIRE_VARIANTS.iter().map(|(l, _)| *l).collect();
                let was = idx;
                if combo_tip(
                    ui,
                    "flames",
                    130.0,
                    &mut idx,
                    &labels,
                    enabled,
                    "Which fire the explosion's fire spawner scatters.",
                ) && idx != was
                {
                    st.flames_action = Some(forms::Flames::Fire(forms::FIRE_VARIANTS[idx].1));
                }
            }
        }
        Field::PropCollision => {
            label_cell(ui, "Collision", enabled);
            let current = forms::prop_collision_label(b);
            let labels: Vec<&str> = forms::PROP_COLLISION_CHOICES
                .iter()
                .map(|(l, _)| *l)
                .collect();
            let mut idx = labels.iter().position(|l| *l == current).unwrap_or(0);
            let t = "Off: nothing collides with it; the player walks through.\n\
                     AABB: it collides as a box around its model. Cheap.\n\
                     Mesh: it collides as its model's actual shape. Costs more, in proportion to the model's triangles.\n\
                     Simplified: it collides as a few convex pieces fitted to its model -- its collision file's, else generated. \
                     Cheap and close; the default for new models (settings.ini simplified_collision).\n\
                     A Prop shown as a sprite has no model, so does not collide.";
            if combo_tip(ui, "prop-collision", 130.0, &mut idx, &labels, enabled, t)
                && labels[idx] != current
            {
                forms::set_prop_collision(b, labels[idx]);
            }
        }
        Field::CollisionShow => {
            ui.label("");
            let on = st.collision.show;
            if check(ui, "Show", on, enabled)
                .on_hover_text(fio_app::collision::SHOW_TIP)
                .clicked()
                && enabled
            {
                st.collision.show = !on;
                st.collision_action = Some(fio_app::collision::Action::Show(!on));
            }
        }
        Field::CollisionStatus => {
            ui.label("");
            // `_Style.TARGETED`: bold green on dark green, a green border.
            let text = egui::RichText::new(&st.collision.status)
                .strong()
                .color(egui::Color32::from_rgb(0x00, 0xFF, 0x00));
            egui::Frame::NONE
                .fill(egui::Color32::from_rgb(0x1a, 0x3d, 0x1a))
                .stroke(egui::Stroke::new(
                    1.0,
                    egui::Color32::from_rgb(0x00, 0xAA, 0x00),
                ))
                .inner_margin(2.0)
                .show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.add(egui::Label::new(text).wrap());
                });
        }
        Field::CollisionButtons => {
            use fio_app::collision::{Action, BUTTON_TIPS};
            ui.label("");
            let buttons = st.collision.buttons();
            ui.horizontal(|ui| {
                for (((text, on), tip_text), action) in buttons.into_iter().zip(BUTTON_TIPS).zip([
                    Action::Edit,
                    Action::Save,
                    Action::Discard,
                ]) {
                    if ui
                        .add_enabled(enabled && on, egui::Button::new(text))
                        .on_hover_text(tip_text)
                        .clicked()
                    {
                        st.collision_action = Some(action);
                    }
                }
            });
        }
        Field::Collect(c) => collect_row(ui, c, enabled, b, st),
        Field::Explodes => {
            ui.label("");
            let on = b.get("explosive").is_some_and(Value::truthy);
            let t = "Shots, projectiles and other explosions damage it. Once it has taken its Health it explodes: the model \
                     is removed and, at that same moment, an EXPLOSION Effect is spawned where it was and goes off with the \
                     settings below -- everything within the Radius takes the Damage and is pushed away, other explosive \
                     props too, which may go off in turn.";
            if check(ui, "Explodes", on, enabled)
                .on_hover_text(t)
                .clicked()
                && enabled
            {
                let own = forms::set_explosive(b, !on);
                st.own.extend(own);
            }
        }
        Field::Loudness { key, label, tip: t } => {
            label_cell(ui, label, enabled);
            let v = if key == "explosion_volume" {
                fio_entities::prop::explosion_volume(b)
            } else {
                fio_entities::prop::explosion_shake(b)
            };
            let mut pos = (v * 100.0).round() as i64;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    enabled,
                    egui::Slider::new(&mut pos, 0..=100).show_value(false),
                );
                if tip(r, t).changed() {
                    put(st.thing, b, key, Value::Float(pos as f64 / 100.0), refused);
                }
                ui.add_sized(vec2(44.0, 20.0), egui::Label::new(format!("{pos} %")));
            });
        }
        Field::Wreck => {
            label_cell(ui, "Wreck", enabled);
            let current = fio_entities::prop::wreck_of(b);
            let labels: Vec<&str> = forms::WRECK_NAMES.iter().map(|(_, l)| *l).collect();
            let mut idx = forms::WRECK_NAMES
                .iter()
                .position(|(k, _)| *k == current)
                .unwrap_or(0);
            let t = "What is left after it explodes.\n\
                     Pieces: it breaks into shards and is gone.\n\
                     Husk stays: a burnt shell is knocked over and skids, a small hop at most.\n\
                     Husk launched: a burnt shell is thrown, as hard as Launch strength.\n\
                     A husk stays whole (no shards) and needs physics on.";
            if combo_tip(ui, "wreck", 150.0, &mut idx, &labels, enabled, t)
                && forms::WRECK_NAMES[idx].0 != current
            {
                forms::set_wreck(b, forms::WRECK_NAMES[idx].0);
            }
        }
        Field::Fuse => {
            label_cell(ui, "Fuse", enabled);
            let current = fio_entities::prop::fuse_of(b);
            let labels: Vec<&str> = forms::FUSE_NAMES.iter().map(|(_, l)| *l).collect();
            let mut idx = forms::FUSE_NAMES
                .iter()
                .position(|(k, _)| *k == current)
                .unwrap_or(0);
            let t = "When it catches fire.\n\
                     Damage speeds it up: it catches when nearly out of health (a quarter left); every further hit shortens \
                     the burn, and one hit bigger than its health explodes it at once.\n\
                     Fixed: it catches when its health is gone and burns the full Burn time.\n\
                     Needs a Burn time above 0.";
            if combo_tip(ui, "fuse", 190.0, &mut idx, &labels, enabled, t)
                && forms::FUSE_NAMES[idx].0 != current
            {
                put(
                    st.thing,
                    b,
                    "fuse",
                    Value::Str(forms::FUSE_NAMES[idx].0.into()),
                    refused,
                );
            }
        }
        Field::Topples => {
            ui.label("");
            let on = b.get("topples").is_some_and(Value::truthy);
            let t = "Needs Solid; ticking this ticks it. Knocked hard enough -- run into, hit by another prop, dropped, or \
                     stood on a steep slope -- it goes over and lies on its side, rolling across its length. Picking it up \
                     stands it up again. A prop that rolls like a ball does not.";
            if check(ui, "Falls over like a barrel", on, enabled)
                .on_hover_text(t)
                .clicked()
                && enabled
            {
                forms::set_topples(b, !on);
            }
        }
        Field::PhysicsShape => {
            label_cell(ui, "Collision Shape", enabled);
            let mut idx = 2;
            let t = "A prop_physics always collides as its Simplified shape: a few convex pieces fitted to its model (its \
                     collision file's, else generated) -- close to its real shape and far cheaper than its triangles. Show \
                     draws it; Edit changes it.";
            combo_tip(
                ui,
                "physics-shape",
                130.0,
                &mut idx,
                &["AABB", "Mesh", "Simplified"],
                false,
                t,
            );
        }
        Field::CollisionSize => {
            ui.add_enabled(enabled, egui::Label::new("Collision Size:"))
                .on_hover_text("Custom collision box size (0,0,0 = automatic model bounds)");
            // The boxes' texts are read when the page is built, not each frame.
            let n = match b.get("collision_size").filter(|v| v.truthy()) {
                Some(Value::Array(a)) => a.len().min(3),
                Some(_) => 1,
                None => 3,
            };
            let mut done = false;
            ui.horizontal(|ui| {
                for (i, axis) in ["X:", "Y:", "Z:"].iter().enumerate().take(n) {
                    ui.add_enabled(enabled, egui::Label::new(*axis));
                    let initial = || forms::collision_size_texts(b).swap_remove(i);
                    done |= text_field(
                        ui,
                        st,
                        format!("collision_size#{i}"),
                        initial,
                        50.0,
                        "",
                        enabled,
                        "",
                    )
                    .is_some();
                }
            });
            if done {
                let typed: Option<Vec<f64>> = (0..n)
                    .map(|i| {
                        st.bufs
                            .get(&format!("collision_size#{i}"))
                            .and_then(|t| t.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
                    })
                    .collect();
                if let Some(v) = typed.filter(|v| v.len() == 3) {
                    forms::set_collision_size(b, [v[0], v[1], v[2]]);
                    st.own.push("collision_size");
                }
            }
        }
        Field::Heading(_) => {}
        Field::Group { .. }
        | Field::Section { .. }
        | Field::When { .. }
        | Field::Enabled { .. }
        | Field::Rows(_)
        | Field::Pairs(_)
        | Field::Swap
        | Field::HdSky => {}
    }
}

/// A prop_physics's Interaction and Collection rows (`_build_collect_ui`).
fn collect_row(
    ui: &mut egui::Ui,
    c: forms::Collect,
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
) {
    use forms::Collect;
    match c {
        Collect::Interaction => {
            ui.label("");
            ui.horizontal(|ui| {
                let carry = b.get("carry_enabled").is_some_and(Value::truthy);
                if check(ui, "Carryable", carry, enabled)
                    .on_hover_text("Allow the player to carry and drop this Prop.")
                    .clicked()
                    && enabled
                {
                    forms::set_thing(b, "carry_enabled", Value::Bool(!carry));
                }
                ui.add_space(18.0);
                let collect = b.get("collect_enabled").is_some_and(Value::truthy);
                let r = check(ui, "Collectible", collect, enabled)
                    .on_hover_text("Let the player collect this Prop as a gameplay item.");
                if r.clicked() && enabled {
                    forms::set_collectible(b, !collect, &st.lists.items);
                    st.collection = true;
                }
            });
        }
        Collect::Kind => {
            label_cell(ui, "Collect as", enabled);
            const KINDS: [(&str, &str); 7] = [
                ("health", "Med health"),
                ("sml_health", "Sml health"),
                ("ammo", "Shotgun ammo"),
                ("rockets", "Rocket ammo"),
                ("item", "Item"),
                ("key", "Key"),
                ("event", "Event only"),
            ];
            let current = fio_entities::prop::collect_kind(b);
            let mut idx = KINDS.iter().position(|(k, _)| *k == current).unwrap_or(0);
            let labels: Vec<&str> = KINDS.iter().map(|(_, l)| *l).collect();
            let t = "What it gives. Med health stops at the maximum; Sml health may go over it for a while. Shotgun ammo is for every weapon that uses ammo but the rocket\nlauncher, your own items too. Rocket ammo is for the rocket launcher.\nThe pistol needs none. For example: 3 rockets on the way to a rocket launcher.";
            if combo_tip(ui, "collect-kind", 120.0, &mut idx, &labels, enabled, t)
                && KINDS[idx].0 != current
            {
                forms::set_collect_type(b, KINDS[idx].0, &st.lists.items);
                st.collection = true;
            }
        }
        Collect::Item => {
            label_cell(ui, "Item", enabled);
            let choices = st.lists.items.choices();
            let current = forms::text_of(b, "collect_item", "gun1");
            let at = choices.iter().position(|(_, id)| *id == current);
            let mut idx = at.unwrap_or(0);
            let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
            let t = "The item this Prop gives. Redefine the custom items in Tools > Custom Items.";
            // An unknown item shows the first; picking that changes nothing.
            if combo_tip(ui, "collect-item", 180.0, &mut idx, &labels, enabled, t)
                && idx != at.unwrap_or(0)
            {
                forms::set_collect_item(b, choices[idx].1, &st.lists.items);
                st.collection = true;
            }
        }
        Collect::Key => {
            label_cell(ui, "Key", enabled);
            let current =
                forms::text_of(b, "collect_key_name", fio_entities::prop::DEFAULT_KEY_NAME);
            let at = forms::KEY_LABELS.iter().position(|(k, _)| *k == current);
            let mut idx = at.unwrap_or(0);
            let labels: Vec<&str> = forms::KEY_LABELS.iter().map(|(_, l)| *l).collect();
            if combo(ui, "collect-key", 130.0, &mut idx, &labels, enabled) && idx != at.unwrap_or(0)
            {
                forms::set_collect_key(b, forms::KEY_LABELS[idx].0);
                st.collection = true;
            }
        }
        Collect::Activation => {
            label_cell(ui, "Collect on", enabled);
            let walk =
                forms::text_of(b, "collect_activation", "walk_over").to_lowercase() == "walk_over";
            let mut idx = if walk { 0 } else { 1 };
            if combo(
                ui,
                "collect-on",
                120.0,
                &mut idx,
                &["Walk over", "Use"],
                enabled,
            ) && (idx == 0) != walk
            {
                let v = if idx == 0 { "walk_over" } else { "use" };
                forms::set_thing(b, "collect_activation", Value::Str(v.into()));
            }
        }
        Collect::Sprite => {
            label_cell(ui, "Sprite", enabled);
            let shown = forms::collect_sprite_shown(b);
            ui.horizontal(|ui| {
                let mut text = shown.as_str();
                let w = (ui.available_width() - 152.0).max(100.0);
                ui.add_enabled(
                    enabled,
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(w)
                        .hint_text("Choose a custom sprite"),
                );
                let choose = ui.add_enabled(
                    enabled,
                    egui::Button::new("Choose…").min_size(vec2(80.0, 0.0)),
                );
                if choose.clicked() {
                    let files = forms::project_assets(
                        &st.root,
                        "assets/sprites",
                        &["png", "jpg", "jpeg", "bmp", "tga"],
                    );
                    st.assets.insert("collect_custom_sprite", files);
                }
                let files = st
                    .assets
                    .get("collect_custom_sprite")
                    .map_or(&[][..], Vec::as_slice);
                let id = ui.make_persistent_id("collect-sprite");
                let chosen = crate::asset_pick::popup(
                    &choose,
                    id,
                    &st.root,
                    files,
                    &shown,
                    "",
                    "No pictures under assets/sprites",
                    crate::asset_pick::Other::new(
                        "Images",
                        &["png", "jpg", "jpeg", "bmp", "tga"],
                        "assets/sprites",
                    ),
                );
                if let Some(rel) = chosen {
                    forms::choose_collect_sprite(b, &rel);
                    st.collection = true;
                }
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new("Clear").min_size(vec2(60.0, 0.0)),
                    )
                    .clicked()
                {
                    forms::clear_collect_sprite(b, &st.lists.items);
                    st.collection = true;
                }
            });
        }
        Collect::Respawn => {
            ui.label("");
            ui.horizontal(|ui| {
                let on = b.get("collect_respawns").is_some_and(Value::truthy);
                if check(ui, "Respawn", on, enabled).clicked() && enabled {
                    forms::set_thing(b, "collect_respawns", Value::Bool(!on));
                }
                // on_respawn_toggled: "after" and the time only while it respawns.
                if on {
                    ui.add_enabled(enabled, egui::Label::new("after"));
                    let mut t = forms::number(b, "collect_respawn_time", 20.0).clamp(0.1, 9999.0);
                    let r = ui.add_enabled(
                        enabled,
                        egui::DragValue::new(&mut t)
                            .range(0.1..=9999.0)
                            .speed(0.25)
                            .fixed_decimals(1)
                            .suffix(" sec"),
                    );
                    if r.changed() {
                        forms::set_thing(
                            b,
                            "collect_respawn_time",
                            Value::Float((t * 10.0).round() / 10.0),
                        );
                    }
                }
            });
            if b.get("collect_respawns").is_some_and(Value::truthy) {
                ui.label("");
                let on = fio_entities::prop::shows_respawn_timer(b);
                let t = "While it is away, show in its place how many seconds are left\nuntil it is back. For example: 8, 7, 6 ... where the shotgun was.";
                if check(ui, "Show countdown", on, enabled)
                    .on_hover_text(t)
                    .clicked()
                    && enabled
                {
                    forms::set_thing(b, "respawn_timer", Value::Bool(!on));
                }
            }
        }
        Collect::Lit => {
            ui.label("");
            let on = fio_entities::prop::pickup_is_lit(b);
            let t = "Shade this pickup by the world's lighting, so it is dark in a\ndark place. Off: drawn full bright, whatever the light.";
            if check(ui, "Lit by world", on, enabled)
                .on_hover_text(t)
                .clicked()
                && enabled
            {
                forms::set_thing(b, "collect_lit", Value::Bool(!on));
            }
        }
    }
}

/// The LogicState editor (`_build_keyvalue_group`).
fn key_value(
    ui: &mut egui::Ui,
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
    refused: &mut Vec<String>,
) {
    let teal = egui::Color32::from_rgb(0x9f, 0xde, 0xd6);
    if ui
        .add_enabled(enabled, egui::Button::new("Refresh Live Values"))
        .on_hover_text("Reload values from runtime storage")
        .clicked()
    {
        st.refresh = true;
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Store:").strong());
        let name = forms::text_of(b, "store_name", &forms::text_of(b, "name", ""));
        let r = text_field(
            ui,
            st,
            "store_name".into(),
            || name.clone(),
            (ui.available_width() - 4.0).max(160.0),
            "",
            enabled,
            "Stores that share a name share their values, from world to world and with plugins.",
        );
        if let Some(t) = r {
            put(
                st.thing,
                b,
                "store_name",
                Value::Str(t.trim().to_string()),
                refused,
            );
        }
    });
    let on = st.persistent || b.get("persistent").is_some_and(Value::truthy);
    let tip = "Keep the values when Fio is closed: they are written to a file in the folder \"persistence\", \
               and are there again the next time. Goes for every LogicState of this store name.\n\
               In the editor it counts only while Settings > Restore the world when leaving Play is off.";
    if check(ui, "Persistent", on, enabled)
        .on_hover_text(tip)
        .clicked()
    {
        st.persist = Some(!on);
    }
    let cap = forms::capacity(b);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Capacity:").strong());
        let mut c = cap;
        let r = ui
            .add_enabled(enabled, egui::DragValue::new(&mut c).range(1..=4096))
            .on_hover_text(
                "How many keys this store accepts before writes are refused and OnStoreFull fires.",
            );
        if r.changed() {
            put(st.thing, b, "capacity", Value::Int(c), refused);
        }
    });
    let rows = forms::state_rows(b, st.live.as_ref());
    // The designer defaults after this frame's edits: (key, value text). A
    // value Play made is shown, and is one only if it is edited.
    let mut table: Vec<(String, Option<String>)> = rows
        .iter()
        .map(|r| (r.key.clone(), r.default.clone()))
        .collect();
    let mut changed = false;
    egui::Frame::NONE.fill(egui::Color32::from_rgb(0x1e, 0x2b, 0x2a)).stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2f, 0x43, 0x40))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
            let w = ((ui.available_width() - 150.0) / 2.0).max(90.0);
            egui::Grid::new("kv-table").num_columns(4).striped(true).spacing(vec2(8.0, 4.0)).min_col_width(50.0).show(ui, |ui| {
                for h in ["Key", "Type", "Value", "State"] {
                    ui.label(egui::RichText::new(h).color(teal));
                }
                ui.end_row();
                for (i, forms::StateRow { key, kind, value, state, .. }) in rows.iter().enumerate() {
                    let selected = st.kv_row == Some(i);
                    let slot = format!("kv:{i}:{key}");
                    let k0 = key.clone();
                    let r = ui.allocate_ui(vec2(w, 24.0), |ui| text_field(ui, st, format!("{slot}:k"), || k0, w, "", enabled, "")).inner;
                    if let Some(t) = r {
                        if t != *key {
                            table[i].0 = t;
                            table[i].1.get_or_insert_with(|| value.clone());
                            changed = true;
                        }
                    }
                    ui.label(egui::RichText::new(*kind).color(teal)).on_hover_text(
                        "Inferred from the value. Write 5 for an integer, true for a boolean, or name the type in an I/O \
                         parameter (key:string=007).",
                    );
                    let v0 = value.clone();
                    let r = ui.allocate_ui(vec2(w, 24.0), |ui| text_field(ui, st, format!("{slot}:v"), || v0, w, "", enabled, "")).inner;
                    if let Some(t) = r {
                        if t != *value {
                            table[i].1 = Some(t);
                            changed = true;
                        }
                    }
                    let (state, [r, g, blue], what) = state.shown();
                    let state = egui::RichText::new(state).color(egui::Color32::from_rgb(r, g, blue));
                    let state = if selected { state.underline() } else { state };
                    if ui
                        .add(egui::Label::new(state).sense(Sense::click()))
                        .on_hover_text(format!("{what} Click to select the row."))
                        .clicked()
                    {
                        st.kv_row = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
    });
    ui.horizontal(|ui| {
        if ui
            .add_enabled(enabled, egui::Button::new("Add Key"))
            .clicked()
        {
            if (table.len() as i64) < cap {
                let existing: Vec<String> = table.iter().map(|(k, _)| k.clone()).collect();
                table.push((forms::unused_state_key(&existing), Some("value".into())));
                changed = true;
            } else {
                refused.push(format!("Logic state store is full ({cap} keys)."));
            }
        }
        let can_remove = enabled && st.kv_row.is_some_and(|r| r < table.len());
        if ui
            .add_enabled(can_remove, egui::Button::new("Remove Selected"))
            .clicked()
        {
            if let Some(r) = st.kv_row.take() {
                table.remove(r);
                changed = true;
            }
        }
    });
    ui.label(
        egui::RichText::new(format!(
            "{} / {cap} designer keys",
            rows.iter().filter(|r| r.default.is_some()).count()
        ))
        .italics()
        .small()
        .color(egui::Color32::from_rgb(0x88, 0x88, 0x88)),
    );
    if changed {
        let table: Vec<(String, String)> = table
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?)))
            .collect();
        forms::write_back_kv(b, &table);
        // The rows are drawn again from the store: old cells go.
        st.bufs.retain(|k, _| !k.starts_with("kv:"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_typed_or_chosen_from_the_list() {
        let ctx = egui::Context::default();
        let mut st = FormState::default();
        let mut current = String::new();
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>, current: &mut String| {
            time += 0.2;
            let (mut at, mut got) = (egui::Pos2::ZERO, None);
            let input = egui::RawInput {
                events,
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                at = ui.cursor().min;
                got = name_box(
                    ui,
                    &mut st,
                    "team",
                    200.0,
                    current,
                    &["(none)", "1", "2"],
                    true,
                    "",
                );
            })
            .textures_delta
            .clear();
            if let Some(v) = &got {
                *current = v.clone();
            }
            (at, got)
        };
        let click = |p: egui::Pos2| {
            let press = |pressed| egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            [
                vec![egui::Event::PointerMoved(p)],
                vec![press(true)],
                vec![press(false)],
            ]
        };
        let (at, _) = frame(vec![], &mut current);
        // Typed in the box, done by Enter.
        for e in click(at + vec2(40.0, 13.0)) {
            frame(e, &mut current);
        }
        frame(vec![egui::Event::Text(" red ".into())], &mut current);
        let key = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let got: Vec<_> = [vec![key], vec![]]
            .into_iter()
            .filter_map(|e| frame(e, &mut current).1)
            .collect();
        assert_eq!(got, ["red"]);
        // The arrow opens the list; its first row is none.
        for e in click(at + vec2(190.0, 13.0)) {
            frame(e, &mut current);
        }
        frame(vec![], &mut current);
        let mut got = Vec::new();
        for e in click(at + vec2(40.0, 26.0 + 4.0 + 16.0)) {
            got.extend(frame(e, &mut current).1);
        }
        assert_eq!(got, [""]);
    }
}
