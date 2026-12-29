//! LogicSwap's page of the property editor (its targets, its looks and their
//! rows), "Swap these...", and the 3D view showing a look: the map is made so
//! while the scene reads it, and is as it was again before anything else
//! does.

use egui::{pos2, vec2, Color32, RichText, Sense};
use fio_dice::Seeding;
use fio_editor::swap_edit::{new_look, new_row, uses, Uses};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_logic::swap::{wrong_condition, Swap, What, CABLES};
use fio_sim::swaps::{Preview, Shown};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::asset_pick::Other;
use crate::forms_ui::{combo_tip, text_field, FormState};
use crate::App;
use fio_app::filters::Visgroup;

/// What the page shows beside the record.
#[derive(Default)]
pub(crate) struct SwapPage {
    /// The edit of the map it was read at.
    read_at: Option<[u64; 2]>,
    /// Each target: its UUID and what it is called; none that is gone.
    pub(crate) targets: Vec<(String, Option<String>)>,
    pub(crate) uses: Uses,
    /// The map's visgroups: UUID, name.
    pub(crate) groups: Vec<(String, String)>,
    /// Those selected beside it that are no targets yet.
    pub(crate) others: usize,
    /// They are picked in the views now.
    pub(crate) picking: bool,
    /// Something in the map is wired to it, and the names LogicStates have.
    pub(crate) wired: bool,
    pub(crate) stores: Vec<String>,
    /// "Start here" is asked for; it opens by itself.
    pub(crate) guide: bool,
    pub(crate) guide_itself: bool,
    /// The guide asks no more what the rest becomes.
    pub(crate) told: bool,
    /// What the 3D view shows of it, and whether Play begins with that roll.
    pub(crate) preview: Option<Preview>,
    locked: bool,
    /// The step the guide was at.
    pub(crate) at_step: Option<crate::swap_guide::Step>,
    /// The page is seen down to here: its columns are so high.
    pub(crate) seen_to: f32,
    pub(crate) action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// Targets are picked in the views from here on, or no more.
    Pick(bool),
    AddSelected,
    SelectTargets,
    Select(String),
    Show(Option<Preview>),
    /// The next look that replaces something.
    Next,
    Guide(bool),
    /// What there is to say to the guide is said, or there is more.
    Told(bool),
    /// The targets have become a visgroup, which a look shows; the next set
    /// can be picked at once.
    Group(Visgroup),
    Never(bool),
    Roll,
    Lock(bool),
}

/// The 3D view's look (`UiState::swap`).
#[derive(Default)]
pub(crate) struct SwapView {
    on: Option<(Handle, Preview)>,
    /// What the scene was last read for, and the objects that were changed
    /// for it.
    read: Option<(Handle, Preview, [u64; 4])>,
    changed: Vec<ObjectRef>,
    /// The "?" of the page.
    guide: bool,
    /// The one that the guide has no more to ask of.
    told: Option<Handle>,
    /// The LogicSwap whose targets are picked in the views (`swap_pick`).
    pub(crate) picks: Option<Handle>,
}

/// How high a row's controls are, and how long the arrow between them.
const HIGH: f32 = 26.0;
const ARROW: f32 = 14.0;

const PICTURES: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp", "gif", "tga"];

pub(crate) fn name_of(world: &World, o: ObjectRef) -> String {
    let (p, kind) = match o {
        ObjectRef::Brush(h) => (world.brushes.record(h), "Brush"),
        ObjectRef::Thing(h) => {
            let r = world.things.row(h);
            let kind = match r.map(|r| world.things.kinds[r]) {
                Some(Kind::PropPhysics) => "Physics prop",
                Some(Kind::Prop) => "Prop",
                Some(Kind::Decal) => "Decal",
                Some(Kind::PathNode) => "Cable node",
                _ => "Entity",
            };
            (r.map(|r| &world.things.props[r]), kind)
        }
    };
    let name = p.and_then(|p| p.get("name")).map(py_str);
    match name.filter(|n| !n.is_empty()) {
        Some(name) => format!("{name}  ({kind})"),
        None => kind.to_string(),
    }
}

/// Whether an object's wire, or a console command, leads to the LogicSwap
/// whose record is `own`.
fn is_wired(world: &World, own: &Map) -> bool {
    let (id, name) = (text(own, "id"), text(own, "name"));
    let is = |to: &str| !to.is_empty() && (to == id || to == name);
    let leads = |c: &Value| {
        let to = |k: &str| c.get(k).map(py_str).is_some_and(|to| is(to.trim()));
        to("target") || to("target_id")
    };
    let brushes = world.brushes.records.iter();
    let io = brushes.filter_map(|r| r.get("io_connections")?.as_array());
    let low = name.to_lowercase();
    let told = |p: &Map| !low.is_empty() && text(p, "command").to_lowercase().contains(&low);
    io.flatten().any(leads)
        || world.things.io.iter().any(|io| io.iter().any(leads))
        || world.things.props.iter().any(told)
}

/// What conditions may name a LogicState by.
fn stores(world: &World) -> Vec<String> {
    let rows = world.things.of_kind(Kind::LogicState);
    let names = |r: usize| ["name", "store_name"].map(|k| text(&world.things.props[r], k));
    rows.flat_map(names).filter(|n| !n.is_empty()).collect()
}

/// A file as the page writes it: without its folders and ending.
pub(crate) fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

pub(crate) fn cable_name(word: &str) -> &'static str {
    match word {
        "orange_green" => "Flags, orange and green",
        "vintage" => "Flags, vintage",
        "festoon_warm" => "Festoon, warm white",
        "festoon_coloured" => "Festoon, coloured",
        "festoon_one" => "Festoon, one colour",
        _ => "Cable",
    }
}

fn text(m: &Map, key: &str) -> String {
    m.get(key).map(py_str).unwrap_or_default()
}

fn small(ui: &mut egui::Ui, enabled: bool, what: &str, tip: &str) -> bool {
    let b = egui::Button::new(what).min_size(vec2(22.0, 0.0));
    let r = ui.add_enabled(enabled, b).on_hover_text(tip);
    r.clicked()
}

/// A button with a triangle that points left or right.
fn arrow(ui: &mut egui::Ui, enabled: bool, right: bool, tip: &str) -> bool {
    let r = ui.add_enabled(enabled, egui::Button::new("").min_size(vec2(26.0, 22.0)));
    let (c, s) = (r.rect.center(), if right { 1.0 } else { -1.0 });
    let points = vec![
        c + vec2(-4.0 * s, -6.0),
        c + vec2(5.0 * s, 0.0),
        c + vec2(-4.0 * s, 6.0),
    ];
    let colour = ui.visuals().widgets.inactive.fg_stroke.color;
    let colour = if enabled {
        colour
    } else {
        colour.gamma_multiply(0.4)
    };
    ui.painter().add(egui::Shape::convex_polygon(
        points,
        colour,
        egui::Stroke::NONE,
    ));
    r.on_hover_text(tip).clicked()
}

/// The page of a LogicSwap.
pub(crate) fn draw(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    let guiding = crate::swap_guide::guiding(b, &st.swap);
    let columns = columns(ui, st.swap.seen_to, guiding);
    let [one] = columns else {
        return beside(ui, columns, enabled, b, st);
    };
    for part in one.1 {
        part.draw(ui, enabled, b, st);
    }
}

/// A part of the page.
#[derive(Clone, Copy)]
enum Part {
    Guide,
    Targets,
    View,
    Looks,
    Play,
}

impl Part {
    fn draw(self, ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
        let (title, show): (_, fn(&mut egui::Ui, bool, &mut Map, &mut FormState)) = match self {
            Part::Guide => return crate::swap_guide::draw(ui, enabled, b, st),
            Part::Targets => ("Targets", targets),
            Part::View => ("In the 3D view", preview),
            Part::Looks => ("Looks", looks),
            Part::Play => ("In Play", in_play),
        };
        crate::props_ui::section(ui, title);
        show(ui, enabled, b, st);
    }
}

/// What stands beside each other, each with its share of the width: as much
/// as there is room for.
fn columns(ui: &egui::Ui, seen_to: f32, guiding: bool) -> &'static [(f32, &'static [Part])] {
    use Part::*;
    let (w, high) = (ui.available_width(), seen_to - ui.cursor().min.y);
    match (w >= 900.0, w >= 640.0 && high < w * 1.2, guiding) {
        (true, _, true) => &[
            (0.38, &[Guide]),
            (0.27, &[Targets, View]),
            (0.35, &[Looks, Play]),
        ],
        (true, _, false) => &[
            (0.33, &[Guide, Targets, View]),
            (0.4, &[Looks]),
            (0.27, &[Play]),
        ],
        (_, true, true) => &[(0.52, &[Guide]), (0.48, &[Targets, View, Looks, Play])],
        (_, true, false) => &[(0.45, &[Guide, Targets, View]), (0.55, &[Looks, Play])],
        _ => &[(1.0, &[Guide, Targets, View, Looks, Play])],
    }
}

/// The page in columns: each scrolls by itself, so that what is worked on
/// stays beside the guide.
fn beside(
    ui: &mut egui::Ui,
    columns: &[(f32, &[Part])],
    enabled: bool,
    b: &mut Map,
    st: &mut FormState,
) {
    let from = ui.cursor().min;
    let high = (st.swap.seen_to - from.y - 6.0).max(160.0);
    let gap = 14.0;
    let room = ui.available_width() - gap * (columns.len() - 1) as f32;
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    let mut x = all.min.x;
    for (i, (share, parts)) in columns.iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, all.min.y), vec2(room * share, high));
        x = r.max.x + gap;
        let inside = egui::UiBuilder::new()
            .max_rect(r)
            .id_salt(("swap-column", i));
        ui.scope_builder(inside, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("swap-column")
                .auto_shrink(false)
                .show(ui, |ui| {
                    for part in *parts {
                        part.draw(ui, enabled, b, st);
                    }
                    ui.add_space(8.0);
                });
        });
    }
}

fn targets(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    let page = &mut st.swap;
    let mut gone = None;
    if page.targets.is_empty() {
        ui.label("None yet. Press Pick targets, and click things in a view.");
    } else {
        let high = ui.text_style_height(&egui::TextStyle::Body).max(20.0);
        let (list, action) = (&page.targets, &mut page.action);
        egui::Frame::NONE
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(4)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("swap-targets")
                    .max_height(130.0)
                    .auto_shrink([false, true])
                    .show_rows(ui, high, list.len(), |ui, rows| {
                        for i in rows {
                            let (id, name) = &list[i];
                            ui.horizontal(|ui| {
                                if small(ui, enabled, "\u{d7}", "No longer a target") {
                                    gone = Some(i);
                                }
                                let words = match name {
                                    Some(n) => RichText::new(n),
                                    None => RichText::new("(no longer in the map)").italics(),
                                };
                                let l = egui::Label::new(words).truncate().sense(Sense::click());
                                if ui.add(l).on_hover_text("Click to select it").clicked() {
                                    *action = Some(Action::Select(id.clone()));
                                }
                            });
                        }
                    });
            });
    }
    ui.horizontal_wrapped(|ui| {
        let pick = egui::Button::new("Pick targets").selected(page.picking);
        let tip = "Click things in the 3D view or a 2D view: each is a target then, and at another click no more. Esc ends it.";
        if ui.add_enabled(enabled, pick).on_hover_text(tip).clicked() {
            page.action = Some(Action::Pick(!page.picking));
        }
        let add = format!("Add selected ({})", page.others);
        let tip = "What is selected beside this LogicSwap becomes a target too: Props, brushes, decals and cable nodes.";
        if ui
            .add_enabled(enabled && page.others > 0, egui::Button::new(add))
            .on_hover_text(tip)
            .clicked()
        {
            page.action = Some(Action::AddSelected);
        }
        let any = !page.targets.is_empty();
        if ui
            .add_enabled(any, egui::Button::new("Select them"))
            .clicked()
        {
            page.action = Some(Action::SelectTargets);
        }
        let ids: Vec<&str> = page.targets.iter().map(|t| t.0.as_str()).collect();
        let mut new = None;
        let left = page.groups.iter().filter(|g| !ids.contains(&g.0.as_str()));
        let left: Vec<_> = left.collect();
        if !left.is_empty() {
            ui.add_enabled_ui(enabled, |ui| {
                ui.menu_button("Add a visgroup", |ui| {
                    for (id, name) in left {
                        if ui.button(name).clicked() {
                            new = Some(id.clone());
                            ui.close();
                        }
                    }
                });
            });
        }
        if new.is_some() || gone.is_some() {
            let mut all = Swap::of(b).targets;
            if let Some(i) = gone.filter(|i| *i < all.len()) {
                all.remove(i);
            }
            all.extend(new);
            b.insert(
                "targets",
                Value::Array(all.into_iter().map(Value::Str).collect()),
            );
            page.read_at = None;
        }
    });
    let picks = ["One for all", "Each its own", "Deal out"];
    ui.horizontal(|ui| {
        ui.label("Looks go to them");
        let mut at = Swap::of(b).pick as usize;
        let tip = "One for all: every target has the same look.\nEach its own: every target draws a look for itself.\nDeal out: the looks are dealt like cards, as many of each as its chance says.";
        if combo_tip(ui, "swap-pick", 140.0, &mut at, &picks, enabled, tip) {
            let word = ["one", "each", "deal"][at];
            b.insert("pick", Value::Str(word.into()));
        }
    });
}

fn looks(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    let made: Vec<Value> = b
        .get("looks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut looks = made.clone();
    let chances: Vec<f64> = Swap::of(b).looks.iter().map(|l| l.chance).collect();
    let all: f64 = chances.iter().sum();
    let mut gone = None;
    for (i, look) in looks.iter_mut().enumerate() {
        let Some(look) = look.as_object_mut() else {
            continue;
        };
        let share = chances.get(i).copied().unwrap_or(0.0);
        let share = if all > 0.0 { share / all } else { 0.0 };
        egui::Frame::NONE
            .fill(ui.visuals().faint_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .inner_margin(6)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                gone = gone.or(a_look(ui, enabled, i, look, share, st).then_some(i));
            });
        ui.add_space(6.0);
    }
    if let Some(i) = gone {
        looks.remove(i);
    }
    let tip = "Another look: what it replaces, and with what.";
    if ui
        .add_enabled(enabled, egui::Button::new("+ Add a look"))
        .on_hover_text(tip)
        .clicked()
    {
        // What the last one replaces, this one does too.
        let rows = looks
            .last()
            .and_then(|l| l.get("rows"))
            .and_then(Value::as_array);
        let mut rows = rows.cloned().unwrap_or_default();
        for r in rows.iter_mut().filter_map(Value::as_object_mut) {
            r.insert("to", Value::Str(String::new()));
            r.remove("colour");
        }
        let names: Vec<String> = looks
            .iter()
            .filter_map(|l| Some(text(l.as_object()?, "name")))
            .collect();
        let mut n = looks.len() + 1;
        while names.contains(&format!("Look {n}")) {
            n += 1;
        }
        looks.push(new_look(&format!("Look {n}"), rows));
    }
    if looks != made {
        if looks.len() != made.len() {
            st.bufs.retain(|k, _| !k.starts_with("swap:"));
        }
        b.insert("looks", Value::Array(looks));
    }
}

/// One look; whether it is to go.
fn a_look(
    ui: &mut egui::Ui,
    enabled: bool,
    i: usize,
    look: &mut Map,
    share: f64,
    st: &mut FormState,
) -> bool {
    let mut gone = false;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 192.0).max(70.0);
        let name = text(look, "name");
        let tip = "The look's name: what SwapTo asks for, and OnSwapped says.";
        let slot = format!("swap:{i}:name");
        if let Some(t) = text_field(ui, st, slot, || name, w, "Name", enabled, tip) {
            look.insert("name", Value::Str(t.trim().into()));
        }
        let mut chance = look.get("chance").and_then(Value::as_f64).unwrap_or(1.0);
        let tip = "How often it is picked, against the others: 2 is twice as often as 1. 0: only when it is asked for by name.";
        let drag = egui::DragValue::new(&mut chance)
            .range(0.0..=1000.0)
            .speed(0.05)
            .custom_formatter(|n, _| format!("{}", (n * 100.0).round() / 100.0));
        ui.label("Chance").on_hover_text(tip);
        if ui.add_enabled(enabled, drag).on_hover_text(tip).changed() {
            let whole = chance.fract() == 0.0;
            look.insert(
                "chance",
                if whole { Value::Int(chance as i64) } else { Value::Float(chance) },
            );
        }
        ui.label(RichText::new(format!("{:.0}%", share * 100.0)).weak());
        gone = small(ui, enabled, "\u{d7}", "Remove this look");
    });
    let when = text(look, "when");
    ui.horizontal(|ui| {
        ui.label("Only when");
        let w = (ui.available_width() - 6.0).max(80.0);
        let tip = "Pick it only while this is so: a LogicState's store, a dot, a key, and what it is compared with. A look whose condition is so is picked before those that have none. Empty: always.";
        let slot = format!("swap:{i}:when");
        let first = when.clone();
        if let Some(t) = text_field(ui, st, slot, || first, w, "Story.visits >= 1", enabled, tip) {
            look.insert("when", Value::Str(t.trim().into()));
        }
    });
    if let Some(why) = wrong_condition(&when) {
        ui.label(RichText::new(why).color(Color32::from_rgb(0xff, 0x9a, 0x6b)));
    }
    let made = look
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut rows = made.clone();
    let mut without = None;
    for (n, row) in rows.iter_mut().enumerate() {
        let Some(row) = row.as_object_mut() else {
            continue;
        };
        if a_row(ui, enabled, (i, n), row, st) {
            without = Some(n);
        }
    }
    if let Some(n) = without {
        rows.remove(n);
    }
    if rows.is_empty() {
        ui.label(RichText::new("Everything as it was made.").weak());
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Replace a");
        let page = &st.swap;
        let empty = String::new();
        for (what, word, tip) in [
            (
                What::Model,
                "Model",
                "Props that have one model get another.",
            ),
            (
                What::Texture,
                "Texture",
                "Faces, decals and Props that have one texture get another.",
            ),
            (
                What::Cable,
                "Cable",
                "Cables become flags, or another colour.",
            ),
            (
                What::Show,
                "Group",
                "A visgroup is there in this look, and those of the other looks are not.",
            ),
        ] {
            let on = enabled && (what != What::Show || !page.groups.is_empty());
            if ui
                .add_enabled(on, egui::Button::new(word))
                .on_hover_text(tip)
                .clicked()
            {
                let from = match what {
                    What::Model => &page.uses.models,
                    What::Texture => &page.uses.textures,
                    What::Cable => &page.uses.cables,
                    What::Show => &Vec::new(),
                };
                // The first one that no row replaces yet.
                let free = from.iter().find(|f| {
                    !rows
                        .iter()
                        .filter_map(Value::as_object)
                        .any(|r| text(r, "from") == **f)
                });
                rows.push(new_row(what, free.or(from.first()).unwrap_or(&empty)));
            }
        }
    });
    if rows != made {
        look.insert("rows", Value::Array(rows));
    }
    gone
}

/// The button that asks what a model, a texture or a cable becomes, now `to`,
/// `w` wide; what is chosen.
pub(crate) fn becomes(
    ui: &mut egui::Ui,
    enabled: bool,
    salt: impl std::hash::Hash + std::fmt::Debug + Copy,
    what: What,
    to: &str,
    w: f32,
    st: &mut FormState,
) -> Option<String> {
    if what == What::Cable {
        let mut i = CABLES.iter().position(|c| c.0 == to).map_or(0, |i| i + 1);
        let names = [
            "As it is",
            cable_name("cable"),
            cable_name("orange_green"),
            cable_name("vintage"),
            cable_name("festoon_warm"),
            cable_name("festoon_coloured"),
            cable_name("festoon_one"),
        ];
        let tip = "What the cable becomes";
        let new = combo_tip(ui, salt, w, &mut i, &names, enabled, tip);
        return new.then(|| i.checked_sub(1).map_or("", |i| CABLES[i].0).to_string());
    }
    let model = what == What::Model;
    let (key, dir, exts, kind): (_, _, &'static [&'static str], _) = match model {
        true => (
            "swap-model",
            "assets/models",
            &["obj", "glb"],
            "Model Files",
        ),
        false => ("swap-texture", "assets/textures", PICTURES, "Images"),
    };
    let words = if to.is_empty() { "Choose..." } else { stem(to) };
    let (r, _) = ui.allocate_exact_size(vec2(w, HIGH), Sense::hover());
    let button = egui::Button::new(words).truncate();
    let button = ui
        .add_enabled_ui(enabled, |ui| ui.put(r, button))
        .inner
        .on_hover_text(if to.is_empty() { "What it becomes" } else { to });
    if button.clicked() {
        let files = fio_app::forms::project_assets(&st.root, dir, exts);
        st.assets.insert(key, files);
    }
    let files = st.assets.get(key).map_or(&[][..], Vec::as_slice);
    let id = ui.make_persistent_id(salt);
    let strip = if model {
        "assets/models/"
    } else {
        "assets/textures/"
    };
    let other = Other::new(kind, exts, dir);
    let none = if model {
        "No models under assets/models"
    } else {
        "No pictures under assets/textures"
    };
    let new = crate::asset_pick::popup(&button, id, &st.root, files, to, strip, none, other);
    // (A texture goes by its name in assets/textures.)
    new.map(|path| match model {
        true => path,
        false => path.strip_prefix(strip).unwrap_or(&path).to_string(),
    })
}

/// One "this for that"; whether it is to go.
fn a_row(
    ui: &mut egui::Ui,
    enabled: bool,
    at: (usize, usize),
    row: &mut Map,
    st: &mut FormState,
) -> bool {
    let word = text(row, "what");
    let what = What::ALL.iter().find(|(_, w)| *w == word).map(|w| w.0);
    let Some(what) = what else { return false };
    let (from, to) = (text(row, "from"), text(row, "to"));
    let mut gone = false;
    ui.horizontal(|ui| {
        gone = small(ui, enabled, "\u{d7}", "Remove this row");
        // (The arrow, and the gaps.)
        let gaps = ARROW + 4.0 * ui.spacing().item_spacing.x;
        let w = ((ui.available_width() - gaps) / 2.0 - 1.0).max(70.0);
        if what == What::Show {
            ui.add_sized(vec2(w, HIGH), egui::Label::new("Show the group"));
        } else {
            let used = match what {
                What::Model => &st.swap.uses.models,
                What::Texture => &st.swap.uses.textures,
                _ => &st.swap.uses.cables,
            };
            let mut all: Vec<&str> = vec![""];
            all.extend(used.iter().map(String::as_str));
            if !all.contains(&from.as_str()) {
                all.push(&from);
            }
            let name = |f: &&str| match (*f, what) {
                ("", _) => "Any".to_string(),
                (f, What::Cable) => cable_name(f).to_string(),
                (f, _) => stem(f).to_string(),
            };
            let names: Vec<String> = all.iter().map(name).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut i = all.iter().position(|f| *f == from).unwrap_or(0);
            let tip = "What is replaced: what the targets have now. Any: whatever it is.";
            if combo_tip(ui, ("swap-from", at), w, &mut i, &names, enabled, tip) {
                row.insert("from", Value::Str(all[i].into()));
            }
        }
        let (r, _) = ui.allocate_exact_size(vec2(ARROW, HIGH), Sense::hover());
        let ink = egui::Stroke::new(1.5, ui.visuals().text_color());
        let (y, x) = (r.center().y, r.max.x);
        for [a, b] in [
            [pos2(r.min.x, y), pos2(x, y)],
            [pos2(x - 4.0, y - 4.0), pos2(x, y)],
            [pos2(x - 4.0, y + 4.0), pos2(x, y)],
        ] {
            ui.painter().line_segment([a, b], ink);
        }
        match what {
            What::Model | What::Texture => {
                if let Some(to) = becomes(ui, enabled, ("swap-to", at), what, &to, w, st) {
                    row.insert("to", Value::Str(to));
                }
            }
            What::Cable => {
                if let Some(to) = becomes(ui, enabled, ("swap-to", at), what, &to, w - 44.0, st) {
                    row.insert("to", Value::Str(to));
                }
                let now = row.get("colour").and_then(Value::as_vec3);
                let tip = match now {
                    Some(_) => "The cable's colour in this look (right click: as it is)",
                    None => "The cable's colour stays as it is: click to give it one",
                };
                let (r, new) = crate::qt::colour_button_01(ui, now.unwrap_or([0.5; 3]), enabled);
                if let Some(c) = new {
                    row.insert("colour", fio_app::forms::floats(c));
                }
                if r.on_hover_text(tip).secondary_clicked() {
                    row.remove("colour");
                }
            }
            What::Show => {
                let groups = &st.swap.groups;
                let mut names: Vec<&str> = groups.iter().map(|g| g.1.as_str()).collect();
                let i = groups.iter().position(|g| g.0 == to);
                let mut at_name = i.unwrap_or(names.len());
                if i.is_none() {
                    names.push(if to.is_empty() { "Choose..." } else { "(gone)" });
                }
                let tip = "This visgroup is there in this look. The groups that other looks show are not.";
                if combo_tip(ui, ("swap-to", at), w, &mut at_name, &names, enabled, tip) {
                    if let Some(g) = groups.get(at_name) {
                        row.insert("to", Value::Str(g.0.clone()));
                    }
                }
            }
        }
    });
    gone
}

fn preview(ui: &mut egui::Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    let looks = Swap::of(b).looks;
    let page = &mut st.swap;
    let n = looks.len();
    let at = match page.preview {
        Some(Preview::Look(i)) => Some(i.min(n.saturating_sub(1))),
        _ => None,
    };
    let any = enabled && n > 0;
    ui.horizontal(|ui| {
        let step =
            |by: usize| Action::Show(Some(Preview::Look(at.map_or(0, |i| (i + by) % n.max(1)))));
        if arrow(ui, any, false, "The look before") {
            page.action = Some(step(n.max(1) - 1));
        }
        let shown = match (page.preview, at.and_then(|i| looks.get(i))) {
            (_, Some(look)) => look.name.as_str(),
            (Some(_), _) => "As rolled",
            _ => "The map as it is",
        };
        let w = (ui.available_width() - 34.0).clamp(80.0, 220.0);
        ui.add_sized(
            vec2(w, 22.0),
            egui::Label::new(RichText::new(shown).strong()).truncate(),
        );
        if arrow(ui, any, true, "The next look") {
            page.action = Some(step(1));
        }
    });
    ui.horizontal(|ui| {
        let tip = "Pick by chance, as Play does when it starts.";
        if ui.add_enabled(any, egui::Button::new("Roll")).on_hover_text(tip).clicked() {
            page.action = Some(Action::Roll);
        }
        let rolled = matches!(page.preview, Some(Preview::Roll(_)));
        let tip = "Every Play begins with this roll, until Fio closes. The console's \"seed new\" ends it too.";
        let lock = egui::Button::new("Lock").selected(page.locked);
        if ui.add_enabled(enabled && rolled, lock).on_hover_text(tip).clicked() {
            page.action = Some(Action::Lock(!page.locked));
        }
        let on = page.preview.is_some();
        let tip = "The 3D view shows the map as it is.";
        if ui.add_enabled(on, egui::Button::new("Stop")).on_hover_text(tip).clicked() {
            page.action = Some(Action::Show(None));
        }
    });
    ui.label(RichText::new("Your map stays as it is.").weak());
}

fn in_play(ui: &mut egui::Ui, enabled: bool, b: &mut Map, _: &mut FormState) {
    for (key, words, default, tip) in [
        (
            "on_play",
            "Swap as Play starts",
            true,
            "It picks a look as Play starts, before anything is seen. Off: it waits for an input.",
        ),
        (
            "no_repeat",
            "Never the same twice running",
            false,
            "Swap never picks the look there is already, in one Play.",
        ),
        (
            "unseen",
            "Only when nobody's looking",
            false,
            "During Play it picks a look at once, and waits. When no player can see any of the \
             targets, they all change together.",
        ),
        (
            "disabled",
            "Disabled",
            false,
            "It does nothing until its input Enable.",
        ),
    ] {
        let mut on = b.get(key).map_or(default, Value::truthy);
        let r = ui.add_enabled(enabled, egui::Checkbox::new(&mut on, words));
        if r.on_hover_text(tip).changed() {
            b.insert(key, Value::Bool(on));
        }
    }
    ui.label(
        RichText::new("Its inputs change it during Play: Swap, SwapTo, Next, Restore.").weak(),
    );
}

impl App {
    /// What a LogicSwap that goes by what players see has to know of the map.
    pub(crate) fn sight_to_play(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if !fio_sim::swaps::ask_sight(&self.ed.world) {
            return;
        }
        if let Some(t) = self.scene.textures.as_mut() {
            s.see_through_textures = crate::autocaulk_ui::see_through(&self.ed, t);
        }
    }

    /// What the page of the LogicSwap `h` shows, before it is drawn.
    pub(crate) fn swap_page(&mut self, h: Handle) {
        let w = &self.ed.world;
        let Some(r) = w.things.row(h) else { return };
        let page = &mut self.page.form.swap;
        let now = [self.ed.revision, w.groups_stamp()];
        if page.read_at != Some(now) {
            page.read_at = Some(now);
            let record = self.page.brush.as_ref();
            let ids = Swap::of(record.unwrap_or(&w.things.props[r])).targets;
            let groups = w.level_value("visgroups");
            let groups = groups.map(fio_logic::groups::visgroups_from_json);
            let groups = groups.unwrap_or_default().into_iter();
            page.groups = groups.map(|g| (g.id, g.name)).collect();
            page.uses = uses(w, &ids);
            page.wired = is_wired(w, &w.things.props[r]);
            page.stores = stores(w);
            page.targets = (ids.into_iter())
                .map(|id| {
                    let group = page.groups.iter().find(|g| g.0 == id);
                    let name = group.map(|g| format!("{}  (Visgroup)", g.1));
                    let name = name.or_else(|| Some(name_of(w, w.lookup_id(&id)?)));
                    (id, name)
                })
                .collect();
        }
        let others = self
            .ed
            .selection
            .iter()
            .filter(|o| **o != ObjectRef::Thing(h));
        let others: Vec<ObjectRef> = others.copied().collect();
        let has: Vec<Option<ObjectRef>> = page.targets.iter().map(|t| w.lookup_id(&t.0)).collect();
        let new = self.ed.swappable(&others).into_iter();
        page.others = new.filter(|o| !has.contains(&Some(*o))).count();
        page.guide = self.ui.swap.guide;
        page.picking = self.ui.swap.picks == Some(h);
        page.told = self.ui.swap.told == Some(h);
        page.guide_itself = self.ui.settings.prefs.swap_guide;
        page.preview = self.ui.swap.on.filter(|on| on.0 == h).map(|on| on.1);
        page.locked = match (page.preview, self.dice.seeding) {
            (Some(Preview::Roll(seed)), Seeding::Fixed(now)) => seed == now,
            _ => false,
        };
    }

    /// What was pressed on the page.
    pub(crate) fn swap_page_done(&mut self, h: Handle) {
        let Some(action) = self.page.form.swap.action.take() else {
            return;
        };
        let targets = |app: &App| -> Vec<ObjectRef> {
            let all = app.page.form.swap.targets.iter();
            all.filter_map(|t| app.ed.world.lookup_id(&t.0)).collect()
        };
        match action {
            Action::Pick(on) => {
                if on && self.ed.selection != [ObjectRef::Thing(h)] {
                    self.edit(Command::Select(vec![ObjectRef::Thing(h)]));
                    self.sim_home();
                }
                self.swap_pick(on);
            }
            Action::AddSelected => {
                let mut all = self.ed.selection.clone();
                // (Another LogicSwap that is selected is not the one.)
                all.retain(|o| self.ed.swap_among(&[*o]).is_none());
                all.push(ObjectRef::Thing(h));
                self.edit(Command::SwapThese(all));
            }
            Action::SelectTargets => self.edit(Command::Select(targets(self))),
            Action::Select(id) => {
                if let Some(o) = self.ed.world.lookup_id(&id) {
                    self.edit(Command::Select(vec![o]));
                }
            }
            Action::Show(what) => self.ui.swap.on = what.map(|w| (h, w)),
            Action::Next => {
                let looks = self.page.brush.as_ref().map(|b| Swap::of(b).looks);
                let has = |l: &fio_logic::swap::Look| l.rows.iter().any(|r| r.is_whole());
                let at = looks.and_then(|l| l.iter().position(has));
                self.ui.swap.on = at.map(|i| (h, Preview::Look(i)));
            }
            Action::Guide(on) => {
                self.ui.swap.guide = on;
                self.ui.swap.told = None;
            }
            Action::Told(told) => {
                self.ui.swap.told = Some(h).filter(|_| told);
                // (It goes on to the end, once begun.)
                self.ui.swap.guide = true;
            }
            Action::Group(set) => {
                self.ui.view_filters.push_visgroup(set);
                (self.ui.swap.guide, self.ui.swap.told) = (true, None);
                self.swap_pick(true);
            }
            Action::Never(never) => {
                self.ui.swap.guide = !never;
                self.swap_guide_itself(!never);
            }
            Action::Roll => {
                let seed = fio_dice::fresh_seed();
                self.ui.swap.on = Some((h, Preview::Roll(seed)));
            }
            Action::Lock(on) => {
                if let Some((_, Preview::Roll(seed))) = self.ui.swap.on {
                    self.dice.seeding = if on {
                        Seeding::Fixed(seed)
                    } else {
                        Seeding::Fresh
                    };
                }
            }
        }
    }

    fn swap_guide_itself(&mut self, on: bool) {
        if let Err(e) = self.ui.settings.save_swap_guide(on) {
            self.ui.status = format!("Settings not saved: {e}");
        }
    }

    /// Before the scene reads the map: the look that is to be seen is in it,
    /// if the scene has not read that yet. [`App::swap_seen`] takes it out.
    pub(crate) fn swap_show(&mut self) -> Option<Shown> {
        let playing = self.playing();
        let selected = self.ed.primary();
        let on = self.ui.swap.on;
        let on = on.filter(|(h, _)| !playing && selected == Some(ObjectRef::Thing(*h)));
        self.ui.swap.on = on;
        let want = on.map(|(h, what)| {
            let filters = self.ui.view_filters.level_version;
            // (Whatever has the scene read all of them again.)
            let read = [
                self.ed.revision,
                filters,
                self.ed.selection.len() as u64,
                self.scene.whole_reads,
            ];
            (h, what, read)
        });
        if want == self.ui.swap.read {
            return None;
        }
        self.ui.swap.read = want;
        let world = &mut self.ed.world;
        for o in std::mem::take(&mut self.ui.swap.changed) {
            fio_sim::swaps::read_again(world, o);
        }
        let (h, what, _) = want?;
        let shown = Shown::of(world, h, what);
        self.ui.swap.changed = shown.objects().collect();
        Some(shown)
    }

    pub(crate) fn swap_seen(&mut self, shown: Option<Shown>) {
        if let Some(shown) = shown {
            shown.put_back(&mut self.ed.world);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console_tests::{app_with, level, props, thing, undo};

    const DRUM: &str = "assets/models/Oil_Drum.obj";
    const TREE: &str = "assets/models/LowPoly_Tree_v1.obj";

    fn made(name: &str) -> App {
        let drum = |n: &str, x: i32| {
            format!(
                r#", {{"type": "prop", "pos": [{x}, 0, 0], "properties": {{"name": "{n}", "id": "t-{n}", "model_path": "{DRUM}"}}}}"#
            )
        };
        app_with(name, &[drum("d1", 100), drum("d2", 200)].concat())
    }

    /// A frame with the page, and what it asks for done.
    fn frame(a: &mut App) {
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| a.property_page(ui))
            .textures_delta
            .clear();
        a.sim_home();
        a.sync_scene();
    }

    fn press(a: &mut App, what: Action) {
        a.page.form.swap.action = Some(what);
        frame(a);
    }

    /// The model that the 3D view shows of `name`.
    fn seen(a: &App, name: &str) -> String {
        let ObjectRef::Thing(h) = thing(a, name) else {
            panic!()
        };
        let table = &a.scene.entities;
        let recipe = table.model_recipe_id(table.row(h).unwrap());
        table.model_recipes()[recipe as usize].path.to_string()
    }

    #[test]
    fn a_look_is_seen_in_the_3d_view_and_the_map_stays_as_it_is() {
        let mut a = made("swap-preview");
        let both = vec![thing(&a, "d1"), thing(&a, "d2")];
        a.edit_now(Command::SwapThese(both));
        let swap = a.ed.selection[0];
        frame(&mut a);
        assert_eq!(a.page.form.swap.targets.len(), 2);
        assert_eq!(a.page.form.swap.uses.models, [DRUM]);
        // The new look's row is given what it is replaced with.
        let rows = a.page.brush.as_mut().unwrap().get_mut("looks").unwrap();
        let row = rows.as_array_mut().unwrap()[1].as_object_mut().unwrap();
        let row = row.get_mut("rows").unwrap().as_array_mut().unwrap()[0].as_object_mut();
        row.unwrap().insert("to", Value::Str(TREE.into()));
        frame(&mut a);
        frame(&mut a);
        assert_eq!(seen(&a, "d1"), DRUM);

        let (before, steps) = (level(&a), a.ed.undo_serial());
        press(&mut a, Action::Show(Some(Preview::Look(1))));
        frame(&mut a);
        assert_eq!([seen(&a, "d1"), seen(&a, "d2")], [TREE, TREE]);
        // It goes on being seen, and nobody is told anything on the way.
        frame(&mut a);
        assert_eq!(seen(&a, "d2"), TREE);
        assert_eq!(
            props(&a, "d1").get("model_path").unwrap().as_str(),
            Some(DRUM)
        );
        assert_eq!((level(&a), a.ed.undo_serial()), (before.clone(), steps));
        // An edit meanwhile is seen under it, and undone.
        a.edit_now(Command::SetThingProperty {
            thing: match swap {
                ObjectRef::Thing(h) => h,
                _ => panic!(),
            },
            key: "no_repeat".into(),
            value: Value::Bool(true),
        });
        frame(&mut a);
        frame(&mut a);
        assert_eq!(seen(&a, "d1"), TREE);
        undo(&mut a);
        frame(&mut a);
        press(&mut a, Action::Show(None));
        frame(&mut a);
        assert_eq!([seen(&a, "d1"), seen(&a, "d2")], [DRUM, DRUM]);
        // And it ends when something else is selected.
        press(&mut a, Action::Show(Some(Preview::Look(1))));
        frame(&mut a);
        assert_eq!(seen(&a, "d1"), TREE);
        a.edit_now(Command::Select(vec![]));
        frame(&mut a);
        assert_eq!(seen(&a, "d1"), DRUM);
        assert_eq!(level(&a), before);
    }

    #[test]
    fn a_locked_roll_is_the_one_that_play_begins_with() {
        let mut a = made("swap-lock");
        a.edit_now(Command::SwapThese(vec![thing(&a, "d1"), thing(&a, "d2")]));
        let ObjectRef::Thing(h) = a.ed.selection[0] else {
            panic!()
        };
        frame(&mut a);
        for _ in 0..6 {
            press(&mut a, Action::Roll);
            press(&mut a, Action::Lock(true));
            frame(&mut a);
            assert!(a.page.form.swap.locked);
            let Some((_, Preview::Roll(seed))) = a.ui.swap.on else {
                panic!()
            };
            assert_eq!(a.dice.seeding, Seeding::Fixed(seed));
            assert_eq!(a.play_roll(), Some(seed), "what LogicSwap draws from");
        }
        press(&mut a, Action::Lock(false));
        assert_eq!(a.dice.seeding, Seeding::Fresh);
        press(&mut a, Action::SelectTargets);
        assert_eq!(a.ed.selection.len(), 2);
        assert!(a.ed.world.things.row(h).is_some());
    }

    #[test]
    fn what_is_selected_beside_it_is_added() {
        let mut a = made("swap-add");
        a.edit_now(Command::SwapThese(vec![thing(&a, "d1")]));
        let swap = a.ed.selection[0];
        a.edit_now(Command::Select(vec![
            swap,
            thing(&a, "d1"),
            thing(&a, "d2"),
        ]));
        frame(&mut a);
        assert_eq!(a.page.form.swap.others, 1, "one is a target already");
        press(&mut a, Action::AddSelected);
        frame(&mut a);
        assert_eq!(a.page.form.swap.targets.len(), 2);
        undo(&mut a);
        frame(&mut a);
        assert_eq!(a.page.form.swap.targets.len(), 1);
    }

    #[test]
    fn targets_are_picked_one_click_each() {
        let mut a = made("swap-pick");
        a.edit_now(Command::SwapThese(vec![thing(&a, "d1")]));
        let swap = a.ed.selection[0];
        let ObjectRef::Thing(h) = swap else { panic!() };
        frame(&mut a);
        press(&mut a, Action::Pick(true));
        assert_eq!(a.swap_picking(), Some(h));
        let (one, two) = (thing(&a, "d1"), thing(&a, "d2"));
        let click = |a: &mut App, o| {
            a.swap_pick_at(h, o);
            a.sim_home();
            frame(a);
            let page = a.page.form.swap.targets.iter();
            page.map(|t| t.0.clone()).collect::<Vec<_>>()
        };
        assert_eq!(click(&mut a, two), ["t-d1", "t-d2"]);
        assert_eq!(click(&mut a, one), ["t-d2"]);
        assert_eq!(a.swap_picking(), Some(h), "it goes on");
        undo(&mut a);
        assert_eq!(click(&mut a, two), ["t-d1"]);
        a.edit_now(Command::Select(vec![one]));
        assert_eq!(a.swap_picking(), None);
    }

    /// The page of a LogicSwap has the Asset Browser's room as Navigation has,
    /// from the end of the click that selects it.
    #[test]
    fn its_page_opens_expanded_too() {
        let mut a = made("swap-wide");
        let drum = vec![thing(&a, "d1")];
        a.edit_now(Command::SwapThese(drum.clone()));
        a.ui.console_tab = false;
        frame(&mut a);
        a.nav_size(true);
        assert!(!a.ui.docks.expanded, "not under the button");
        a.nav_size(false);
        assert!(a.ui.docks.expanded);
        assert_eq!(a.nav_expand_word(), Some("Shrink"));
        a.nav_expand();
        a.nav_size(false);
        assert!(!a.ui.docks.expanded && a.nav_expand_word() == Some("Expand"));
        a.nav_expand();
        a.ui.console_tab = true;
        a.nav_size(false);
        assert!(!a.ui.docks.expanded, "the console is as it was");
        a.ui.console_tab = false;
        a.edit_now(Command::Select(drum));
        frame(&mut a);
        a.nav_size(false);
        assert!(!a.ui.docks.expanded && a.nav_expand_word().is_none());
    }
}
