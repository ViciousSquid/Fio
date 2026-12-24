//! The Cutscene Wizard (`editor/cutscene_wizard.py`'s `CutsceneWizard`),
//! Tools > Cutscenes... (Ctrl+Shift+C): make an actor, move it in the 3D
//! view, capture where it stands, capture the camera, add messages, I/O and
//! images, preview it, and save it to `cutscenes/`. The cutscene itself is
//! `fio_app::cutscene_wizard`.
//!
//! The window stays open beside the editor. The actors made here are
//! temporary entities of the map until it closes: they are never saved with
//! it, and closing takes them out of the undo history too. The preview moves
//! the real entities and the camera, and puts them back when it ends, or
//! when anything is edited.

use crate::logic_graph_ui::message;
use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{vec2, Align2, Color32, FontId, Id, Rect, Sense, Ui};
use fio_app::asset_index::AssetIndex;
use fio_app::console::ToastLevel;
use fio_app::cutscene_wizard::{
    image_event, io_event, is_image, num, pose_of, text, Actor, Cutscene, Shot, LINES, PLACEMENTS,
    TRIGGERS,
};
use fio_editor::Command;
use fio_json::{DumpOptions, Map, Value};
use fio_world::{Handle, ObjectRef, World};

const W: f32 = 560.0;
/// The tabs' height: the foot and the preview stay where they are.
const BODY_H: f32 = 540.0;
const TABS: [&str; 4] = ["Setup", "Actors & Waypoints", "Keyframes", "Events"];
const EVENT_TABS: [&str; 3] = ["Message", "I/O Input", "Image"];
const PLAY: Color32 = Color32::from_rgb(0x23, 0x86, 0x36);

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("cutscene-wizard", salt)))
}

/// An image event's fields.
#[derive(Clone)]
struct Image {
    path: String,
    duration: f64,
    fade_in: f64,
    fade_out: f64,
    placement: usize,
    size: f64,
}

impl Default for Image {
    fn default() -> Self {
        Image {
            path: String::new(),
            duration: 3.0,
            fade_in: 0.0,
            fade_out: 0.0,
            placement: 1,
            size: 50.0,
        }
    }
}

impl Image {
    fn of(e: &Map) -> Image {
        let placement = text(e, "placement");
        Image {
            path: text(e, "image"),
            duration: num(e, "duration", 3.0),
            fade_in: num(e, "fade_in", 0.0),
            fade_out: num(e, "fade_out", 0.0),
            placement: PLACEMENTS.iter().position(|p| *p == placement).unwrap_or(1),
            size: (num(e, "size", 0.5) * 100.0).round(),
        }
    }

    fn event(&self, at: f64, assets: &AssetIndex) -> Result<Map, String> {
        let mut e = Map::new();
        e.insert("time", Value::Float(at));
        e.insert("image", Value::Str(self.path.clone()));
        for (k, v) in [
            ("duration", self.duration),
            ("fade_in", self.fade_in),
            ("fade_out", self.fade_out),
            ("size", self.size / 100.0),
        ] {
            e.insert(k, Value::Float(v));
        }
        e.insert("placement", Value::Str(PLACEMENTS[self.placement].into()));
        image_event(&e, assets).map_err(|why| {
            format!(
                "{why}.\n\nCutscene images must be files inside this project's assets/ folder (assets/...); copy the \
                 image there first."
            )
        })
    }

    /// The fields' rows; whether Browse… was pressed.
    fn rows(&mut self, ui: &mut Ui) -> bool {
        let mut browse = false;
        ui.label("Image");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .desired_width(300.0)
                    .hint_text("assets/..."),
            );
            browse = ui.button("Browse\u{2026}").clicked();
        });
        ui.end_row();
        for (name, v, low, high) in [
            ("Duration", &mut self.duration, 0.05, 3600.0),
            ("Fade in", &mut self.fade_in, 0.0, 60.0),
            ("Fade out", &mut self.fade_out, 0.0, 60.0),
        ] {
            ui.label(name);
            seconds(ui, v, low, high);
            ui.end_row();
        }
        ui.label("Placement");
        let shown = |p: &str| {
            let t = p.replace('_', " ");
            t[..1].to_uppercase() + &t[1..]
        };
        egui::ComboBox::from_id_salt(sid("placement"))
            .selected_text(shown(PLACEMENTS[self.placement]))
            .show_ui(ui, |ui| {
                for (i, p) in PLACEMENTS.iter().enumerate() {
                    ui.selectable_value(&mut self.placement, i, shown(p));
                }
            });
        ui.end_row();
        ui.label("Size");
        ui.add(
            egui::DragValue::new(&mut self.size)
                .range(5.0..=100.0)
                .fixed_decimals(0)
                .suffix(" % of height"),
        );
        ui.end_row();
        browse
    }
}

/// An event open in its dialog (`_edit_selected_event`).
struct Edit {
    index: usize,
    kind: String,
    time: f64,
    line: usize,
    /// The fields' words, by the kind of the event: a message's text; an
    /// input's target, name and parameter; a fight's two sides; the rest of
    /// an event of another kind as JSON.
    words: [String; 3],
    duration: f64,
    melee: bool,
    image: Image,
}

enum Ask {
    Say(String, String),
    /// Close with changes unsaved.
    Close,
    Overwrite(String),
    OtherMap(Box<Map>, String, String),
}

/// A file being picked, and the filter typed.
struct Picker {
    title: &'static str,
    files: Vec<String>,
    filter: String,
}

/// A preview under way.
struct Preview {
    time: f64,
    /// 1 playing, 2 or -2 winding.
    rate: f64,
    end: f64,
    /// What it moves, as it was.
    things: Vec<(Handle, Map)>,
    camera: crate::gfx::Camera,
}

#[derive(Default)]
pub(crate) struct CutsceneWin {
    pub open: bool,
    pub(crate) data: Cutscene,
    /// The cutscene when it was last saved, loaded or new.
    saved: String,
    pub(crate) tab: usize,
    event_tab: usize,
    /// The actor chosen in the list.
    pub(crate) actor: Option<String>,
    waypoint: Option<usize>,
    pub(crate) waypoint_time: f64,
    pub(crate) attack: bool,
    pub(crate) target: String,
    attack_for: f64,
    shot: Option<usize>,
    shot_time: f64,
    pub(crate) camera_time: f64,
    pub(crate) look_at: String,
    pub(crate) teleport: bool,
    event: Option<usize>,
    message_time: f64,
    message_line: usize,
    message_text: String,
    io_time: f64,
    io_target: String,
    io_filter: String,
    io_input: String,
    io_parameter: String,
    image_time: f64,
    image: Image,
    exact_time: f64,
    exact: Option<usize>,
    edit: Option<Edit>,
    ask: Option<Ask>,
    picker: Option<Picker>,
    preview: Option<Preview>,
    /// The world's revision when the actors were last looked at.
    seen: Option<u64>,
}

/// To the thousandth: the rest is the camera's single precision.
fn tidy(v: f32) -> f64 {
    (v as f64 * 1e3).round() / 1e3 + 0.0
}

fn seconds(ui: &mut Ui, v: &mut f64, low: f64, high: f64) {
    ui.add(
        egui::DragValue::new(v)
            .range(low..=high)
            .speed(0.05)
            .fixed_decimals(2)
            .suffix(" s"),
    );
}

/// A list of rows, one chosen; the row double-clicked.
fn list(
    ui: &mut Ui,
    salt: &str,
    height: f32,
    rows: &[String],
    chosen: &mut Option<usize>,
) -> Option<usize> {
    let q = qt::p();
    let mut twice = None;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(r, 0.0, q.field_down);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(2.0)));
    let h = qt::font(ui).size + 8.0;
    inner.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(sid(salt))
        .auto_shrink([false, false])
        .show_rows(&mut inner, h, rows.len(), |ui, range| {
            for i in range {
                let (row, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                if *chosen == Some(i) {
                    ui.painter().rect_filled(row, 0.0, q.select);
                    ui.painter().rect_filled(
                        Rect::from_min_size(row.min, vec2(3.0, h)),
                        0.0,
                        q.accent,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(row, 0.0, q.field_hover);
                }
                let clip = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
                clip.text(
                    row.left_center() + vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    &rows[i],
                    qt::font(ui),
                    q.text,
                );
                if resp.clicked() || resp.double_clicked() {
                    *chosen = Some(i);
                }
                if resp.double_clicked() {
                    twice = Some(i);
                }
            }
        });
    twice
}

/// A push button as tall as the house's, `strong` for the accent.
fn button(ui: &mut Ui, text: &str, strong: bool) -> egui::Response {
    let f = if strong { qt::bold(ui) } else { qt::font(ui) };
    let (r, place) = ui.allocate_exact_size(
        vec2(qt::text_width(ui, text, &f) + 28.0, 28.0),
        Sense::hover(),
    );
    let id = place.id.with(egui::IdSalt::new(text));
    qt::button(ui, r, id, text, strong)
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text)
            .font(qt::bold(ui))
            .color(qt::p().accent),
    );
}

fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(qt::p().dim)).wrap());
}

fn grid<R>(ui: &mut Ui, salt: &str, rows: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Grid::new(sid(salt))
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, rows)
        .inner
}

fn dumps(v: Value) -> String {
    fio_json::dumps(
        &v,
        &DumpOptions {
            indent: Some(2),
            ensure_ascii: false,
            ..Default::default()
        },
    )
}

/// An entity's own name for the I/O list: its name, else its id.
fn thing_label(w: &World, r: usize) -> String {
    let name = w.things.props[r]
        .get("name")
        .filter(|v| v.truthy())
        .map(fio_logic::pystr::py_str);
    name.unwrap_or_else(|| w.things.ids[r].to_string())
}

impl App {
    /// Tools > Cutscenes...: with the cutscene the map plays, if it has one.
    pub(crate) fn open_cutscene_wizard(&mut self) {
        if self.ui.cutscene.open {
            return;
        }
        self.sim_home();
        self.ui.cutscene = CutsceneWin {
            open: true,
            attack_for: 5.0,
            seen: None,
            ..Default::default()
        };
        self.ui.cutscene.saved = self.cutscene_signature();
        let w = &self.ed.world;
        let file = (0..w.things.len())
            .filter(|&r| &*w.things.kind[r] == "logiccamera")
            .map(|r| {
                text(&w.things.props[r], "cutscene_file")
                    .replace('\\', "/")
                    .trim()
                    .to_string()
            })
            .find(|f| !f.is_empty() && fio_format::user_files::find(&self.root, f).is_file());
        if let Some(f) = file {
            self.load_cutscene(&f);
        }
    }

    fn cutscene_assets(&mut self) -> std::sync::Arc<AssetIndex> {
        self.ui.assets.fresh_index(&self.root)
    }

    fn cutscene_map_file(&self) -> String {
        self.ed
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into())
            .unwrap_or_default()
    }

    /// The cutscene as it would be saved, for whether it was.
    fn cutscene_signature(&mut self) -> String {
        let assets = self.cutscene_assets();
        fio_json::dumps_compact(&Value::Object(self.ui.cutscene.data.data(
            &assets,
            "",
            "",
            &mut |_| {},
        )))
    }

    pub(crate) fn cutscene_unsaved(&mut self) -> bool {
        self.see_cutscene_actors();
        let now = self.cutscene_signature();
        self.ui.cutscene.saved != now
    }

    fn see_cutscene_actors(&mut self) {
        let w = &mut self.ui.cutscene;
        if w.preview.is_none() && w.seen != Some(self.ed.revision) {
            w.data.see(&self.ed.world);
            w.seen = Some(self.ed.revision);
        }
    }

    fn cutscene_says(&mut self, title: &str, words: impl Into<String>) {
        self.ui.cutscene.ask = Some(Ask::Say(title.into(), words.into()));
    }

    // -- actors --------------------------------------------------------------

    /// + Actor (`_create_temporary_actor`), in front of the camera.
    pub(crate) fn add_cutscene_actor(&mut self) {
        self.stop_cutscene_preview();
        self.sim_home();
        let f = self.cam.forward();
        let pos: [f64; 3] = std::array::from_fn(|i| tidy(self.cam.pos[i] + f[i] * 256.0));
        let name = format!("Cutscene Actor {}", self.ui.cutscene.data.actors.len() + 1);
        let mut rec = match self.ed.new_thing_record("Monster", &Value::vec3(pos)) {
            Ok(rec) => rec,
            Err(e) => {
                return self.cutscene_says("Actor", format!("Could not create a Fio actor: {e}"))
            }
        };
        let id = self.ed.cx.ids.new_id();
        let mut props = Map::new();
        for (k, v) in [
            ("type", "monster"),
            ("id", &id),
            ("name", &name),
            ("display_name", &name),
            ("monster_type", "human"),
        ] {
            props.insert(k, Value::Str(v.into()));
        }
        props.insert("triggered", Value::Bool(true));
        for (k, v) in rec
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|p| p.iter())
        {
            if !props.contains_key(k.as_str()) {
                props.insert(k.as_str(), v.clone());
            }
        }
        rec.insert("properties", Value::Object(props));
        let h = self.ed.add_temporary(rec);
        self.ui.cutscene.data.set_actor(Actor {
            id: id.clone(),
            name: name.clone(),
            spawn: true,
        });
        self.ed.set_selection([ObjectRef::Thing(h)]);
        self.choose_cutscene_actor(Some(id), false);
        self.ui.console.toast(
            ToastLevel::Info,
            format!("{name} created in the current 3D view"),
            None,
        );
    }

    fn selected_monsters(&self) -> Vec<String> {
        let t = &self.ed.world.things;
        let of = |o: &ObjectRef| match o {
            ObjectRef::Thing(h) => t
                .row(*h)
                .filter(|&r| &*t.kind[r] == "monster")
                .map(|r| t.ids[r].to_string()),
            ObjectRef::Brush(_) => None,
        };
        self.ed
            .selection
            .iter()
            .filter_map(of)
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// + Selected (`_capture_selected_actors`).
    pub(crate) fn capture_cutscene_actors(&mut self) {
        let ids = self.selected_monsters();
        let Some(first) = ids.first().cloned() else {
            return self.cutscene_says("Actors", "Select one or more actors in the editor first.");
        };
        for id in ids {
            self.ui.cutscene.data.capture_actor(&self.ed.world, &id);
        }
        self.ui.cutscene.seen = None;
        self.choose_cutscene_actor(Some(first), false);
    }

    /// The actor chosen in the list; `select`: in the editor too.
    pub(crate) fn choose_cutscene_actor(&mut self, id: Option<String>, select: bool) {
        if let Some(o) = id
            .as_ref()
            .filter(|_| select)
            .and_then(|id| self.ed.world.lookup_id(id))
        {
            self.edit(Command::Select(vec![o]));
        }
        let w = &mut self.ui.cutscene;
        if w.actor != id {
            w.waypoint = None;
        }
        w.actor = id;
        w.seen = None;
    }

    pub(crate) fn remove_cutscene_actor(&mut self) {
        let Some(id) = self.ui.cutscene.actor.take() else {
            return;
        };
        self.stop_cutscene_preview();
        self.sim_home();
        self.ed.remove_temporary(Some(&id));
        let w = &mut self.ui.cutscene;
        w.data.remove_actor(&id);
        (w.waypoint, w.shot, w.event, w.exact) = (None, None, None, None);
        for held in [&mut w.target, &mut w.look_at] {
            if *held == id {
                held.clear();
            }
        }
    }

    /// Focus (`focus_on_object`): every view centred on the actor, the 3D
    /// camera looking the way it did.
    fn focus_cutscene_actor(&mut self) {
        let Some(p) = self
            .ui
            .cutscene
            .actor
            .as_ref()
            .and_then(|id| pose_of(&self.ed.world, id))
        else {
            return;
        };
        self.stop_cutscene_preview();
        let f = self.cam.forward();
        // A person is some 100 units tall.
        let distance = 192.0;
        self.cam.pos = std::array::from_fn(|i| p.pos[i] as f32 - f[i] * distance);
        for v in &mut self.ui.views {
            let (a, b) = v.kind.axes();
            v.center = [p.pos[a], p.pos[b]];
        }
        let name = self
            .ui
            .cutscene
            .actor
            .as_ref()
            .and_then(|id| self.ui.cutscene.data.actor_name(id))
            .unwrap_or("object")
            .to_string();
        self.ui
            .console
            .toast(ToastLevel::Info, format!("Focused on {name}"), None);
    }

    /// Capture (`_add_waypoint`).
    pub(crate) fn add_cutscene_waypoint(&mut self) {
        self.stop_cutscene_preview();
        self.see_cutscene_actors();
        let w = &mut self.ui.cutscene;
        let id = w.actor.clone().unwrap_or_default();
        let attack = w.attack.then_some(w.attack_for);
        match w
            .data
            .add_waypoint(&self.ed.world, &id, w.waypoint_time, &w.target, attack)
        {
            Ok(next) => w.waypoint_time = next,
            Err(why) => self.cutscene_says("Waypoint", why),
        }
    }

    /// Capture selected actors at this time (`_capture_actor_keyframe`).
    pub(crate) fn add_cutscene_exact(&mut self) {
        self.stop_cutscene_preview();
        let ids = self.selected_monsters();
        if ids.is_empty() {
            return self.cutscene_says("Movement", "Select actors in the editor first.");
        }
        let at = self.ui.cutscene.exact_time;
        for id in ids {
            self.ui.cutscene.data.add_exact(&self.ed.world, &id, at);
        }
        self.ui.cutscene.seen = None;
    }

    /// Capture camera position (`_capture_camera_keyframe`).
    pub(crate) fn add_cutscene_shot(&mut self) {
        self.stop_cutscene_preview();
        let c = &self.cam;
        // The camera turns in single precision: no more places than it has.
        let degrees = |v: f32| ((v as f64).to_degrees() * 1e4).round() / 1e4;
        let shot = Shot {
            pos: c.pos.map(tidy),
            yaw: degrees(c.yaw),
            pitch: degrees(c.pitch),
            fov: c.fov_y as f64,
        };
        let w = &mut self.ui.cutscene;
        w.data.add_shot(shot, w.camera_time, &w.look_at, w.teleport);
        w.camera_time += 1.0;
        w.shot = None;
    }

    // -- the preview ---------------------------------------------------------

    /// Play, Rewind (-2) or Fast Forward (2).
    pub(crate) fn preview_cutscene(&mut self, rate: f64) {
        self.sim_home();
        self.see_cutscene_actors();
        let w = &mut self.ui.cutscene;
        let end = w.data.end_time();
        if rate == 1.0 && w.preview.as_ref().is_some_and(|p| p.rate == 1.0) {
            return self.stop_cutscene_preview();
        }
        if end <= 0.0 && rate != 1.0 {
            return;
        }
        let ed = &self.ed;
        let p = w.preview.get_or_insert_with(|| {
            let things =
                w.data
                    .tracks
                    .iter()
                    .filter_map(|(id, _)| match ed.world.lookup_id(id)? {
                        ObjectRef::Thing(h) => {
                            Some((h, ed.world.thing_record(ed.world.things.row(h)?)))
                        }
                        ObjectRef::Brush(_) => None,
                    });
            Preview {
                time: 0.0,
                rate,
                end,
                things: things.collect(),
                camera: self.cam,
            }
        });
        (p.rate, p.end) = (rate, end);
        if rate == 1.0 && p.time >= end {
            p.time = 0.0;
        }
        self.show_cutscene_preview();
    }

    /// Everything where it is at the preview's time.
    pub(crate) fn show_cutscene_preview(&mut self) {
        let w = &self.ui.cutscene;
        let Some(p) = &w.preview else { return };
        for (id, pose) in w.data.poses(p.time) {
            let Some(ObjectRef::Thing(h)) = self.ed.world.lookup_id(id) else {
                continue;
            };
            let Some((_, rec)) = p.things.iter().find(|t| t.0 == h) else {
                continue;
            };
            let mut rec = rec.clone();
            rec.insert("pos", Value::vec3(pose.pos));
            if let Some(Value::Object(props)) = rec.get_mut("properties") {
                props.insert("angle", Value::Float(pose.yaw));
            }
            self.ed.show_thing(h, &rec);
        }
        if let Some(s) = w.data.shot(p.time) {
            self.cam.pos = s.pos.map(|v| v as f32);
            self.cam.yaw = s.yaw.to_radians() as f32;
            self.cam.pitch = s.pitch.to_radians() as f32;
            self.cam.fov_y = s.fov as f32;
        }
    }

    #[cfg(test)]
    pub(crate) fn seek_cutscene_preview(&mut self, at: f64) {
        if let Some(p) = &mut self.ui.cutscene.preview {
            p.time = at;
        }
        self.show_cutscene_preview();
    }

    /// End the preview: the entities and the camera go back.
    pub(crate) fn stop_cutscene_preview(&mut self) {
        let Some(p) = self.ui.cutscene.preview.take() else {
            return;
        };
        // The edits waiting go in after.
        let waiting = std::mem::take(&mut self.cmds);
        self.sim_home();
        for (h, rec) in p.things {
            self.ed.show_thing(h, &rec);
        }
        self.cam = p.camera;
        self.cmds = waiting;
        self.ui.cutscene.seen = Some(self.ed.revision);
    }

    // -- the file ------------------------------------------------------------

    /// Load (`_load_cutscene`), a path within the project.
    pub(crate) fn load_cutscene(&mut self, file: &str) {
        let read = std::fs::read(fio_format::user_files::find(&self.root, file))
            .map_err(|e| e.to_string());
        let data = match read.and_then(|b| fio_json::parse_bytes(&b).map_err(|e| e.to_string())) {
            Ok(v) => v,
            Err(e) => {
                return self.cutscene_says(
                    "Load failed",
                    format!("The cutscene could not be read:\n{e}"),
                )
            }
        };
        let Some(data) = data
            .as_object()
            .filter(|d| d.get("camera").is_some_and(|c| c.as_array().is_some()))
            .cloned()
        else {
            return self.cutscene_says(
                "Invalid cutscene",
                "This file is not a valid Fio cutscene (keyframes are missing).",
            );
        };
        let made_for = data
            .get("map")
            .and_then(Value::as_object)
            .map(|m| text(m, "file"))
            .unwrap_or_default();
        let here = self.cutscene_map_file();
        if !made_for.is_empty()
            && !here.is_empty()
            && made_for.to_lowercase() != here.to_lowercase()
        {
            let ask = format!(
                "This cutscene was created for '{made_for}', but the current map is '{here}'.\n\nLoad it into the current \
                 map anyway?"
            );
            self.ui.cutscene.ask = Some(Ask::OtherMap(Box::new(data), file.into(), ask));
            return;
        }
        self.take_cutscene(&data, file);
    }

    fn take_cutscene(&mut self, data: &Map, file: &str) {
        self.stop_cutscene_preview();
        self.sim_home();
        self.ed.remove_temporary(None);
        let assets = self.cutscene_assets();
        let console = &mut self.ui.console;
        let made = Cutscene::load(data, file, &assets, &mut |m| {
            console.log("Cutscene", format!("WARNING: {m}"))
        });
        let file = made.filename.clone();
        self.ui.cutscene = CutsceneWin {
            open: true,
            attack_for: 5.0,
            tab: self.ui.cutscene.tab,
            data: made,
            ..Default::default()
        };
        self.place_cutscene_actors();
        self.see_cutscene_actors();
        self.ui.cutscene.saved = self.cutscene_signature();
        self.ui
            .console
            .toast(ToastLevel::Success, format!("Loaded cutscene {file}"), None);
    }

    /// The made actors the map has not, put in it.
    fn place_cutscene_actors(&mut self) {
        let missing: Vec<Map> = {
            let d = &self.ui.cutscene.data;
            d.actors
                .iter()
                .filter(|a| a.spawn && self.ed.world.lookup_id(&a.id).is_none())
                .filter_map(|a| d.seen(&a.id).cloned())
                .collect()
        };
        for mut rec in missing {
            // As `Monster(properties=...)`: what the file leaves out is the
            // class's.
            if let Ok(whole) = self
                .ed
                .new_thing_record("Monster", rec.get("pos").unwrap_or(&Value::Null))
            {
                let mut props = rec
                    .get("properties")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                for (k, v) in whole
                    .get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(|p| p.iter())
                {
                    if !props.contains_key(k.as_str()) {
                        props.insert(k.as_str(), v.clone());
                    }
                }
                for (k, v) in whole.iter().filter(|(k, _)| k.as_str() != "pos") {
                    rec.insert(k.as_str(), v.clone());
                }
                rec.insert("properties", Value::Object(props));
            }
            self.ed.add_temporary(rec);
        }
        self.ui.cutscene.seen = None;
    }

    /// Write the file; whether it was written.
    fn write_cutscene(&mut self, file: &str) -> bool {
        self.see_cutscene_actors();
        let assets = self.cutscene_assets();
        let (map_file, id) = (self.cutscene_map_file(), self.ed.cx.ids.new_id());
        let console = &mut self.ui.console;
        let data = self
            .ui
            .cutscene
            .data
            .data(&assets, &id, &map_file, &mut |m| {
                console.log("Cutscene", format!("WARNING: {m}"))
            });
        let folder = fio_format::user_files::to_write(&self.root, "cutscenes");
        let path = folder.join(file);
        let made = std::fs::create_dir_all(&folder).and_then(|()| {
            fio_format::fileio::write_text_atomic(&path, &dumps(Value::Object(data)))
        });
        if let Err(e) = made {
            self.cutscene_says(
                "Save failed",
                format!("The cutscene JSON could not be written:\n{e}"),
            );
            return false;
        }
        self.ui.cutscene.saved = self.cutscene_signature();
        true
    }

    /// The file it may be saved as, or a word on why it may not.
    fn cutscene_ready(&mut self) -> Option<String> {
        self.stop_cutscene_preview();
        self.sim_home();
        if let Some((title, why)) = self.ui.cutscene.data.refusal() {
            self.cutscene_says(title, why);
            return None;
        }
        Some(self.ui.cutscene.data.file_name())
    }

    /// Save (`_save_and_close`).
    pub(crate) fn save_cutscene(&mut self) {
        let Some(file) = self.cutscene_ready() else {
            return;
        };
        if fio_format::user_files::find(&self.root, format!("cutscenes/{file}")).exists() {
            self.ui.cutscene.ask = Some(Ask::Overwrite(file));
        } else {
            self.save_cutscene_as(&file);
        }
    }

    fn save_cutscene_as(&mut self, file: &str) {
        if self.write_cutscene(file) {
            self.ui
                .console
                .toast(ToastLevel::Success, format!("Saved cutscene {file}"), None);
            self.drop_cutscene_wizard();
        }
    }

    /// Apply (`_apply_to_map`): the file, and the camera that plays it.
    pub(crate) fn apply_cutscene(&mut self) {
        let Some(file) = self.cutscene_ready() else {
            return;
        };
        if !self.write_cutscene(&file) {
            return;
        }
        let data = &self.ui.cutscene.data;
        let pos = data.camera[0]
            .get("pos")
            .cloned()
            .unwrap_or(Value::vec3([0.0; 3]));
        let wanted = format!("cutscenes/{file}");
        let t = &self.ed.world.things;
        let found = (0..t.len())
            .find(|&r| {
                &*t.kind[r] == "logiccamera"
                    && text(&t.props[r], "cutscene_file").replace('\\', "/") == wanted
            })
            .map(|r| (t.handle(r), t.props[r].clone(), t.ids[r].to_string()));
        let label = "Apply Cutscene".to_string();
        let camera = match found {
            Some((thing, mut props, id)) => {
                for (k, v) in data.camera_props(&id).iter() {
                    props.insert(k.as_str(), v.clone());
                }
                let at = pos.as_array().map_or([0.0; 3], |p| {
                    std::array::from_fn(|i| p.get(i).and_then(Value::as_f64).unwrap_or(0.0))
                });
                let commands = vec![
                    Command::SetThingPos { thing, pos: at },
                    Command::SetThingProps {
                        thing,
                        label: label.clone(),
                        props,
                    },
                ];
                self.edit_now(Command::Together { label, commands });
                Some(ObjectRef::Thing(thing))
            }
            None => {
                let id = self.ed.cx.ids.new_id();
                let mut props = self.ui.cutscene.data.camera_props(&id);
                let mut rec = match self.ed.new_thing_record("LogicCamera", &pos) {
                    Ok(rec) => rec,
                    Err(e) => return self.cutscene_says("Apply", e.to_string()),
                };
                for (k, v) in rec
                    .get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(|p| p.iter())
                {
                    if !props.contains_key(k.as_str()) {
                        props.insert(k.as_str(), v.clone());
                    }
                }
                rec.insert("properties", Value::Object(props));
                match self.edit_now(Command::AddRecords {
                    label,
                    brushes: Vec::new(),
                    things: vec![rec],
                }) {
                    fio_editor::Outcome::Made(made) => made.first().copied(),
                    _ => None,
                }
            }
        };
        self.edit(Command::Select(camera.into_iter().collect()));
        self.ui.console.toast(
            ToastLevel::Info,
            format!("Applied cutscene {file} to current map"),
            None,
        );
    }

    /// Close: at once, or after a question if anything is unsaved.
    pub(crate) fn close_cutscene_wizard(&mut self) {
        self.stop_cutscene_preview();
        self.sim_home();
        if self.cutscene_unsaved() {
            self.ui.cutscene.ask = Some(Ask::Close);
        } else {
            self.drop_cutscene_wizard();
        }
    }

    fn drop_cutscene_wizard(&mut self) {
        self.stop_cutscene_preview();
        self.sim_home();
        self.ed.remove_temporary(None);
        self.ui.cutscene = CutsceneWin::default();
    }

    /// Another map is open: a cutscene with changes stays, its actors put
    /// in this map; one without closes.
    pub(crate) fn cutscene_map_changed(&mut self) {
        let w = &mut self.ui.cutscene;
        if !w.open {
            return;
        }
        w.preview = None;
        // What was last seen, not the new map's.
        w.seen = Some(self.ed.revision);
        let now = self.cutscene_signature();
        if self.ui.cutscene.saved == now {
            self.ui.cutscene = CutsceneWin::default();
        } else {
            self.place_cutscene_actors();
        }
    }

    // -- the window ----------------------------------------------------------

    pub(crate) fn cutscene_window(&mut self, ctx: &egui::Context) {
        if !self.ui.cutscene.open || self.playing() {
            return;
        }
        if !self.cmds.is_empty() {
            self.stop_cutscene_preview();
        }
        if let Some(p) = &mut self.ui.cutscene.preview {
            p.time += ctx.input(|i| i.stable_dt.min(0.1)) as f64 * p.rate;
            if p.time >= p.end || p.time <= 0.0 {
                self.stop_cutscene_preview();
            } else {
                self.show_cutscene_preview();
                ctx.request_repaint();
            }
        }
        self.see_cutscene_actors();
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(W, 700.0));
        egui::Window::new("Fio Cutscenes")
            .open(&mut open)
            .default_pos(at)
            .default_width(W)
            .min_width(W)
            .resizable(false)
            .show_dialog(ctx, |ui| {
                ui.set_width(W);
                let at = ui.cursor().min;
                let mut tab = self.ui.cutscene.tab;
                let h = qt::tab_bar(ui, at, sid("tabs"), &TABS, &mut tab);
                self.ui.cutscene.tab = tab;
                ui.allocate_space(vec2(W, h.max(30.0)));
                let body = BODY_H.min(ctx.content_rect().height() - 230.0);
                egui::ScrollArea::vertical()
                    .id_salt(sid(("body", tab)))
                    .auto_shrink([false, false])
                    .max_height(body)
                    .min_scrolled_height(body)
                    .show(ui, |ui| match tab {
                        0 => self.cutscene_setup(ui),
                        1 => self.cutscene_actors(ui),
                        2 => self.cutscene_camera(ui),
                        _ => self.cutscene_events(ui),
                    });
                ui.separator();
                self.cutscene_transport(ui);
                ui.separator();
                self.cutscene_foot(ui);
            });
        self.cutscene_dialogs(ctx);
        if !open {
            self.close_cutscene_wizard();
        }
    }

    fn cutscene_setup(&mut self, ui: &mut Ui) {
        let d = &mut self.ui.cutscene.data;
        heading(ui, "Cutscene");
        grid(ui, "setup", |ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(340.0));
            ui.end_row();
            ui.label("File");
            ui.add(egui::TextEdit::singleline(&mut d.filename).desired_width(340.0));
            ui.end_row();
            ui.label("Trigger");
            egui::ComboBox::from_id_salt(sid("trigger"))
                .width(260.0)
                .selected_text(TRIGGERS[d.trigger].0)
                .show_ui(ui, |ui| {
                    for (i, t) in TRIGGERS.iter().enumerate() {
                        ui.selectable_value(&mut d.trigger, i, t.0);
                    }
                });
            ui.end_row();
            ui.label("Radius");
            ui.add(
                egui::DragValue::new(&mut d.radius)
                    .range(1.0..=100_000.0)
                    .fixed_decimals(1),
            );
            ui.end_row();
        });
        ui.checkbox(&mut d.once, "Play once per game session");
        ui.checkbox(&mut d.restore, "Restore existing actors after cutscene");
        ui.checkbox(&mut d.stop_escape, "Escape stops the cutscene");
        ui.add_space(8.0);
        note(
            ui,
            "Simple workflow: add temporary actors, place them in the 3D view, capture their movement as waypoints, then \
             set the camera. Message and I/O events are optional. The temporary actors are removed after the cutscene \
             finishes.",
        );
        // What Play does with it (PARITY.md, "Cutscene wizard").
        note(ui, "The trigger is saved with the cutscene, but Play does not start it by that: send its camera the Start input.");
    }

    /// The actors, as a drop-down's choices after `none`.
    fn actor_combo(
        ui: &mut Ui,
        salt: &str,
        width: f32,
        none: &str,
        data: &Cutscene,
        id: &mut String,
    ) -> egui::Response {
        let shown = data.actor_name(id).unwrap_or(none).to_string();
        egui::ComboBox::from_id_salt(sid(salt))
            .width(width)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(id, String::new(), none);
                for a in &data.actors {
                    ui.selectable_value(id, a.id.clone(), &a.name);
                }
            })
            .response
    }

    fn cutscene_actors(&mut self, ui: &mut Ui) {
        heading(ui, "Actors");
        note(
            ui,
            "Step 1: Add an actor. Step 2: select it, then move it directly in the 3D view. Step 3: capture its current \
             position below. Repeat for each point in the performance.",
        );
        let (mut add, mut take, mut remove, mut focus) = (false, false, false, false);
        ui.horizontal(|ui| {
            add = button(ui, "+ Actor", false).clicked();
            take = button(ui, "+ Selected", false).clicked();
            remove = button(ui, "Remove", false).clicked();
            focus = button(ui, "Focus", false).clicked();
        });
        let w = &self.ui.cutscene;
        let rows: Vec<String> = w
            .data
            .actors
            .iter()
            .map(|a| w.data.actor_label(a))
            .collect();
        let was = w
            .data
            .actors
            .iter()
            .position(|a| Some(&a.id) == w.actor.as_ref());
        let mut chosen = was;
        focus |= list(ui, "actors", 74.0, &rows, &mut chosen).is_some();
        if chosen != was {
            let id = chosen.map(|i| self.ui.cutscene.data.actors[i].id.clone());
            self.choose_cutscene_actor(id, true);
        }
        let w = &mut self.ui.cutscene;
        let name = w.actor.as_ref().and_then(|id| w.data.actor_name(id));
        let shown = name.map_or("No actor selected".to_string(), |n| {
            format!("Selected: {n}")
        });
        ui.label(egui::RichText::new(shown).font(qt::bold(ui)));

        heading(
            ui,
            "Waypoints \u{2014} record where the selected actor should go",
        );
        note(
            ui,
            "How it works: select an actor above \u{2192} move that actor in the 3D view \u{2192} press Capture. Each press \
             records the actor's current position at the displayed time. The next time is advanced automatically.",
        );
        ui.horizontal(|ui| {
            ui.label("At time");
            seconds(ui, &mut w.waypoint_time, 0.0, 3600.0);
            ui.add_space(12.0);
            ui.label("Action");
            let shown = if w.attack { "ATTACK" } else { "MOVE" };
            egui::ComboBox::from_id_salt(sid("action"))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut w.attack, false, "MOVE");
                    ui.selectable_value(&mut w.attack, true, "ATTACK");
                });
            ui.add_enabled_ui(w.attack, |ui| {
                ui.label("Attack for");
                seconds(ui, &mut w.attack_for, 0.05, 300.0);
            });
        });
        ui.horizontal(|ui| {
            ui.label(if w.attack {
                "Attack this actor"
            } else {
                "Move to location"
            });
            let tip = if w.attack {
                "Choose the actor to attack"
            } else {
                "Optional: use another actor as the destination location"
            };
            Self::actor_combo(
                ui,
                "target",
                320.0,
                "No target \u{2014} use actor's current position",
                &w.data,
                &mut w.target,
            )
            .on_hover_text(tip);
        });
        let (mut capture, mut drop) = (false, false);
        ui.horizontal(|ui| {
            capture = button(ui, "Capture", true).clicked();
            drop = button(ui, "Remove", false).clicked();
        });
        let rows = w
            .actor
            .as_ref()
            .map(|id| w.data.waypoint_labels(id))
            .unwrap_or_default();
        list(ui, "waypoints", 120.0, &rows, &mut w.waypoint);
        if add {
            self.add_cutscene_actor();
        } else if take {
            self.capture_cutscene_actors();
        } else if remove {
            self.remove_cutscene_actor();
        } else if focus {
            self.focus_cutscene_actor();
        } else if capture {
            self.add_cutscene_waypoint();
        } else if drop {
            self.remove_cutscene_waypoint();
        }
    }

    pub(crate) fn remove_cutscene_waypoint(&mut self) {
        let w = &mut self.ui.cutscene;
        if let (Some(id), Some(row)) = (&w.actor, w.waypoint.take()) {
            w.data.remove_waypoint(id, row);
            (w.event, w.exact) = (None, None);
        }
    }

    fn cutscene_camera(&mut self, ui: &mut Ui) {
        heading(ui, "Keyframes");
        note(
            ui,
            "Move the editor camera to the shot you want, choose a time, then press Capture. Optionally make the camera look \
             at an actor.",
        );
        let w = &mut self.ui.cutscene;
        ui.horizontal(|ui| {
            ui.label("At time");
            seconds(ui, &mut w.camera_time, 0.0, 3600.0);
            ui.label("Look at");
            Self::actor_combo(ui, "look-at", 210.0, "Keep camera rotation", &w.data, &mut w.look_at);
            ui.checkbox(&mut w.teleport, "Teleport")
                .on_hover_text("Cut instantly to this keyframe instead of moving the camera from the previous one.");
        });
        let capture = button(ui, "Capture camera position", true).clicked();
        let was = w.shot;
        list(ui, "shots", 240.0, &w.data.camera_labels(), &mut w.shot);
        if let Some(i) = w.shot.filter(|_| w.shot != was) {
            w.shot_time = num(&w.data.camera[i], "time", 0.0);
        }
        ui.horizontal(|ui| {
            ui.label("Selected time");
            let on = w.shot.is_some();
            ui.add_enabled_ui(on, |ui| seconds(ui, &mut w.shot_time, 0.0, 3600.0));
            let set = button(ui, "Set", false).clicked();
            let remove = button(ui, "Remove", false).clicked();
            if let Some(i) = w.shot.filter(|i| *i < w.data.camera.len()) {
                if set {
                    w.shot = Some(w.data.set_shot_time(i, w.shot_time));
                } else if remove {
                    w.data.camera.remove(i);
                    w.shot = None;
                }
            }
        });
        if capture {
            self.add_cutscene_shot();
        }
    }

    fn cutscene_events(&mut self, ui: &mut Ui) {
        let at = ui.cursor().min;
        let mut tab = self.ui.cutscene.event_tab;
        let h = qt::tab_bar(ui, at, sid("event-tabs"), &EVENT_TABS, &mut tab);
        self.ui.cutscene.event_tab = tab;
        ui.allocate_space(vec2(W - 20.0, h.max(30.0)));
        let w = &mut self.ui.cutscene;
        match tab {
            0 => {
                grid(ui, "message", |ui| {
                    ui.label("Time");
                    seconds(ui, &mut w.message_time, 0.0, 3600.0);
                    ui.end_row();
                    ui.label("Line");
                    line_combo(ui, &mut w.message_line);
                    ui.end_row();
                    ui.label("Text");
                    ui.add(egui::TextEdit::singleline(&mut w.message_text).desired_width(400.0));
                    ui.end_row();
                });
                if button(ui, "Add message keyframe", false).clicked() {
                    w.data
                        .add_message(w.message_time, LINES[w.message_line], &w.message_text);
                }
            }
            1 => self.cutscene_io(ui),
            _ => {
                let mut browse = false;
                grid(ui, "image", |ui| {
                    ui.label("Time");
                    seconds(ui, &mut w.image_time, 0.0, 3600.0);
                    ui.end_row();
                    browse = w.image.rows(ui);
                });
                let add = button(ui, "Add image", false).clicked();
                if browse {
                    self.pick_cutscene_image();
                }
                if add {
                    self.add_cutscene_image();
                }
            }
        }
        ui.separator();
        let w = &mut self.ui.cutscene;
        let twice = list(ui, "events", 100.0, &w.data.event_labels(), &mut w.event);
        let order = w.data.event_order();
        if button(ui, "Remove selected event", false).clicked() {
            if let Some(i) = w.event.take().and_then(|r| order.get(r)) {
                w.data.events.remove(*i);
            }
        } else if let Some(i) = twice.and_then(|r| order.get(r)) {
            self.edit_cutscene_event(*i);
        }
        let mut exact = false;
        let w = &mut self.ui.cutscene;
        egui::CollapsingHeader::new("Advanced: exact actor keyframes")
            .id_salt(sid("advanced"))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Keyframe time");
                    seconds(ui, &mut w.exact_time, 0.0, 3600.0);
                    exact = button(ui, "Capture selected actors at this time", false).clicked();
                });
                list(ui, "exact", 90.0, &w.data.exact_labels(), &mut w.exact);
            });
        if exact {
            self.add_cutscene_exact();
        }
    }

    fn cutscene_io(&mut self, ui: &mut Ui) {
        let (world, w) = (&self.ed.world, &mut self.ui.cutscene);
        heading(ui, "Send an I/O input during the cutscene");
        let row = |id: &str| match world.lookup_id(id) {
            Some(ObjectRef::Thing(h)) => world.things.row(h),
            _ => None,
        };
        let mut add = false;
        grid(ui, "io", |ui| {
            ui.label("At time");
            seconds(ui, &mut w.io_time, 0.0, 3600.0);
            ui.end_row();
            ui.label("Target entity");
            let shown = row(&w.io_target).map_or(String::new(), |r| thing_label(world, r));
            egui::ComboBox::from_id_salt(sid("io-target"))
                .width(300.0)
                .height(320.0)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut w.io_filter)
                            .hint_text("Filter")
                            .desired_width(270.0),
                    );
                    let filter = w.io_filter.to_lowercase();
                    let t = &world.things;
                    let mut more = 0;
                    for r in 0..t.len() {
                        let made = t.props[r]
                            .get(fio_editor::temporary::TEMPORARY)
                            .is_some_and(Value::truthy);
                        if made || t.ids[r].is_empty() {
                            continue;
                        }
                        let name = thing_label(world, r);
                        if !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        more += 1;
                        if more <= 200
                            && ui
                                .selectable_label(*t.ids[r] == *w.io_target, name)
                                .clicked()
                        {
                            w.io_target = t.ids[r].to_string();
                        }
                    }
                    if more > 200 {
                        note(ui, &format!("{} more: type a part of the name", more - 200));
                    }
                });
            ui.end_row();
            ui.label("Input");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut w.io_input).desired_width(260.0));
                egui::ComboBox::from_id_salt(sid("io-input"))
                    .width(24.0)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        let mut names = row(&w.io_target)
                            .map(|r| {
                                fio_app::logic_graph::input_names(
                                    world,
                                    ObjectRef::Thing(world.things.handle(r)),
                                )
                            })
                            .unwrap_or_default();
                        names.sort();
                        for n in names {
                            if ui.selectable_label(n == w.io_input, &n).clicked() {
                                w.io_input = n;
                            }
                        }
                    });
            });
            ui.end_row();
            ui.label("Parameter");
            ui.add(
                egui::TextEdit::singleline(&mut w.io_parameter)
                    .desired_width(300.0)
                    .hint_text("Optional parameter"),
            );
            ui.end_row();
        });
        add |= button(ui, "Add I/O input", false).clicked();
        note(
            ui,
            "This sends a real Fio input directly to the selected target entity at the authored cutscene time. For example, \
             Target entity = Door and Input = Open.",
        );
        if add {
            self.add_cutscene_io();
        }
    }

    pub(crate) fn add_cutscene_io(&mut self) {
        let world = &self.ed.world;
        let w = &mut self.ui.cutscene;
        let name = match world.lookup_id(&w.io_target) {
            Some(ObjectRef::Thing(h)) => world
                .things
                .row(h)
                .map(|r| thing_label(world, r).trim().to_string()),
            _ => None,
        };
        let input = w.io_input.trim().to_string();
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return self.cutscene_says("I/O Input", "Choose a target entity first.");
        };
        if input.is_empty() {
            return self.cutscene_says("I/O Input", "Choose or enter an input name.");
        }
        w.data.add_event(io_event(
            w.io_time,
            &w.io_target,
            &name,
            &input,
            &w.io_parameter,
        ));
        w.io_time += 1.0;
    }

    pub(crate) fn add_cutscene_image(&mut self) {
        let assets = self.cutscene_assets();
        let w = &mut self.ui.cutscene;
        match w.image.event(w.image_time, &assets) {
            Ok(e) => {
                w.image_time = num(&e, "time", 0.0) + num(&e, "duration", 0.0);
                w.data.add_event(e);
            }
            Err(why) => self.cutscene_says("Image not in assets/", why),
        }
    }

    fn pick_cutscene_image(&mut self) {
        let assets = self.cutscene_assets();
        let exts = fio_app::cutscene_wizard::IMAGE_SUFFIXES;
        let mut files = fio_app::asset_browser::files_under(&assets, "assets", &exts, false);
        files.retain(|f| is_image(f));
        files.iter_mut().for_each(|f| f.insert_str(0, "assets/"));
        self.ui.cutscene.picker = Some(Picker {
            title: "Choose cutscene image (assets/ only)",
            files,
            filter: String::new(),
        });
    }

    fn cutscene_transport(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("Preview");
            let p = self.ui.cutscene.preview.as_ref();
            let playing = p.is_some_and(|p| p.rate == 1.0);
            let shown = p.map_or("0.00s / 0.00s".to_string(), |p| {
                format!("{:.2}s / {:.2}s", p.time, p.end)
            });
            let mut rate = None;
            if button(ui, "Rewind", false).clicked() {
                rate = Some(-2.0);
            }
            let (r, resp) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::click());
            ui.painter().rect_filled(
                r,
                0.0,
                if resp.hovered() {
                    Color32::from_rgb(0x2E, 0xA0, 0x43)
                } else {
                    PLAY
                },
            );
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                if playing { "Pause" } else { "Play" },
                qt::bold(ui),
                Color32::WHITE,
            );
            if resp.clicked() {
                rate = Some(1.0);
            }
            if button(ui, "Fast Forward", false).clicked() {
                rate = Some(2.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(shown)
            });
            if let Some(rate) = rate {
                self.preview_cutscene(rate);
            }
        });
    }

    fn cutscene_foot(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let f = FontId::new(qt::font(ui).size * 0.9, qt::font(ui).family);
            ui.label(
                egui::RichText::new(self.ui.cutscene.data.summary())
                    .font(f)
                    .color(qt::p().dim),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "Cancel", false).clicked() {
                    self.close_cutscene_wizard();
                }
                if button(ui, "Apply", true)
                    .on_hover_text("Save the file, and put a camera that plays it in the map")
                    .clicked()
                {
                    self.apply_cutscene();
                }
                if button(ui, "Save", false)
                    .on_hover_text("Save the file and close")
                    .clicked()
                {
                    self.save_cutscene();
                }
                if button(ui, "Load", false).clicked() {
                    let names = fio_format::user_files::list(&self.root, "cutscenes");
                    let mut files: Vec<String> = names
                        .iter()
                        .filter(|n| n.to_lowercase().ends_with(".json"))
                        .map(|n| format!("cutscenes/{n}"))
                        .collect();
                    files.sort();
                    self.ui.cutscene.picker = Some(Picker {
                        title: "Load Cutscene",
                        files,
                        filter: String::new(),
                    });
                }
            });
        });
    }

    fn cutscene_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut p) = self.ui.cutscene.picker.take() {
            let image = crate::asset_pick::Other::new(
                "Images",
                &["png", "jpg", "jpeg", "bmp", "webp"],
                "assets/textures",
            );
            let other = (p.title != "Load Cutscene").then_some((self.root.as_path(), image));
            match pick_file(ctx, p.title, &p.files, &mut p.filter, other) {
                None => self.ui.cutscene.picker = Some(p),
                Some(None) => {}
                Some(Some(file)) if p.title == "Load Cutscene" => self.load_cutscene(&file),
                Some(Some(file)) => {
                    let w = &mut self.ui.cutscene;
                    w.edit.as_mut().map_or(&mut w.image, |e| &mut e.image).path = file;
                }
            }
            return;
        }
        match self.ui.cutscene.ask.take() {
            None => self.cutscene_edit_dialog(ctx),
            Some(Ask::Say(title, words)) => {
                if message(ctx, &title, &words, &["OK"]).is_none() {
                    self.ui.cutscene.ask = Some(Ask::Say(title, words));
                }
            }
            Some(Ask::Close) => match message(
                ctx,
                "Unsaved cutscene changes!",
                "Do you want to save them before closing?",
                &["Save", "Discard", "Cancel"],
            ) {
                None => self.ui.cutscene.ask = Some(Ask::Close),
                Some(0) => self.save_cutscene(),
                Some(1) => self.drop_cutscene_wizard(),
                Some(_) => {}
            },
            Some(Ask::Overwrite(file)) => {
                match message(
                    ctx,
                    "Overwrite cutscene",
                    &format!("{file} already exists. Replace it?"),
                    &["Yes", "No"],
                ) {
                    None => self.ui.cutscene.ask = Some(Ask::Overwrite(file)),
                    Some(0) => self.save_cutscene_as(&file),
                    Some(_) => {}
                }
            }
            Some(Ask::OtherMap(data, file, words)) => {
                match message(ctx, "Different map", &words, &["Yes", "No"]) {
                    None => self.ui.cutscene.ask = Some(Ask::OtherMap(data, file, words)),
                    Some(0) => self.take_cutscene(&data, &file),
                    Some(_) => {}
                }
            }
        }
    }

    fn edit_cutscene_event(&mut self, index: usize) {
        let e = &self.ui.cutscene.data.events[index];
        let kind = text(e, "type");
        let or = |a: &str, b: &str| {
            if e.contains_key(a) {
                text(e, a)
            } else {
                text(e, b)
            }
        };
        let side = |k: &str| {
            let names = e
                .get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(fio_logic::pystr::py_str).collect::<Vec<_>>());
            names.unwrap_or_default().join(", ")
        };
        let words = match kind.as_str() {
            "message" => [text(e, "text"), String::new(), String::new()],
            "io" => [
                or("target_name", "source_name"),
                or("input", "output"),
                text(e, "parameter"),
            ],
            "fight" => [side("attackers"), side("defenders"), String::new()],
            "image" => Default::default(),
            _ => {
                let mut rest = e.clone();
                rest.remove("type");
                [dumps(Value::Object(rest)), String::new(), String::new()]
            }
        };
        let line = text(e, "line");
        self.ui.cutscene.edit = Some(Edit {
            index,
            time: num(e, "time", 0.0),
            line: LINES.iter().position(|l| *l == line).unwrap_or(0),
            words,
            duration: num(e, "duration", 5.0),
            melee: text(e, "style") == "melee",
            image: Image::of(e),
            kind,
        });
    }

    fn cutscene_edit_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.ui.cutscene.edit.take() else {
            return;
        };
        let (mut save, mut cancel, mut browse) = (false, false, false);
        egui::Modal::new(sid("edit")).show_child_dialog(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(egui::RichText::new("Edit event").strong());
            ui.add_space(6.0);
            grid(ui, "edit", |ui| {
                ui.label("At time");
                seconds(ui, &mut d.time, 0.0, 3600.0);
                ui.end_row();
                let labels: &[&str] = match d.kind.as_str() {
                    "message" => &["Text"],
                    "io" => &["Target entity", "Input", "Parameter"],
                    "fight" => &["Attackers", "Defenders"],
                    _ => &[],
                };
                match d.kind.as_str() {
                    "message" => {
                        ui.label("Line");
                        line_combo(ui, &mut d.line);
                        ui.end_row();
                    }
                    "fight" => {
                        ui.label("Duration");
                        seconds(ui, &mut d.duration, 0.05, 300.0);
                        ui.end_row();
                        ui.label("Style");
                        egui::ComboBox::from_id_salt(sid("style"))
                            .selected_text(if d.melee { "Melee" } else { "Normal" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut d.melee, false, "Normal");
                                ui.selectable_value(&mut d.melee, true, "Melee");
                            });
                        ui.end_row();
                    }
                    "image" => browse = d.image.rows(ui),
                    "io" => {}
                    _ => {
                        ui.label("Data");
                        let edit = egui::TextEdit::multiline(&mut d.words[0])
                            .desired_rows(8)
                            .desired_width(400.0);
                        ui.add(edit.font(egui::TextStyle::Monospace));
                        ui.end_row();
                    }
                }
                for (label, words) in labels.iter().zip(&mut d.words) {
                    ui.label(*label);
                    ui.add(egui::TextEdit::singleline(words).desired_width(380.0));
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                save = button(ui, "Save", true).clicked();
                cancel = button(ui, "Cancel", false).clicked();
            });
        });
        cancel |= !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if save {
            // A refusal leaves the dialog open, as it was filled in.
            if let Err((title, why)) = self.save_cutscene_event(&d) {
                self.cutscene_says(title, why);
                self.ui.cutscene.edit = Some(d);
            }
            return;
        }
        if browse {
            self.pick_cutscene_image();
        }
        if !cancel {
            self.ui.cutscene.edit = Some(d);
        }
    }

    fn save_cutscene_event(&mut self, d: &Edit) -> Result<(), (&'static str, String)> {
        let assets = self.cutscene_assets();
        let world = &self.ed.world;
        let mut e = self.ui.cutscene.data.events[d.index].clone();
        let string = |s: &str| Value::Str(s.into());
        e.insert("time", Value::Float(d.time));
        match d.kind.as_str() {
            "message" => {
                e.insert("line", string(LINES[d.line]));
                e.insert("text", string(&d.words[0]));
            }
            "io" => {
                let name = d.words[0].trim();
                if text(&e, "target_name") != name {
                    // Another entity: the UUID is what Play goes by.
                    let t = &world.things;
                    match (0..t.len()).find(|&r| text(&t.props[r], "name") == name) {
                        Some(r) => e.insert("target_id", string(&t.ids[r])),
                        None => e.remove("target_id"),
                    };
                }
                e.insert("target_name", string(name));
                e.insert("input", string(d.words[1].trim()));
                e.remove("source_name");
                e.remove("output");
                if d.words[2].is_empty() {
                    e.remove("parameter");
                } else {
                    e.insert("parameter", string(&d.words[2]));
                }
            }
            "fight" => {
                e.insert("duration", Value::Float(d.duration));
                e.insert("style", string(if d.melee { "melee" } else { "normal" }));
                for (k, words) in [("attackers", &d.words[0]), ("defenders", &d.words[1])] {
                    e.insert(
                        k,
                        Value::Array(
                            words
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(string)
                                .collect(),
                        ),
                    );
                }
            }
            "image" => {
                e = d
                    .image
                    .event(d.time, &assets)
                    .map_err(|why| ("Image not in assets/", why))?
            }
            kind => match fio_json::parse(&d.words[0]) {
                Ok(Value::Object(rest)) => {
                    e = Map::new();
                    e.insert("type", string(kind));
                    for (k, v) in rest.iter() {
                        e.insert(k.as_str(), v.clone());
                    }
                    e.insert("time", Value::Float(d.time));
                }
                Ok(_) => {}
                Err(_) => {
                    return Err(("Invalid event", "The event data is not valid JSON.".into()))
                }
            },
        }
        let data = &mut self.ui.cutscene.data;
        data.events.remove(d.index);
        data.add_event(e);
        Ok(())
    }
}

fn line_combo(ui: &mut Ui, line: &mut usize) {
    egui::ComboBox::from_id_salt(sid("line"))
        .selected_text(LINES[*line])
        .show_ui(ui, |ui| {
            for (i, l) in LINES.iter().enumerate() {
                ui.selectable_value(line, i, *l);
            }
        });
}

/// The file picker: `Some(None)` cancelled, `Some(Some(file))` picked.
pub(crate) fn pick_file(
    ctx: &egui::Context,
    title: &str,
    files: &[String],
    typed: &mut String,
    other: Option<(&std::path::Path, crate::asset_pick::Other)>,
) -> Option<Option<String>> {
    let id = sid("elsewhere");
    if let Some((root, other)) = other.filter(|_| crate::asset_pick::choosing_elsewhere(ctx, id)) {
        return crate::asset_pick::from_disk(ctx, id, root, other).map(Some);
    }
    let mut done = None;
    egui::Modal::new(sid("picker")).show_child_dialog(ctx, |ui| {
        ui.set_width(520.0);
        ui.label(egui::RichText::new(title).strong());
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::singleline(typed)
                .hint_text("Filter")
                .desired_width(500.0),
        );
        let filter = typed.to_lowercase();
        let shown: Vec<&String> = files
            .iter()
            .filter(|f| f.to_lowercase().contains(&filter))
            .collect();
        let rows: Vec<String> = shown.iter().map(|f| f.to_string()).collect();
        let mut chosen = None;
        list(ui, "files", 360.0, &rows, &mut chosen);
        if let Some(i) = chosen {
            done = Some(Some(rows[i].clone()));
        }
        if rows.is_empty() {
            note(ui, "No files.");
        }
        ui.horizontal(|ui| {
            if button(ui, "Cancel", false).clicked() {
                done = Some(None);
            }
            if let Some((root, other)) = other {
                if button(ui, "Other File...", false)
                    .on_hover_text(crate::asset_pick::OTHER_TIP)
                    .clicked()
                {
                    crate::asset_pick::choose_elsewhere(ctx, id, root, other);
                }
            }
        });
    });
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        done = Some(None);
    }
    done
}

#[cfg(test)]
impl CutsceneWin {
    /// What the last message said, taken.
    pub(crate) fn said(&mut self) -> Vec<[String; 2]> {
        match self.ask.take() {
            Some(Ask::Say(a, b)) => vec![[a, b]],
            Some(Ask::OtherMap(_, _, b)) => vec![["Different map".into(), b]],
            Some(Ask::Close) => vec![["close".into(), String::new()]],
            Some(Ask::Overwrite(f)) => vec![["overwrite".into(), f]],
            None => Vec::new(),
        }
    }

    pub(crate) fn fill_io(&mut self, at: f64, target: &str, input: &str, parameter: &str) {
        (
            self.io_time,
            self.io_target,
            self.io_input,
            self.io_parameter,
        ) = (at, target.into(), input.into(), parameter.into());
    }

    pub(crate) fn fill_image(&mut self, at: f64, e: &Map) {
        self.image_time = at;
        self.image = Image::of(e);
        self.image.size = num(e, "size", 50.0);
    }

    pub(crate) fn fill_exact(&mut self, at: f64) {
        self.exact_time = at;
    }

    pub(crate) fn choose_waypoint(&mut self, row: usize) {
        self.waypoint = Some(row);
    }

    pub(crate) fn previewing(&self) -> Option<(f64, f64)> {
        self.preview.as_ref().map(|p| (p.time, p.end))
    }
}
